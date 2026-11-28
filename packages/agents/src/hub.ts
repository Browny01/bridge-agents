import type { AgentEvent, AgentProvider } from '@bridge/core';

/**
 * Bridge Hub: lets agents from different platforms talk to each other from any conversation.
 *
 * It only needs `AgentProvider`, so Hermes, OpenClaw, Ollama models and A2A agents all take part
 * the same way. Collaboration is carried in plain text (no platform needs to know about Bridge):
 * an agent that wants help replies with a `bridge-ask` block, Bridge routes it to the other
 * agent and hands the answer back.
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
/** Removes ask blocks, including one that is still streaming in. */
export function stripAskRequests(text: string) {
  return text
    .replace(/```bridge-ask[\s\S]*?```/g, '')
    .replace(/```bridge-ask[\s\S]*$/, '')
    .trim();
}
// ───────────── prompts ─────────────
export function rosterText(agents: HubAgent[]) {
  return agents
    .slice(0, 12)
    .map((a) => `- ${a.label} (${a.platform})${a.description ? `: ${a.description}` : ''}`)
    .join('\n');
}
export const PEERS_OPEN = '<bridge-peers>';
export const PEERS_CLOSE = '</bridge-peers>';
export const REPLY_OPEN = '<bridge-peer-reply>';
export const REPLY_CLOSE = '</bridge-peer-reply>';

/** Short note added once per conversation so an agent knows it can ask the others. */
export function peerBrief(self: HubAgent, agents: HubAgent[]) {
  const others = agents.filter((a) => a.key !== self.key);
  if (!others.length) return '';
  return `${PEERS_OPEN}
Bridge connects you to other agents. When another agent would genuinely help, or the work splits into parts, ask them by putting this in your reply (a JSON array asks several at once and they work in parallel):
\`\`\`bridge-ask
{"to": "<agent name>", "task": "<complete, self-contained request>"}
\`\`\`
Bridge delivers their answers to you in the next message; then continue and answer the user. Otherwise just do the work yourself and never mention this note.
Agents you can ask:
${rosterText(others)}
${PEERS_CLOSE}

`;
}
export function askPrompt(from: HubAgent, task: string) {
  return `${from.label} (another agent, via Bridge) needs your help:\n\n${task}\n\nReply with your answer only. It is passed straight back to ${from.label}.`;
}
/** The follow-up message that carries peers' answers back to the asking agent. */
export function peerReplyText(
  results: { agent: string; task: string; output: string; error?: string }[],
) {
  const body = results
    .map(
      (r) =>
        `### ${r.agent}\nYou asked: ${r.task.slice(0, 200)}\n${r.error ? `(could not answer: ${r.error})` : r.output || '(empty answer)'}`,
    )
    .join('\n\n');
  return `${REPLY_OPEN}\n${body}\n${REPLY_CLOSE}\n\nUse this to continue and answer the user.`;
}
/** Hides Bridge's own plumbing from a user message that was stored with the agent. */
export function visiblePeerText(text: string) {
  const reply = text.indexOf(REPLY_OPEN);
  if (reply >= 0) return '';
  return text.replace(new RegExp(`${PEERS_OPEN}[\\s\\S]*?${PEERS_CLOSE}\\s*`, 'g'), '').trim();
}
export function peerReplyParts(text: string): { agent: string; text: string }[] | undefined {
  const start = text.indexOf(REPLY_OPEN);
  const end = text.indexOf(REPLY_CLOSE);
  if (start < 0 || end < 0) return undefined;
  return text
    .slice(start + REPLY_OPEN.length, end)
    .split(/^### /m)
    .map((part) => part.trim())
    .filter(Boolean)
    .map((part) => {
      const [agent = '', ...rest] = part.split('\n');
      return {
        agent: agent.trim(),
        text: rest
          .join('\n')
          .replace(/^You asked:.*\n?/, '')
          .trim(),
      };
    });
}
