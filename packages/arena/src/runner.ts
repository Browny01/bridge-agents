import fs from 'node:fs';
import path from 'node:path';
import type { AgentEvent, AgentProvider } from '@bridge/core';
import type { ArenaTask, Outcome, Verdict } from './tasks';

/** One harness under test, reached through its Bridge adapter. */
export interface Harness {
  /** Shown in results, for example `Bridge Native`. */
  name: string;
  provider: AgentProvider;
  /** The agent (profile) that answers. */
  profile: string;
  /** Model and provider pinned for new conversations, where the harness takes them per session. */
  model?: string;
  modelProvider?: string;
  /** A folder this harness's agent can read and write; task folders are made inside it. */
  workdir: string;
  /** Total tokens counted outside the adapter (a metered transport), when it reports none. */
  tokens?: () => number;
}

export interface TaskRun {
  harness: string;
  task: string;
  attempt: number;
  pass: boolean;
  why: string;
  reply: string;
  /** Tool steps the harness showed. */
  steps: number;
  ms: number;
  /** Model tokens for this run, when the harness or a metered transport reports them. */
  tokens?: number;
  /** Dollar cost, when the harness reports it. */
  cost?: number;
  error?: string;
}

export interface RunOptions {
  /** Attempts per task (pass^k needs k ≥ 2). */
  k?: number;
  /** Folder name under each harness's workdir; defaults to a timestamp. */
  runId?: string;
  /** Per-task limit in milliseconds. */
  timeoutMs?: number;
  /** Called after every run, for progress output. */
  onRun?(run: TaskRun): void;
}

/** Makes a fresh task folder with the task's fixtures and returns its absolute path. */
export function prepare(workdir: string, runId: string, task: ArenaTask, attempt: number) {
  const dir = path.resolve(workdir, 'arena', runId, `${task.id}-${attempt}`);
  fs.rmSync(dir, { recursive: true, force: true });
  fs.mkdirSync(dir, { recursive: true });
  for (const [name, content] of Object.entries(task.fixtures))
    fs.writeFileSync(path.join(dir, name), content);
  return dir;
}

/** What is in a task folder now, for its check. */
export function outcome(dir: string, reply: string): Outcome {
  return {
    reply,
    read(name) {
      const file = path.join(dir, name);
      if (!file.startsWith(dir + path.sep)) return undefined;
      try {
        return fs.readFileSync(file, 'utf8');
      } catch {
        return undefined;
      }
    },
    list: () => fs.readdirSync(dir),
  };
}

/** The task folder a prompt names (the mock harnesses use it to find the task). */
export function folderIn(prompt: string): string | undefined {
  return /Working folder: (.+?)\. /.exec(prompt)?.[1];
}

export function judge(task: ArenaTask, o: Outcome): Verdict {
  try {
    return task.check(o);
  } catch (e) {
    return { pass: false, why: `check failed: ${String(e)}` };
  }
}

/** Sends one task to one harness and waits for its final reply. */
export async function runTask(
  h: Harness,
  task: ArenaTask,
  attempt: number,
  options: { runId: string; timeoutMs: number },
): Promise<TaskRun> {
  const dir = prepare(h.workdir, options.runId, task, attempt);
  const prompt = task.prompt.replaceAll('{dir}', dir);
  const started = Date.now();
  const tokensBefore = h.tokens?.();
  let steps = 0;
  let stop = () => {};
  let timer: ReturnType<typeof setTimeout> | undefined;
  let reply = '';
  let error: string | undefined;
  try {
    const session = await h.provider.create(h.profile, h.model, h.modelProvider);
    const finished = new Promise<{ text: string; error?: string }>((resolve) => {
      timer = setTimeout(
        () => resolve({ text: '', error: `no reply within ${options.timeoutMs / 1000} s` }),
        options.timeoutMs,
      );
      stop = h.provider.subscribe((e: AgentEvent) => {
        if (e.sessionId !== session.id) return;
        if (e.type === 'tool.start') steps++;
        if (e.type === 'error')
          resolve({ text: '', error: String(e.payload.message ?? 'harness error') });
        if (e.type === 'message.complete')
          resolve({
            text: String(e.payload.text ?? ''),
            ...(e.payload.error ? { error: String(e.payload.error) } : {}),
          });
      });
    });
    await h.provider.submit(session.id, h.profile, prompt);
    const done = await finished;
    reply = done.text;
    error = done.error;
    if (error) await h.provider.cancel(session.id, h.profile).catch(() => {});
    const ms = Date.now() - started;
    const usage = await h.provider.usage?.(session.id).catch(() => undefined);
    const metered = tokensBefore !== undefined ? (h.tokens?.() ?? 0) - tokensBefore : undefined;
    const verdict = error ? { pass: false, why: error } : judge(task, outcome(dir, reply));
    return {
      harness: h.name,
      task: task.id,
      attempt,
      ...verdict,
      reply,
      steps,
      ms,
      ...(usage?.conversation
        ? { tokens: usage.conversation.tokens, cost: usage.conversation.cost }
        : metered
          ? { tokens: metered }
          : {}),
      ...(error ? { error } : {}),
    };
  } catch (e) {
    return {
      harness: h.name,
      task: task.id,
      attempt,
      pass: false,
      why: `harness error: ${String(e)}`,
      reply,
      steps,
      ms: Date.now() - started,
      error: String(e),
    };
  } finally {
    clearTimeout(timer);
    stop();
  }
}

/** Every task, k times, on every harness (one at a time, so harnesses never compete). */
export async function runArena(
  harnesses: Harness[],
  taskList: ArenaTask[],
  options: RunOptions = {},
): Promise<TaskRun[]> {
  const k = options.k ?? 3;
  const runId = options.runId ?? new Date().toISOString().replace(/[:.]/g, '-');
  const timeoutMs = options.timeoutMs ?? 300_000;
  const runs: TaskRun[] = [];
  for (const h of harnesses)
    for (const t of taskList)
      for (let attempt = 1; attempt <= k; attempt++) {
        const run = await runTask(h, t, attempt, { runId, timeoutMs });
        runs.push(run);
        options.onRun?.(run);
      }
  return runs;
}
