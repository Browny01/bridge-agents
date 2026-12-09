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
  /** Multi-turn tasks: messages answered, and conversations used. */
  turns?: number;
  sessions?: number;
  error?: string;
}

export interface RunOptions {
  /** Attempts per task (pass^k needs k ≥ 2). */
  k?: number;
  /** Folder name under each harness's workdir; defaults to a timestamp. */
  runId?: string;
  /** Per-task limit in milliseconds (all of a task's turns together). */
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
  return judgeWith((x) => task.check(x), o);
}

function judgeWith(check: (o: Outcome) => Verdict, o: Outcome): Verdict {
  try {
    return check(o);
  } catch (e) {
    return { pass: false, why: `check failed: ${String(e)}` };
  }
}

/** The messages a task sends, in order: its prompt, then its turns. */
export function messagesOf(task: ArenaTask, dir: string) {
  return [{ text: task.prompt, fresh: true, check: task.promptCheck }, ...(task.turns ?? [])].map(
    (m) => ({ ...m, text: m.text.replaceAll('{dir}', dir) }),
  );
}

/**
 * Sends a task's prompt and turns to one harness, waiting for each reply before the next, and
 * judges the folder. A turn marked `fresh` opens a new conversation. A turn that errors, times
 * out or fails its own check ends the run there. `timeoutMs` covers the whole task.
 */
export async function runTask(
  h: Harness,
  task: ArenaTask,
  attempt: number,
  options: { runId: string; timeoutMs: number },
): Promise<TaskRun> {
  const dir = prepare(h.workdir, options.runId, task, attempt);
  const messages = messagesOf(task, dir);
  const started = Date.now();
  const timedOut = Symbol('task timed out');
  let timer: ReturnType<typeof setTimeout> | undefined;
  const deadline = new Promise<typeof timedOut>((resolve) => {
    timer = setTimeout(() => resolve(timedOut), options.timeoutMs);
  });
  const timeout = `no reply within ${options.timeoutMs / 1000} s`;
  const tokensBefore = h.tokens?.();
  const sessions: string[] = [];
  let current = '';
  let steps = 0;
  let turns = 0;
  let reply = '';
  let error: string | undefined;
  let verdict: Verdict | undefined;
  let settle: ((r: { text: string; error?: string }) => void) | undefined;
  const stop = h.provider.subscribe((e: AgentEvent) => {
    if (!current || e.sessionId !== current) return;
    if (e.type === 'tool.start') steps++;
    if (e.type === 'error')
      settle?.({ text: '', error: String(e.payload.message ?? 'harness error') });
    if (e.type === 'message.complete')
      settle?.({
        text: String(e.payload.text ?? ''),
        ...(e.payload.error ? { error: String(e.payload.error) } : {}),
      });
  });
  const base = { harness: h.name, task: task.id, attempt };
  try {
    for (const [i, m] of messages.entries()) {
      const label = messages.length > 1 ? `turn ${i + 1}: ` : '';
      if (m.fresh || !current) {
        current = '';
        const session = await Promise.race([
          h.provider.create(h.profile, h.model, h.modelProvider),
          deadline,
        ]);
        if (session === timedOut) {
          error = label + timeout;
          break;
        }
        current = session.id;
        sessions.push(current);
      }
      const done = new Promise<{ text: string; error?: string }>((resolve) => {
        settle = resolve;
      });
      const result = await Promise.race([
        Promise.all([h.provider.submit(current, h.profile, m.text), done]).then(
          ([, reply]) => reply,
        ),
        deadline,
      ]);
      settle = undefined;
      reply = result === timedOut ? '' : result.text;
      if (result === timedOut || result.error) {
        error = label + (result === timedOut ? timeout : result.error);
        await Promise.race([h.provider.cancel(current, h.profile).catch(() => {}), deadline]);
        break;
      }
      turns++;
      const last = i === messages.length - 1;
      const v = last ? judge(task, outcome(dir, reply)) : undefined;
      const turnCheck = m.check && judgeWith(m.check, outcome(dir, reply));
      if (turnCheck && !turnCheck.pass) {
        verdict = { pass: false, why: `${label}${turnCheck.why}` };
        break;
      }
      if (v) verdict = v;
    }
    const ms = Date.now() - started;
    // Each conversation's usage once (it already covers all of its turns).
    const usageResult = await Promise.race([
      Promise.all(sessions.map((s) => h.provider.usage?.(s).catch(() => undefined))),
      deadline,
    ]);
    const usages = usageResult === timedOut ? [] : usageResult;
    const reported = usages.every((u) => u?.conversation) && usages.length > 0;
    const metered = tokensBefore !== undefined ? (h.tokens?.() ?? 0) - tokensBefore : undefined;
    const final = error
      ? { pass: false, why: error }
      : (verdict ?? { pass: false, why: 'no verdict' });
    return {
      ...base,
      ...final,
      reply,
      steps,
      ms,
      ...(messages.length > 1 ? { turns, sessions: sessions.length } : {}),
      ...(reported
        ? {
            tokens: usages.reduce((n, u) => n + (u!.conversation!.tokens ?? 0), 0),
            cost: usages.reduce((n, u) => n + (u!.conversation!.cost ?? 0), 0),
          }
        : metered
          ? { tokens: metered }
          : {}),
      ...(error ? { error } : {}),
    };
  } catch (e) {
    if (current)
      await Promise.race([h.provider.cancel(current, h.profile).catch(() => {}), deadline]);
    return {
      ...base,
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
