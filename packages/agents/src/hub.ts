import type { AgentEvent, AgentProvider } from '@bridge/core';

/**
 * Bridge Hub: lets agents from different platforms work together.
 *
 * It only needs `AgentProvider`, so Hermes, OpenClaw, Ollama models and A2A agents all take part
 * the same way. Collaboration is carried in plain text prompts (no platform needs to know about
 * Bridge), and Bridge itself routes the messages.
 */
export interface HubAgent {
  /** Stable key: `${connectionId}:${profileId}`. */
  key: string;
  /** Unique display label used in prompts, for example `Research` or `Research (OpenClaw)`. */
  label: string;
  platform: string;
  description?: string;
  provider: AgentProvider;
  profile: string;
}
export interface Team {
  id: string;
  name: string;
  /** Agent that plans the work and writes the final answer. */
  lead: string;
  members: string[];
  /** `plan` splits a goal into steps; `roundtable` lets agents respond to each other in turns. */
  mode: 'plan' | 'roundtable';
  rounds: number;
  /** Whether an agent may ask a teammate directly while working: never, with your OK, or freely. */
  peerAsk: 'off' | 'ask' | 'auto';
}

// ───────────── single-agent conversations ─────────────
export interface AgentChannel {
  send(prompt: string, onDelta?: (text: string) => void): Promise<string>;
  close(): void;
}
const TURN_TIMEOUT_MS = 15 * 60_000;

/** Opens one private conversation with an agent and exchanges messages until closed. */
export async function openChannel(agent: HubAgent, signal?: AbortSignal): Promise<AgentChannel> {
  const { provider, profile } = agent;
  const snapshot = await provider.create(profile);
  const id = snapshot.id;
  let closed = false;
  return {
    send(prompt, onDelta) {
      return new Promise<string>((resolve, reject) => {
        let text = '';
        const finish = (action: () => void) => {
          clearTimeout(timer);
          stop();
          signal?.removeEventListener('abort', onAbort);
          action();
        };
        const onAbort = () => {
          void provider.cancel(id, profile).catch(() => {});
          finish(() => reject(new DOMException('Cancelled', 'AbortError')));
        };
        const timer = setTimeout(
          () => finish(() => reject(new Error(`${agent.label} took too long to answer.`))),
          TURN_TIMEOUT_MS,
        );
        const stop = provider.subscribe((event: AgentEvent) => {
          if (event.sessionId !== id) return;
          if (event.type === 'message.delta' && typeof event.payload.text === 'string') {
            text += event.payload.text;
            onDelta?.(event.payload.text);
          } else if (event.type === 'message.complete') {
            const final = typeof event.payload.text === 'string' ? event.payload.text : '';
            const error = typeof event.payload.error === 'string' ? event.payload.error : '';
            finish(() =>
              error && !(final || text)
                ? reject(new Error(error))
                : resolve((final || text).trim()),
            );
          } else if (event.type === 'connection.closed') {
            finish(() => reject(new Error(`${agent.label} disconnected.`)));
          }
        });
        if (signal?.aborted) return onAbort();
        signal?.addEventListener('abort', onAbort, { once: true });
        provider.submit(id, profile, prompt).catch((e: unknown) => finish(() => reject(e)));
      });
    },
    close() {
      if (closed) return;
      closed = true;
      const forget = (provider as { forget?: (id: string) => Promise<void> }).forget;
      void forget?.call(provider, id);
    },
  };
}
export async function askAgent(
  agent: HubAgent,
  prompt: string,
  options: { signal?: AbortSignal; onDelta?: (text: string) => void } = {},
) {
  const channel = await openChannel(agent, options.signal);
  try {
    return await channel.send(prompt, options.onDelta);
  } finally {
    channel.close();
  }
}

