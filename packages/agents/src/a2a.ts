import type { AgentAttachment, AgentProfile } from '@bridge/core';
import { describeHttpFailure, LocalProvider, type TurnContext, type TurnResult } from './local';
import { SseParser, type AgentHttp } from './http';
import type { SessionStore } from './local';

/** Agent2Agent protocol client. Bridge talks to one A2A agent per connection. */
type Json = Record<string, unknown>;
type Binding = { kind: 'jsonrpc'; path: string; v1: boolean } | { kind: 'rest'; path: string };
interface Card {
  name?: string;
  description?: string;
  url?: string;
  version?: string;
  protocolVersion?: string;
  preferredTransport?: string;
  supportedInterfaces?: { url?: string; protocolBinding?: string; protocolVersion?: string }[];
  additionalInterfaces?: { url?: string; transport?: string }[];
  capabilities?: { streaming?: boolean };
  skills?: { id?: string; name?: string; description?: string }[];
}
export type A2AState =
  | 'submitted'
  | 'working'
  | 'completed'
  | 'failed'
  | 'canceled'
  | 'rejected'
  | 'input-required'
  | 'auth-required'
  | 'unknown';

const isObject = (value: unknown): value is Json =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/** v0.3 uses `input-required`; v1.0 uses `TASK_STATE_INPUT_REQUIRED`. */
export function normalizeState(raw: unknown): A2AState {
  const value = String(raw ?? '')
    .replace(/^TASK_STATE_/, '')
    .toLowerCase()
    .replaceAll('_', '-');
  return (
    [
      'submitted',
      'working',
      'completed',
      'failed',
      'canceled',
      'rejected',
      'input-required',
      'auth-required',
    ] as const
  ).includes(value as never)
    ? (value as A2AState)
    : value === 'cancelled'
      ? 'canceled'
      : 'unknown';
}
/** Reads text from v0.3 (`{kind:'text',text}`) and v1.0 (`{text}`) parts. */
export function partsText(parts: unknown): string {
  if (!Array.isArray(parts)) return '';
  return parts
    .map((part) => (isObject(part) && typeof part.text === 'string' ? part.text : ''))
    .filter(Boolean)
    .join('\n');
}
function messageText(message: unknown): string {
  return isObject(message) ? partsText(message.parts) : '';
}
function artifactsText(artifacts: unknown): string {
  return Array.isArray(artifacts)
    ? artifacts
        .map((a) => (isObject(a) ? partsText(a.parts) : ''))
        .filter(Boolean)
        .join('\n\n')
    : '';
}
const terminal = new Set<A2AState>(['completed', 'failed', 'canceled', 'rejected']);

export function pickBinding(card: Card): Binding {
  const interfaces = card.supportedInterfaces ?? [];
  const path = (url?: string) => {
    if (!url) return '';
    try {
      // Only the path is used. The host in a card is often an internal address.
      return new URL(url, 'http://placeholder.invalid').pathname.replace(/\/+$/, '');
    } catch {
      return '';
    }
  };
  const rest = interfaces.find((i) => i.protocolBinding === 'HTTP+JSON');
  if (rest) return { kind: 'rest', path: path(rest.url) };
  const rpc = interfaces.find((i) => i.protocolBinding === 'JSONRPC');
  if (rpc) return { kind: 'jsonrpc', path: path(rpc.url), v1: true };
  const transport = (card.preferredTransport ?? 'JSONRPC').toUpperCase();
  if (transport === 'HTTP+JSON') return { kind: 'rest', path: path(card.url) };
  if (transport === 'JSONRPC') return { kind: 'jsonrpc', path: path(card.url), v1: false };
  const extra = card.additionalInterfaces?.find((i) => i.transport?.toUpperCase() === 'JSONRPC');
  if (extra) return { kind: 'jsonrpc', path: path(extra.url), v1: false };
  throw new Error(
    `This agent only offers the ${transport} transport. Bridge supports JSON-RPC and HTTP+JSON.`,
  );
}