// ───────────── protocol parsing ─────────────
export function findAgent(agents: HubAgent[], name: string): HubAgent | undefined {
  const wanted = name.trim().toLowerCase();
  if (!wanted) return undefined;
  const exact = agents.find(
    (a) => a.key.toLowerCase() === wanted || a.label.toLowerCase() === wanted,
  );
  if (exact) return exact;
  const loose = agents.filter(
    (a) => a.label.toLowerCase().startsWith(wanted) || a.profile.toLowerCase() === wanted,
  );
  return loose.length === 1 ? loose[0] : undefined;
}
export interface AskRequest {
  to: string;
  task: string;
}
/** Extracts ```bridge-ask {"to": "...", "task": "..."}``` requests an agent made to a teammate. */
export function parseAskRequests(text: string): AskRequest[] {
  const requests: AskRequest[] = [];
  for (const match of text.matchAll(/```bridge-ask\s*([\s\S]*?)```/g)) {
    try {
      const value: unknown = JSON.parse(match[1]!);
      for (const item of Array.isArray(value) ? value : [value]) {
        const { to, task } = (item ?? {}) as Record<string, unknown>;
        if (typeof to === 'string' && typeof task === 'string' && task.trim())
          requests.push({ to, task });
      }
    } catch {
      // A malformed block is ignored; the agent can still answer on its own.
    }
  }
  return requests.slice(0, 3);
}
export function stripAskRequests(text: string) {
  return text.replace(/```bridge-ask[\s\S]*?```/g, '').trim();
}
export interface PlanStep {
  id: string;
  agent: string;
  task: string;
  dependsOn: string[];
}
export function parsePlan(text: string, maxSteps = 8): PlanStep[] | undefined {
  const candidates = [
    ...[...text.matchAll(/```(?:json|bridge-plan)?\s*([\s\S]*?)```/g)].map((m) => m[1]!),
    text.slice(text.indexOf('{'), text.lastIndexOf('}') + 1),
  ];
  for (const candidate of candidates) {
    try {
      const value = JSON.parse(candidate) as { steps?: unknown };
      if (!Array.isArray(value.steps)) continue;
      const steps = value.steps
        .map((raw, index): PlanStep | undefined => {
          const s = (raw ?? {}) as Record<string, unknown>;
          if (typeof s.agent !== 'string' || typeof s.task !== 'string' || !s.task.trim())
            return undefined;
          return {
            id: typeof s.id === 'string' && s.id ? s.id : `s${index + 1}`,
            agent: s.agent,
            task: s.task,
            dependsOn: Array.isArray(s.dependsOn) ? s.dependsOn.map(String) : [],
          };
        })
        .filter((s): s is PlanStep => !!s)
        .slice(0, maxSteps);
      if (!steps.length) continue;
      const ids = new Set(steps.map((s) => s.id));
      if (ids.size !== steps.length) continue;
      for (const s of steps) s.dependsOn = s.dependsOn.filter((d) => ids.has(d) && d !== s.id);
      return acyclic(steps) ? steps : undefined;
    } catch {
      // try the next candidate
    }
  }
  return undefined;
}
function acyclic(steps: PlanStep[]) {
  const done = new Set<string>();
  let progressed = true;
  while (done.size < steps.length && progressed) {
    progressed = false;
    for (const s of steps)
      if (!done.has(s.id) && s.dependsOn.every((d) => done.has(d))) {
        done.add(s.id);
        progressed = true;
      }
  }
  return done.size === steps.length;
}

// ───────────── prompts ─────────────
export function rosterText(agents: HubAgent[]) {
  return agents
    .map((a) => `- ${a.label} (${a.platform})${a.description ? `: ${a.description}` : ''}`)
    .join('\n');
}
const peerRules = (self: HubAgent, teammates: HubAgent[]) =>
  `If you need a teammate's help, you may ask one directly by replying with a block like:
\`\`\`bridge-ask
{"to": "<teammate name>", "task": "<self-contained question or request>"}
\`\`\`
Bridge will deliver it and send you the answer. Teammates you can ask:
${rosterText(teammates.filter((t) => t.key !== self.key))}
Only ask when it truly helps; otherwise just do the work.`;
export function plannerPrompt(goal: string, lead: HubAgent, members: HubAgent[]) {
  return `You are ${lead.label}, leading a small team through Bridge. Split the goal into steps and assign each step to the best teammate. Use as few steps as the goal needs; steps with no dependencies run in parallel.

Team:
${rosterText(members)}

Goal:
${goal}

Reply with ONLY a JSON object in a code block, no other text:
\`\`\`json
{"steps": [{"id": "s1", "agent": "<teammate name>", "task": "<complete, self-contained instructions>", "dependsOn": []}]}
\`\`\`
"dependsOn" lists step ids whose results the step needs. If the goal is simple, use a single step, or answer it yourself with a single step assigned to you.`;
}
export function stepPrompt(
  goal: string,
  step: { task: string },
  inputs: { agent: string; task: string; output: string }[],
  extra = '',
) {
  const context = inputs.length
    ? `\n\nResults from earlier steps:\n${inputs.map((i) => `### ${i.agent} (${i.task.slice(0, 100)})\n${i.output}`).join('\n\n')}`
    : '';
  return `You are part of a multi-agent team coordinated by Bridge. Overall goal: ${goal}

Your step:
${step.task}${context}

Give your complete result for this step. Be concrete: your answer is passed to teammates and combined into the final result.${extra ? `\n\n${extra}` : ''}`;
}
export function synthesisPrompt(
  goal: string,
  results: { agent: string; task: string; output: string }[],
) {
  return `Your teammates finished their steps. Combine their work into the final answer for the user.

Goal:
${goal}

Results:
${results.map((r) => `### ${r.agent}: ${r.task.slice(0, 120)}\n${r.output || '(no output)'}`).join('\n\n')}

Write the final answer directly to the user. Do not mention the planning process unless it matters.`;
}
export function roundtablePrompt(
  goal: string,
  self: HubAgent,
  teammates: HubAgent[],
  fresh: { agent: string; text: string }[],
  round: number,
  rounds: number,
  first: boolean,
) {
  const head = first
    ? `You are ${self.label} in a roundtable discussion run by Bridge with these teammates:\n${rosterText(teammates)}\n\nTopic:\n${goal}\n\n`
    : '';
  const heard = fresh.length
    ? `New contributions since your last turn:\n${fresh.map((f) => `### ${f.agent}\n${f.text}`).join('\n\n')}\n\n`
    : '';
  return `${head}${heard}Round ${round} of ${rounds}. Add your perspective, building on what others said and disagreeing where you have reason to. Keep it focused. If you have nothing to add, reply exactly: PASS`;
}

// ───────────── team runs ─────────────
export type StepStatus = 'pending' | 'running' | 'done' | 'error' | 'skipped';
export interface RunStep {
  id: string;
  agentKey: string;
  agent: string;
  task: string;
  dependsOn: string[];
  status: StepStatus;
  output: string;
  error?: string;
  asks: { to: string; task: string; output: string; status: 'running' | 'done' | 'error' }[];
}
export interface TeamRun {
  id: string;
  teamId: string;
  goal: string;
  status: 'planning' | 'running' | 'synthesizing' | 'done' | 'error' | 'cancelled';
  steps: RunStep[];
  /** Roundtable contributions in order. */
  turns: { agent: string; round: number; text: string }[];
  final: string;
  note?: string;
  error?: string;
  startedAt: number;
}
export interface RunOptions {
  team: Team;
  goal: string;
  agents: HubAgent[];
  signal?: AbortSignal;
  onUpdate?: (run: TeamRun) => void;
  /** Called before one agent contacts another outside the plan; resolve false to refuse. */
  confirmAsk?: (from: HubAgent, to: HubAgent, task: string) => Promise<boolean>;
  maxParallel?: number;
}

export async function runTeam(options: RunOptions): Promise<TeamRun> {
  const { team, goal, agents, signal } = options;
  const lead = agents.find((a) => a.key === team.lead);
  const members = team.members
    .map((key) => agents.find((a) => a.key === key))
    .filter((a): a is HubAgent => !!a);
  const run: TeamRun = {
    id: crypto.randomUUID(),
    teamId: team.id,
    goal,
    status: 'planning',
    steps: [],
    turns: [],
    final: '',
    startedAt: Date.now(),
  };
  const update = () => options.onUpdate?.(structuredClone(run));
  const channels = new Map<string, AgentChannel>();
  const channel = async (agent: HubAgent) => {
    let c = channels.get(agent.key);
    if (!c) channels.set(agent.key, (c = await openChannel(agent, signal)));
    return c;
  };
  try {
    if (!lead) throw new Error('The team lead is no longer connected.');
    const roster = [lead, ...members.filter((m) => m.key !== lead.key)];
    update();
    if (team.mode === 'roundtable') await roundtable(roster);
    else await planned(roster);
    run.status = 'done';
  } catch (e) {
    if (signal?.aborted) run.status = 'cancelled';
    else {
      run.status = 'error';
      run.error = e instanceof Error ? e.message : String(e);
    }
  } finally {
    for (const c of channels.values()) c.close();
  }
  update();
  return run;

  async function planned(roster: HubAgent[]) {
    const leadChannel = await channel(roster[0]!);
    const planText = await leadChannel.send(plannerPrompt(goal, roster[0]!, roster));
    const plan = parsePlan(planText);
    if (!plan) {
      run.final = planText;
      run.note = 'The lead answered directly without splitting the work.';
      return;
    }
    run.steps = plan.map((s) => {
      const agent = findAgent(roster, s.agent) ?? roster[0]!;
      return {
        id: s.id,
        agentKey: agent.key,
        agent: agent.label,
        task: s.task,
        dependsOn: s.dependsOn,
        status: 'pending',
        output: '',
        asks: [],
      };
    });
    run.status = 'running';
    update();
    await execute(roster);
    run.status = 'synthesizing';
    update();
    const results = run.steps
      .filter((s) => s.status === 'done')
      .map((s) => ({ agent: s.agent, task: s.task, output: s.output }));
    if (!results.length) throw new Error('No step finished, so there is nothing to combine.');
    run.final = await leadChannel.send(synthesisPrompt(goal, results));
  }

  async function execute(roster: HubAgent[]) {
    const limit = Math.max(1, options.maxParallel ?? 3);
    const running = new Set<Promise<void>>();
    const finished = (s: RunStep) =>
      s.status === 'done' || s.status === 'error' || s.status === 'skipped';
    for (;;) {
      if (signal?.aborted) throw new DOMException('Cancelled', 'AbortError');
      for (const s of run.steps) {
        if (s.status !== 'pending') continue;
        const deps = s.dependsOn.map((d) => run.steps.find((x) => x.id === d)!);
        if (deps.some((d) => d.status === 'error' || d.status === 'skipped')) {
          s.status = 'skipped';
          s.error = 'A step this one depends on did not finish.';
          update();
        } else if (running.size < limit && deps.every((d) => d.status === 'done')) {
          s.status = 'running';
          update();
          const task: Promise<void> = step(s, roster).finally(() => running.delete(task));
          running.add(task);
        }
      }
      if (run.steps.every(finished)) break;
      if (!running.size) break;
      await Promise.race(running);
    }
    await Promise.allSettled(running);
  }

  async function step(s: RunStep, roster: HubAgent[]) {
    try {
      const agent = roster.find((a) => a.key === s.agentKey)!;
      const inputs = s.dependsOn.map((d) => {
        const dep = run.steps.find((x) => x.id === d)!;
        return { agent: dep.agent, task: dep.task, output: dep.output };
      });
      const c = await channel(agent);
      let reply = await c.send(
        stepPrompt(goal, s, inputs, team.peerAsk !== 'off' ? peerRules(agent, roster) : ''),
        (text) => {
          s.output += text;
          update();
        },
      );
      s.output = '';
      for (let hop = 0; team.peerAsk !== 'off' && hop < 2; hop++) {
        const requests = parseAskRequests(reply);
        if (!requests.length) break;
        const answers: string[] = [];
        for (const request of requests) {
          const peer = findAgent(
            roster.filter((a) => a.key !== agent.key),
            request.to,
          );
          const entry: RunStep['asks'][number] = {
            to: peer?.label ?? request.to,
            task: request.task,
            output: '',
            status: 'running',
          };
          s.asks.push(entry);
          update();
          if (!peer) {
            entry.status = 'error';
            entry.output = `No teammate named “${request.to}”.`;
          } else if (
            team.peerAsk === 'ask' &&
            options.confirmAsk &&
            !(await options.confirmAsk(agent, peer, request.task))
          ) {
            entry.status = 'error';
            entry.output = 'The user declined this request.';
          } else {
            try {
              entry.output = await askAgent(
                peer,
                `${agent.label} (a teammate on this Bridge team) asks you:\n\n${request.task}\n\nGive a direct, complete answer.`,
                { signal },
              );
              entry.status = 'done';
            } catch (e) {
              if (signal?.aborted) throw e;
              entry.status = 'error';
              entry.output = e instanceof Error ? e.message : String(e);
            }
          }
          answers.push(`### ${entry.to}\n${entry.output}`);
          update();
        }
        reply = await c.send(
          `Answers from your teammates:\n\n${answers.join('\n\n')}\n\nNow finish your step and give its complete result.`,
        );
      }
      s.output = stripAskRequests(reply);
      s.status = 'done';
    } catch (e) {
      if (signal?.aborted) throw e;
      s.status = 'error';
      s.error = e instanceof Error ? e.message : String(e);
    }
    update();
  }

  async function roundtable(roster: HubAgent[]) {
    run.status = 'running';
    const rounds = Math.min(Math.max(team.rounds, 1), 4);
    const heard = new Map<string, number>();
    const spoken = new Set<string>();
    for (let round = 1; round <= rounds; round++) {
      let anyone = false;
      for (const agent of roster) {
        if (signal?.aborted) throw new DOMException('Cancelled', 'AbortError');
        const since = heard.get(agent.key) ?? 0;
        const fresh = run.turns
          .slice(since)
          .filter((t) => t.agent !== agent.label)
          .map((t) => ({ agent: t.agent, text: t.text }));
        heard.set(agent.key, run.turns.length);
        const c = await channel(agent);
        let reply: string;
        try {
          reply = await c.send(
            roundtablePrompt(goal, agent, roster, fresh, round, rounds, !spoken.has(agent.key)),
          );
        } catch (e) {
          if (signal?.aborted) throw e;
          run.turns.push({
            agent: agent.label,
            round,
            text: `(${e instanceof Error ? e.message : 'could not respond'})`,
          });
          update();
          continue;
        }
        spoken.add(agent.key);
        heard.set(agent.key, run.turns.length);
        if (/^pass\.?$/i.test(reply.trim())) continue;
        anyone = true;
        run.turns.push({ agent: agent.label, round, text: reply });
        update();
      }
      if (!anyone) break;
    }
    run.status = 'synthesizing';
    update();
    const results = run.turns.map((t) => ({
      agent: t.agent,
      task: `round ${t.round}`,
      output: t.text,
    }));
    if (!results.length) throw new Error('Nobody contributed to the discussion.');
    const lead = roster[0]!;
    run.final = await (
      await channel(lead)
    ).send(
      `${synthesisPrompt(goal, results)}\n\n(You took part in this discussion; write the conclusion.)`,
    );
  }
}