export class A2AProvider extends LocalProvider {
  private card: Card = {};
  private binding: Binding = { kind: 'jsonrpc', path: '', v1: false };
  private profileId = 'agent';
  constructor(
    http: AgentHttp,
    private readonly options: { path?: string } = {},
    store?: SessionStore,
  ) {
    super(http, store, 'a2a');
  }
  private root() {
    return (this.options.path ?? '').replace(/\/+$/, '');
  }
  async connect() {
    await this.restore();
    let response = await this.http.request({ path: `${this.root()}/.well-known/agent-card.json` });
    if (response.status === 404)
      response = await this.http.request({ path: `${this.root()}/.well-known/agent.json` });
    if (response.status < 200 || response.status >= 300)
      throw new Error(
        describeHttpFailure(response.status, response.body, {
          notFound:
            'No A2A agent card at /.well-known/agent-card.json. Check the address, or that this server speaks A2A.',
        }),
      );
    try {
      const parsed: unknown = JSON.parse(response.body);
      if (!isObject(parsed)) throw new Error('not an object');
      this.card = parsed as Card;
    } catch {
      throw new Error('The server returned an invalid A2A agent card.');
    }
    this.binding = pickBinding(this.card);
    this.profileId =
      (this.card.name ?? 'agent')
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, '-')
        .replace(/^-|-$/g, '') || 'agent';
  }
  async profiles(): Promise<AgentProfile[]> {
    const last = [...this.sessionRows.values()].toSorted((a, b) => b.startedAt - a.startedAt)[0];
    const skills = (this.card.skills ?? [])
      .map((s) => s.name ?? s.id)
      .filter(Boolean)
      .slice(0, 4)
      .join(', ');
    return [
      {
        id: this.profileId,
        name: this.card.name ?? 'A2A agent',
        preview: last?.messages.at(-1)?.content.slice(0, 160) ?? this.card.description ?? skills,
        sessionId: last?.id,
        lastActive: last?.startedAt,
      },
    ];
  }
  private part(a: AgentAttachment): Json | undefined {
    const v1 = this.binding.kind === 'rest' || (this.binding.kind === 'jsonrpc' && this.binding.v1);
    if (a.text !== undefined)
      return v1
        ? { text: `--- ${a.name} ---\n${a.text}` }
        : { kind: 'text', text: `--- ${a.name} ---\n${a.text}` };
    const bytes = a.dataUrl?.split(',')[1];
    if (!bytes) return undefined;
    return v1
      ? { raw: bytes, filename: a.name, mediaType: a.mime }
      : { kind: 'file', file: { bytes, name: a.name, mimeType: a.mime } };
  }
  private message(context: TurnContext): Json {
    const v1 = this.binding.kind === 'rest' || (this.binding.kind === 'jsonrpc' && this.binding.v1);
    const text = v1 ? { text: context.text } : { kind: 'text', text: context.text };
    const parts = [text, ...context.attachments.map((a) => this.part(a)).filter(Boolean)];
    const { contextId, taskId } = context.session.meta;
    return {
      ...(v1 ? { role: 'ROLE_USER' } : { kind: 'message', role: 'user' }),
      messageId: crypto.randomUUID(),
      parts,
      ...(contextId ? { contextId } : {}),
      ...(taskId ? { taskId } : {}),
    };
  }
  protected async runTurn(context: TurnContext): Promise<TurnResult> {
    const streaming = this.card.capabilities?.streaming === true;
    const message = this.message(context);
    const b = this.binding;
    // A card's URL usually names the full endpoint path, which may already include the root.
    const root = this.root();
    const base =
      root && (b.path === root || b.path.startsWith(`${root}/`)) ? b.path : `${root}${b.path}`;
    let request;
    if (b.kind === 'rest') {
      request = {
        path: `${base}/message:${streaming ? 'stream' : 'send'}`,
        method: 'POST' as const,
        headers: {
          'content-type': 'application/json',
          ...(streaming ? { accept: 'text/event-stream' } : {}),
        },
        body: JSON.stringify({ message }),
      };
    } else {
      const method = b.v1
        ? streaming
          ? 'SendStreamingMessage'
          : 'SendMessage'
        : streaming
          ? 'message/stream'
          : 'message/send';
      request = {
        path: base || '/',
        method: 'POST' as const,
        headers: {
          'content-type': 'application/json',
          ...(streaming ? { accept: 'text/event-stream' } : {}),
        },
        body: JSON.stringify({
          jsonrpc: '2.0',
          id: crypto.randomUUID(),
          method,
          params: {
            message,
            ...(b.v1 ? {} : { configuration: { blocking: true } }),
          },
        }),
      };
    }
    const outcome = { text: '', state: 'unknown' as A2AState, error: '', sawArtifact: false };
    const handle = (raw: unknown) => this.consume(raw, outcome, context);
    if (!streaming) {
      const response = await this.http.request(request, context.signal);
      if (response.status < 200 || response.status >= 300)
        return { error: describeHttpFailure(response.status, response.body) };
      try {
        handle(JSON.parse(response.body));
      } catch {
        return { error: 'The agent sent an unreadable response.' };
      }
    } else {
      const parser = new SseParser();
      const response = await this.http.stream(
        request,
        (chunk) => {
          for (const event of parser.push(chunk)) {
            try {
              handle(JSON.parse(event.data));
            } catch {
              // Ignore malformed events; the terminal task state still decides the outcome.
            }
          }
        },
        context.signal,
      );
      if (response.status < 200 || response.status >= 300)
        return { error: describeHttpFailure(response.status, response.body) };
    }
    if (outcome.error) return { error: outcome.error };
    if (outcome.state === 'failed' || outcome.state === 'rejected')
      return {
        error:
          outcome.text ||
          `The agent ${outcome.state === 'failed' ? 'failed' : 'rejected the request'}.`,
      };
    return {};
  }
  /** Folds v0.3 and v1.0 results and stream events into one outcome. */
  private consume(
    raw: unknown,
    outcome: { text: string; state: A2AState; error: string; sawArtifact: boolean },
    context: TurnContext,
  ) {
    if (!isObject(raw)) return;
    if (isObject(raw.error)) {
      outcome.error = String(raw.error.message ?? 'The agent reported an error.');
      return;
    }
    const value = isObject(raw.result) ? raw.result : raw;
    const meta = context.session.meta;
    const emit = (text: string) => {
      if (text) {
        outcome.text += text;
        context.delta(text);
      }
    };
    const setTask = (task: Json) => {
      if (typeof task.contextId === 'string') meta.contextId = task.contextId;
      const status = isObject(task.status) ? task.status : {};
      const state = normalizeState(status.state);
      outcome.state = state;
      if (state === 'input-required' || state === 'auth-required') {
        if (typeof task.id === 'string') meta.taskId = task.id;
      } else if (terminal.has(state)) delete meta.taskId;
      return { state, status };
    };
    const message = isObject(value.message) ? value.message : undefined;
    const task = isObject(value.task)
      ? value.task
      : value.kind === 'task' || (isObject(value.status) && typeof value.id === 'string')
        ? value
        : undefined;
    const statusUpdate = isObject(value.statusUpdate)
      ? value.statusUpdate
      : value.kind === 'status-update'
        ? value
        : undefined;
    const artifactUpdate = isObject(value.artifactUpdate)
      ? value.artifactUpdate
      : value.kind === 'artifact-update'
        ? value
        : undefined;
    if (task) {
      const { state, status } = setTask(task);
      if (!outcome.sawArtifact) {
        const text = artifactsText(task.artifacts) || messageText(status.message);
        // Snapshot of a finished task replaces anything partially streamed.
        if (
          text &&
          (terminal.has(state) || state === 'input-required' || state === 'auth-required') &&
          !outcome.text
        )
          emit(text);
      }
    } else if (statusUpdate) {
      if (typeof statusUpdate.contextId === 'string') meta.contextId = statusUpdate.contextId;
      const { state, status } = setTask({
        id: statusUpdate.taskId,
        contextId: statusUpdate.contextId,
        status: statusUpdate.status,
      });
      const text = messageText(status.message);
      if (
        text &&
        !outcome.sawArtifact &&
        (terminal.has(state) || state === 'input-required' || state === 'auth-required')
      )
        emit(text);
    } else if (artifactUpdate) {
      if (typeof artifactUpdate.contextId === 'string') meta.contextId = artifactUpdate.contextId;
      const artifact = isObject(artifactUpdate.artifact) ? artifactUpdate.artifact : {};
      const text = partsText(artifact.parts);
      if (text) {
        outcome.sawArtifact = true;
        emit(
          outcome.text && !artifactUpdate.append && !outcome.text.endsWith('\n')
            ? `\n\n${text}`
            : text,
        );
      }
    } else if (message || value.kind === 'message') {
      const m = message ?? value;
      if (typeof m.contextId === 'string') meta.contextId = m.contextId;
      emit(messageText(m));
      outcome.state = 'completed';
    }
  }
}
