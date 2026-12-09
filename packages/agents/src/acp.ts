import {
  noCapabilities,
  type AgentAttachment,
  type AgentCapabilities,
  type AgentEvent,
  type AgentMessage,
  type AgentProfile,
  type AgentProvider,
  type AgentSession,
  type Approval,
  type SessionSnapshot,
} from '@bridge/core';
import {
  inlineAttachment,
  MemorySessionStore,
  type LocalSession,
  type SessionStore,
} from './local';

/**
 * Agent Client Protocol (ACP) v1 client: newline-delimited JSON-RPC 2.0 over a local agent
 * process's stdin/stdout. Bridge is the ACP *client*; the agent (for example `muse acp`) is the
 * server. Shapes follow agentclientprotocol.com (protocol v1) and were recorded from Muse Code
 * 1.4.25 (`packages/agents/src/fixtures/fake-acp-agent.mjs` replays them).
 *
 * Bridge advertises no file-system or terminal client capabilities: the agent edits files in the
 * project folder with its own tools and asks through `session/request_permission`, which Bridge
 * shows as an approval card.
 */
export const ACP_PROTOCOL_VERSION = 1;
/** JSON-RPC error code ACP uses for `auth_required`. */
export const ACP_AUTH_REQUIRED = -32000;

/** One running agent process. The desktop app implements it with a scoped Tauri command. */
export interface AcpTransport {
  /** Writes one JSON-RPC message (a single line, without the newline). */
  send(line: string): Promise<void>;
  /** One complete stdout line per call. */
  onLine: ((line: string) => void) | null;
  /** The process ended; `stderr` is the tail of what it printed, for error messages. */
  onExit: ((info: { code: number | null; stderr: string }) => void) | null;
  close(): void;
}
export type AcpTransportFactory = () => Promise<AcpTransport>;

export interface AcpOptions {
  /** Profile id and platform preset, for example `muse-code`. */
  agentId: string;
  /** Display name, for example `Muse Code`. */
  name: string;
  /** Absolute project folder: every session is created there. */
  cwd: string;
  /** Shown when the agent answers `auth_required`. */
  loginHint?: string;
  clientInfo?: { name: string; version: string };
}

export class AcpError extends Error {
  constructor(
    message: string,
    readonly code?: number,
  ) {
    super(message);
  }
}

interface Pending {
  resolve(value: unknown): void;
  reject(error: Error): void;
  timer?: ReturnType<typeof setTimeout>;
}
interface InitializeResult {
  protocolVersion: number;
  agentCapabilities?: {
    loadSession?: boolean;
    promptCapabilities?: { image?: boolean; audio?: boolean; embeddedContext?: boolean };
    sessionCapabilities?: { list?: object | null; resume?: object | null };
  };
  agentInfo?: { name?: string; title?: string; version?: string };
  authMethods?: { id: string; name: string; description?: string }[];
}
type ContentBlock =
  | { type: 'text'; text: string }
  | { type: 'image'; mimeType: string; data: string }
  | { type: 'resource'; resource: { uri: string; mimeType?: string; text: string } }
  | { type: 'resource_link'; uri: string; name: string };
interface ToolCall {
  toolCallId: string;
  title?: string;
  kind?: string;
  status?: 'pending' | 'in_progress' | 'completed' | 'failed';
  content?: unknown[];
  locations?: { path: string; line?: number }[];
  rawInput?: unknown;
}
interface PermissionOption {
  optionId: string;
  name: string;
  kind: 'allow_once' | 'allow_always' | 'reject_once' | 'reject_always' | string;
}
interface Turn {
  answer: string;
  tools: Map<string, { name: string; detail: string; completed: boolean }>;
  cancelled?: boolean;
  plan?: string;
}
interface PendingPermission {
  sessionId: string;
  rpcId: number | string;
  /** Bridge choice → ACP optionId. */
  options: Map<string, string>;
}

const TIMEOUTS = { initialize: 30_000, session: 60_000, list: 30_000, load: 120_000 };
const kindChoice: Record<string, string> = {
  allow_once: 'once',
  allow_always: 'always',
  reject_once: 'deny',
};

/** Text for an ACP content block; non-text blocks become short placeholders. */
function blockText(block: unknown): string {
  const b = block as { type?: string; text?: string; name?: string; uri?: string };
  if (b?.type === 'text' && typeof b.text === 'string') return b.text;
  if (b?.type === 'resource_link')
    return typeof b.name === 'string' ? b.name : typeof b.uri === 'string' ? b.uri : '';
  if (b?.type === 'image') return '[image]';
  return '';
}
function toolContentText(content: unknown[] | undefined): string {
  if (!Array.isArray(content)) return '';
  return content
    .map((c) => {
      const item = c as {
        type?: string;
        content?: unknown;
        path?: string;
        newText?: string;
        oldText?: string | null;
      };
      if (item?.type === 'content') return blockText(item.content);
      if (item?.type === 'diff')
        return `${item.oldText == null ? 'Created' : 'Edited'} ${item.path ?? 'a file'}`;
      if (item?.type === 'terminal') return '[terminal output]';
      return '';
    })
    .filter(Boolean)
    .join('\n');
}
function toolDetail(call: ToolCall): string {
  const lines: string[] = [];
  if (call.kind) lines.push(`Kind: ${call.kind}`);
  if (Array.isArray(call.locations))
    for (const l of call.locations)
      if (typeof l?.path === 'string') lines.push(`${l.path}${l.line ? `:${l.line}` : ''}`);
  if (call.rawInput !== undefined) {
    const raw = JSON.stringify(call.rawInput, null, 2) ?? '';
    lines.push(raw.length > 4000 ? `${raw.slice(0, 4000)}…` : raw);
  }
  return lines.join('\n');
}
function planText(entries: { content?: string; status?: string }[]): string {
  return entries
    .map(
      (e) =>
        `${e.status === 'completed' ? '[x]' : e.status === 'in_progress' ? '[~]' : '[ ]'} ${e.content ?? ''}`,
    )
    .join('\n');
}

/**
 * An ACP agent (Muse Code, and later other ACP agents) as one Bridge agent. Sessions live in the
 * agent; Bridge keeps a device copy of titles and transcripts so they show even when the agent
 * cannot list or load sessions.
 */
export class AcpProvider implements AgentProvider {
  capabilities: AgentCapabilities = { ...noCapabilities, chat: true, approvals: true };
  readonly computer = {
    status: async () => ({
      supported: false,
      installed: false,
      running: false,
      missing: [],
      blocker: 'ACP agents do not provide a computer display.',
      lease: { holder: 'agent' as const, epoch: 0 },
      profile_key: '',
    }),
    start: () => Promise.reject(new Error('Computer display is not available for ACP agents.')),
    observe: () => Promise.reject(new Error('Computer display is not available for ACP agents.')),
    takeOver: () => Promise.reject(new Error('Computer display is not available for ACP agents.')),
    handBack: () => Promise.reject(new Error('Computer display is not available for ACP agents.')),
  };
  /** `unknown` until the agent first opens a session. */
  auth: 'unknown' | 'ok' | 'required' = 'unknown';
  info?: InitializeResult;
  private transport?: AcpTransport;
  private starting?: Promise<void>;
  private nextId = 1;
  private pending = new Map<number, Pending>();
  private listeners = new Set<(event: AgentEvent) => void>();
  private rows = new Map<string, LocalSession>();
  private loaded = false;
  /** Sessions opened (new or loaded) in the current agent process. */
  private live = new Set<string>();
  private turns = new Map<string, Turn>();
  private permissions = new Map<string, PendingPermission>();
  /** Collects `session/update` replay while `session/load` runs. */
  private replay = new Map<string, AgentMessage[]>();
  private saveTimer: ReturnType<typeof setTimeout> | undefined;
  private closed = false;

  constructor(
    private readonly factory: AcpTransportFactory,
    private readonly options: AcpOptions,
    private readonly store: SessionStore = new MemorySessionStore(),
  ) {}

  // ---- transport and JSON-RPC ----

  private async start() {
    if (this.starting) return this.starting;
    if (this.transport) return;
    if (this.closed) throw new AcpError(`${this.options.name} is disconnected.`);
    this.starting ??= (async () => {
      const transport = await this.factory();
      if (this.closed) {
        transport.close();
        throw new AcpError(`${this.options.name} is disconnected.`);
      }
      this.transport = transport;
      this.live.clear();
      transport.onLine = (line) => this.receive(line);
      transport.onExit = (info) => this.exited(transport, info);
      const result = (await this.call(
        'initialize',
        {
          protocolVersion: ACP_PROTOCOL_VERSION,
          clientCapabilities: {
            fs: { readTextFile: false, writeTextFile: false },
            terminal: false,
          },
          clientInfo: this.options.clientInfo ?? { name: 'bridge', version: '0.2.0' },
        },
        TIMEOUTS.initialize,
      )) as InitializeResult;
      if (result?.protocolVersion !== ACP_PROTOCOL_VERSION) {
        this.stopProcess();
        throw new AcpError(
          `${this.options.name} speaks ACP version ${String(result?.protocolVersion)}; Bridge supports version ${ACP_PROTOCOL_VERSION}.`,
        );
      }
      this.info = result;
      const prompt = result.agentCapabilities?.promptCapabilities;
      this.capabilities = {
        ...noCapabilities,
        chat: true,
        approvals: true,
        attachments: true,
        profiles: false,
      };
      if (!prompt?.image && !prompt?.embeddedContext) this.capabilities.attachments = false;
    })();
    try {
      await this.starting;
    } catch (e) {
      this.stopProcess();
      throw e;
    } finally {
      this.starting = undefined;
    }
  }
  private stopProcess() {
    const t = this.transport;
    this.transport = undefined;
    if (t) {
      t.onLine = null;
      t.onExit = null;
      t.close();
    }
    this.failAll(new AcpError(`${this.options.name} was stopped.`));
  }
  private failAll(error: Error) {
    for (const p of this.pending.values()) {
      clearTimeout(p.timer);
      p.reject(error);
    }
    this.pending.clear();
  }
  private exited(transport: AcpTransport, info: { code: number | null; stderr: string }) {
    if (this.transport !== transport) return;
    this.transport = undefined;
    transport.onLine = null;
    transport.onExit = null;
    transport.close();
    this.live.clear();
    const tail = info.stderr.trim().split('\n').slice(-3).join(' ').slice(0, 300);
    const message = `${this.options.name} stopped unexpectedly${info.code === null ? '' : ` (exit code ${info.code})`}.${tail ? ` ${tail}` : ''} Your message was not sent again; send it once more to retry.`;
    this.failAll(new AcpError(message));
    // Running turns end with an explicit error. Nothing is resubmitted.
    for (const sessionId of [...this.turns.keys()]) this.finishTurn(sessionId, message);
  }
  private async write(message: object) {
    if (!this.transport) throw new AcpError(`${this.options.name} is not running.`);
    await this.transport.send(JSON.stringify(message));
  }
  private call(method: string, params: unknown, timeout?: number): Promise<unknown> {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const entry: Pending = { resolve, reject };
      if (timeout)
        entry.timer = setTimeout(() => {
          this.pending.delete(id);
          reject(new AcpError(`${this.options.name} did not answer ${method} in time.`));
        }, timeout);
      this.pending.set(id, entry);
      this.write({ jsonrpc: '2.0', id, method, params }).catch((e: unknown) => {
        clearTimeout(entry.timer);
        this.pending.delete(id);
        reject(e instanceof Error ? e : new Error(String(e)));
      });
    });
  }
  private receive(line: string) {
    let message: {
      jsonrpc?: string;
      id?: number | string;
      method?: string;
      params?: Record<string, unknown>;
      result?: unknown;
      error?: { code?: number; message?: string };
    };
    try {
      message = JSON.parse(line) as typeof message;
    } catch {
      return; // ACP stdout carries JSON-RPC only; ignore anything else.
    }
    if (message?.jsonrpc !== '2.0') return;
    if (message.method !== undefined && typeof message.method !== 'string') return;
    if (message.method && (typeof message.id === 'number' || typeof message.id === 'string')) {
      this.request(message.id, message.method, message.params ?? {});
      return;
    }
    if (message.method) {
      if (message.method === 'session/update') this.update(message.params ?? {});
      return;
    }
    if (typeof message.id !== 'number') return;
    const hasResult = Object.hasOwn(message, 'result');
    const hasError = Object.hasOwn(message, 'error');
    if (hasResult === hasError) return;
    if (
      hasError &&
      (typeof message.error?.code !== 'number' || typeof message.error.message !== 'string')
    )
      return;
    const waiter = this.pending.get(message.id);
    if (!waiter) return;
    this.pending.delete(message.id);
    clearTimeout(waiter.timer);
    if (message.error)
      waiter.reject(
        new AcpError(message.error.message ?? 'The agent reported an error.', message.error.code),
      );
    else waiter.resolve(message.result);
  }
  /** Requests from the agent. Only permission requests are supported; the rest are refused. */
  private request(id: number | string, method: string, params: Record<string, unknown>) {
    if (method !== 'session/request_permission') {
      void this.write({
        jsonrpc: '2.0',
        id,
        error: { code: -32601, message: `Bridge does not support ${method}.` },
      }).catch(() => {});
      return;
    }
    const sessionId = typeof params.sessionId === 'string' ? params.sessionId : '';
    const call = (params.toolCall ?? {}) as ToolCall;
    const options = Array.isArray(params.options)
      ? (params.options as PermissionOption[]).filter(
          (option) => typeof option?.optionId === 'string' && typeof option.name === 'string',
        )
      : [];
    const turn = this.turns.get(sessionId);
    if (!options.length || !turn || turn.cancelled) {
      void this.write({ jsonrpc: '2.0', id, result: { outcome: { outcome: 'cancelled' } } }).catch(
        () => {},
      );
      return;
    }
    const map = new Map<string, string>();
    for (const o of options) {
      let choice = kindChoice[o.kind] ?? o.name;
      if (map.has(choice)) choice = o.name;
      if (!map.has(choice)) map.set(choice, o.optionId);
    }
    const approvalId = `acp-${sessionId}-${String(id)}`;
    if (this.permissions.has(approvalId)) return;
    this.permissions.set(approvalId, { sessionId, rpcId: id, options: map });
    const known = turn.tools.get(call.toolCallId);
    this.emit({
      type: 'approval.request',
      sessionId,
      payload: {
        request_id: approvalId,
        kind: 'approval',
        description: `${this.options.name} wants to: ${call.title ?? known?.name ?? 'use a tool'}`,
        command: toolDetail(call) || known?.detail || undefined,
        choices: [...map.keys()],
      },
    });
  }
  private update(params: Record<string, unknown>) {
    const sessionId = typeof params.sessionId === 'string' ? params.sessionId : '';
    const update = (params.update ?? {}) as Record<string, unknown> & { sessionUpdate?: string };
    const replay = this.replay.get(sessionId);
    if (replay) {
      this.collectReplay(replay, update);
      return;
    }
    const turn = this.turns.get(sessionId);
    if (update.sessionUpdate === 'session_info_update' && typeof update.title === 'string') {
      const row = this.rows.get(sessionId);
      if (row) {
        row.title = update.title.slice(0, 80);
        this.scheduleSave();
        this.emit({ type: 'sessions.changed', payload: {} });
      }
      return;
    }
    if (!turn) return;
    switch (update.sessionUpdate) {
      case 'agent_message_chunk': {
        const text = blockText(update.content);
        if (!text) return;
        turn.answer += text;
        this.emit({ type: 'message.delta', sessionId, payload: { text } });
        return;
      }
      case 'tool_call':
      case 'tool_call_update': {
        const call = update as unknown as ToolCall;
        if (typeof call.toolCallId !== 'string') return;
        const known = turn.tools.get(call.toolCallId);
        if (known?.completed) return;
        const completed = call.status === 'completed' || call.status === 'failed';
        if (!known) {
          const name = call.title ?? call.kind ?? 'Tool';
          const detail = toolDetail(call);
          turn.tools.set(call.toolCallId, { name, detail, completed });
          this.emit({
            type: 'tool.start',
            sessionId,
            payload: { tool_id: call.toolCallId, name, args_text: detail },
          });
        } else {
          known.completed = completed;
        }
        if (completed) this.toolDone(sessionId, call);
        return;
      }
      case 'plan': {
        const entries = Array.isArray(update.entries)
          ? (update.entries as { content?: string; status?: string }[]).filter(
              (entry) => typeof entry?.content === 'string',
            )
          : [];
        const text = planText(entries);
        const id = `plan-${sessionId}-${this.turnIndex(sessionId)}`;
        const done = entries.filter((e) => e.status === 'completed').length;
        if (turn.plan === undefined)
          this.emit({
            type: 'tool.start',
            sessionId,
            payload: { tool_id: id, name: 'Plan', args_text: text },
          });
        turn.plan = text;
        this.emit({
          type: 'tool.complete',
          sessionId,
          payload: { tool_id: id, result_text: text, summary: `${done} of ${entries.length} done` },
        });
        return;
      }
      default:
        // agent_thought_chunk, usage_update, available_commands_update, mode updates: not shown.
        return;
    }
  }
  private turnIndex(sessionId: string) {
    return this.rows.get(sessionId)?.messages.filter((m) => m.role === 'user').length ?? 0;
  }
  private toolDone(sessionId: string, call: ToolCall) {
    const text = toolContentText(call.content);
    this.emit({
      type: 'tool.complete',
      sessionId,
      payload: {
        tool_id: call.toolCallId,
        result_text: text || (call.status === 'failed' ? 'Failed' : 'Done'),
        summary: call.status === 'failed' ? 'Failed' : text.split('\n')[0]?.slice(0, 160),
      },
    });
  }
  private collectReplay(rows: AgentMessage[], update: Record<string, unknown>) {
    const kind = update.sessionUpdate;
    if (kind === 'user_message_chunk' || kind === 'agent_message_chunk') {
      const role = kind === 'user_message_chunk' ? 'user' : 'assistant';
      const text = blockText(update.content);
      if (!text) return;
      const last = rows.at(-1);
      if (last?.role === role) last.content += text;
      else rows.push({ id: crypto.randomUUID(), role, content: text });
    } else if (kind === 'tool_call') {
      const call = update as unknown as ToolCall;
      rows.push({
        id: `tool-${call.toolCallId}`,
        role: 'tool',
        content: '',
        tool: {
          id: call.toolCallId,
          name: call.title ?? call.kind ?? 'Tool',
          status: 'complete',
          detail: toolDetail(call),
        },
      });
    }
  }

  // ---- AgentProvider ----

  subscribe(listener: (event: AgentEvent) => void) {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }
  private emit(event: AgentEvent) {
    for (const listener of this.listeners) listener(event);
  }
  private async restore() {
    if (this.loaded) return;
    this.loaded = true;
    for (const row of await this.store.load()) this.rows.set(row.id, row);
  }
  private scheduleSave() {
    clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => void this.flush(), 400);
  }
  private async flush() {
    await this.store.save([...this.rows.values()]).catch(() => {});
  }
  async connect() {
    this.closed = false;
    await this.restore();
    await this.start();
  }
  disconnect() {
    this.closed = true;
    for (const sessionId of [...this.turns.keys()])
      this.finishTurn(sessionId, `${this.options.name} was disconnected.`);
    this.stopProcess();
    clearTimeout(this.saveTimer);
    void this.flush();
  }
  private async ready() {
    if (this.closed) throw new AcpError(`${this.options.name} is disconnected.`);
    await this.start();
  }
  async profiles(): Promise<AgentProfile[]> {
    await this.restore();
    const last = [...this.rows.values()].toSorted((a, b) => b.startedAt - a.startedAt)[0];
    const info = this.info?.agentInfo;
    return [
      {
        id: this.options.agentId,
        name: this.options.name,
        model: info?.version
          ? `${info.title ?? info.name ?? this.options.name} ${info.version}`
          : undefined,
        sessionId: last?.id,
        lastActive: last?.startedAt,
        preview: last?.messages.at(-1)?.content.slice(0, 160),
      },
    ];
  }
  private get canList() {
    const list = this.info?.agentCapabilities?.sessionCapabilities?.list;
    return list !== undefined && list !== null;
  }
  private get canLoad() {
    return this.info?.agentCapabilities?.loadSession === true;
  }
  async sessions(_profile: string, options: { title?: string; limit?: number } = {}) {
    await this.restore();
    const limit = options.limit ?? 200;
    if (this.canList && this.transport) {
      try {
        let cursor: string | undefined;
        for (let page = 0; page < 10; page++) {
          const result = (await this.call(
            'session/list',
            { cwd: this.options.cwd, ...(cursor ? { cursor } : {}) },
            TIMEOUTS.list,
          )) as {
            sessions?: { sessionId: string; title?: string; updatedAt?: string; cwd?: string }[];
            nextCursor?: string;
          };
          for (const s of result.sessions ?? []) {
            if (!this.rows.has(s.sessionId))
              this.rows.set(s.sessionId, {
                id: s.sessionId,
                profile: this.options.agentId,
                title: s.title?.slice(0, 80) || 'Conversation',
                startedAt: s.updatedAt ? Date.parse(s.updatedAt) / 1000 : Date.now() / 1000,
                messages: [],
                meta: { remote: '1' },
              });
            else if (s.title) this.rows.get(s.sessionId)!.title = s.title.slice(0, 80);
          }
          cursor = result.nextCursor;
          if (!cursor || this.rows.size >= limit) break;
        }
      } catch {
        // Fall back to the device copy.
      }
    }
    const query = options.title?.toLowerCase();
    return [...this.rows.values()]
      .filter((s) => !query || s.title.toLowerCase().includes(query))
      .toSorted((a, b) => b.startedAt - a.startedAt)
      .slice(0, limit)
      .map((s): AgentSession => ({
        id: s.id,
        title: s.title,
        preview: s.messages.at(-1)?.content.slice(0, 160),
        startedAt: s.startedAt,
        running: this.turns.has(s.id),
      }));
  }
  private snapshot(row: LocalSession): SessionSnapshot {
    const approvals: Approval[] = [];
    return {
      id: row.id,
      messages: structuredClone(row.messages),
      running: this.turns.has(row.id),
      approvals,
    };
  }
  private authError(e: unknown): never {
    if (e instanceof AcpError && e.code === ACP_AUTH_REQUIRED) {
      this.auth = 'required';
      throw new AcpError(
        `${this.options.name} is not signed in (${e.message}). ${this.options.loginHint ?? 'Sign in with the agent’s own login command'}, then try again.`,
        e.code,
      );
    }
    throw e;
  }
  async create(profile: string): Promise<SessionSnapshot> {
    await this.restore();
    await this.ready();
    let result: { sessionId?: string };
    try {
      result = (await this.call(
        'session/new',
        { cwd: this.options.cwd, mcpServers: [] },
        TIMEOUTS.session,
      )) as { sessionId?: string };
    } catch (e) {
      this.authError(e);
    }
    if (!result?.sessionId) throw new AcpError(`${this.options.name} did not return a session.`);
    this.auth = 'ok';
    this.live.add(result.sessionId);
    const row: LocalSession = {
      id: result.sessionId,
      profile: profile || this.options.agentId,
      title: 'New conversation',
      startedAt: Date.now() / 1000,
      messages: [],
      meta: {},
    };
    this.rows.set(row.id, row);
    this.scheduleSave();
    return this.snapshot(row);
  }
  /** Opens a session in the current process; with `loadSession` it also returns the agent's transcript. */
  private async load(id: string): Promise<AgentMessage[] | undefined> {
    if (this.live.has(id)) return undefined;
    if (!this.canLoad) return undefined;
    const collected: AgentMessage[] = [];
    this.replay.set(id, collected);
    try {
      await this.call(
        'session/load',
        { sessionId: id, cwd: this.options.cwd, mcpServers: [] },
        TIMEOUTS.load,
      );
    } catch (e) {
      this.authError(e);
    } finally {
      this.replay.delete(id);
    }
    this.auth = 'ok';
    this.live.add(id);
    return collected;
  }
  async resume(id: string): Promise<SessionSnapshot> {
    await this.restore();
    let row = this.rows.get(id);
    if (row && (this.live.has(id) || this.turns.has(id))) return this.snapshot(row);
    await this.ready();
    let replayed: AgentMessage[] | undefined;
    try {
      replayed = await this.load(id);
    } catch (e) {
      // Show the device copy when the agent no longer has the session; sending will say so.
      if (!row || (e instanceof AcpError && e.code === ACP_AUTH_REQUIRED)) throw e;
    }
    if (!row) {
      if (!replayed) throw new AcpError('Conversation not found on this device.');
      row = {
        id,
        profile: this.options.agentId,
        title: 'Conversation',
        startedAt: Date.now() / 1000,
        messages: [],
        meta: {},
      };
      this.rows.set(id, row);
    }
    if (replayed?.length) {
      row.messages = replayed;
      const first = replayed.find((m) => m.role === 'user');
      if (row.title === 'Conversation' && first)
        row.title = first.content.replace(/\s+/g, ' ').trim().slice(0, 60);
      this.scheduleSave();
    }
    return this.snapshot(row);
  }
  private promptBlocks(text: string, attachments: AgentAttachment[]) {
    const prompt: ContentBlock[] = [];
    let body = text;
    const caps = this.info?.agentCapabilities?.promptCapabilities;
    for (const a of attachments) {
      if (a.text !== undefined) {
        if (caps?.embeddedContext)
          prompt.push({
            type: 'resource',
            resource: {
              uri: `bridge-attachment:///${encodeURIComponent(a.name)}`,
              mimeType: a.mime ?? 'text/plain',
              text: a.text,
            },
          });
        else body += `\n\n--- ${a.name} ---\n${a.text}`;
      } else if (a.dataUrl && a.mime?.startsWith('image/')) {
        if (!caps?.image) throw new AcpError(`${this.options.name} does not accept images.`);
        prompt.push({ type: 'image', mimeType: a.mime, data: a.dataUrl.split(',')[1] ?? '' });
      } else throw new AcpError(`${this.options.name} accepts images and text files only.`);
    }
    return [{ type: 'text' as const, text: body }, ...prompt];
  }
  async submit(id: string, profile: string, text: string, attachments: AgentAttachment[] = []) {
    await this.restore();
    const row = this.rows.get(id);
    if (!row) throw new AcpError('Conversation not found on this device.');
    if (this.turns.has(id)) throw new AcpError(`${this.options.name} is still answering.`);
    await this.ready();
    if (!this.live.has(id)) {
      const replayed = await this.load(id);
      if (!this.live.has(id))
        throw new AcpError(
          `${this.options.name} cannot reopen this conversation after a restart. Start a new one.`,
        );
      if (replayed?.length) row.messages = replayed;
    }
    const prompt = this.promptBlocks(text, attachments);
    if (this.turns.has(id)) throw new AcpError(`${this.options.name} is still answering.`);
    const first = !row.messages.some((m) => m.role === 'user');
    row.profile = profile || row.profile;
    row.messages.push({
      id: crypto.randomUUID(),
      role: 'user',
      content: text,
      attachments: attachments.map((a) => ({ name: a.name, url: a.dataUrl })),
    });
    if (first) row.title = text.replace(/\s+/g, ' ').trim().slice(0, 60) || row.title;
    this.turns.set(id, { answer: '', tools: new Map() });
    this.emit({ type: 'message.start', sessionId: id, payload: {} });
    this.emit({ type: 'sessions.changed', payload: {} });
    this.call('session/prompt', { sessionId: id, prompt }).then(
      (result) => {
        const stop = (result as { stopReason?: string } | undefined)?.stopReason;
        const error =
          stop === 'refusal'
            ? `${this.options.name} refused this request.`
            : stop === 'max_tokens'
              ? `${this.options.name} stopped: it reached its output limit.`
              : stop === 'max_turn_requests'
                ? `${this.options.name} stopped: it reached its step limit for one turn.`
                : undefined;
        this.finishTurn(id, error);
      },
      (e: unknown) => this.finishTurn(id, e instanceof Error ? e.message : String(e)),
    );
  }
  private finishTurn(sessionId: string, error?: string) {
    const turn = this.turns.get(sessionId);
    if (!turn) return;
    this.turns.delete(sessionId);
    for (const [id, permission] of this.permissions) {
      if (permission.sessionId !== sessionId) continue;
      this.permissions.delete(id);
      this.emit({ type: 'approval.settled', sessionId, payload: { prompt_id: id } });
    }
    const row = this.rows.get(sessionId);
    if (row) {
      for (const [toolId, tool] of turn.tools)
        row.messages.push({
          id: `tool-${toolId}`,
          role: 'tool',
          content: '',
          tool: { id: toolId, name: tool.name, status: 'complete', detail: tool.detail },
        });
      if (turn.answer)
        row.messages.push({ id: crypto.randomUUID(), role: 'assistant', content: turn.answer });
      this.scheduleSave();
    }
    this.emit({
      type: 'message.complete',
      sessionId,
      payload: { text: turn.answer, ...(error ? { error } : {}) },
    });
    this.emit({ type: 'sessions.changed', payload: {} });
  }
  async cancel(id: string) {
    const turn = this.turns.get(id);
    if (!turn || turn.cancelled) return;
    turn.cancelled = true;
    // The client must answer open permission requests with `cancelled` (ACP prompt-turn).
    for (const [approvalId, p] of this.permissions)
      if (p.sessionId === id) {
        this.permissions.delete(approvalId);
        await this.write({
          jsonrpc: '2.0',
          id: p.rpcId,
          result: { outcome: { outcome: 'cancelled' } },
        }).catch(() => {});
        this.emit({ type: 'approval.settled', sessionId: id, payload: { prompt_id: approvalId } });
      }
    await this.write({ jsonrpc: '2.0', method: 'session/cancel', params: { sessionId: id } });
  }
  async approve(approval: Approval, _profile: string, choice: string) {
    const pending = this.permissions.get(approval.id);
    if (!pending || this.turns.get(pending.sessionId)?.cancelled)
      throw new AcpError('This permission request is no longer open.');
    const optionId = pending.options.get(choice);
    if (!optionId) throw new AcpError(`Unknown choice: ${choice}`);
    this.permissions.delete(approval.id);
    await this.write({
      jsonrpc: '2.0',
      id: pending.rpcId,
      result: { outcome: { outcome: 'selected', optionId } },
    });
    this.emit({
      type: 'approval.settled',
      sessionId: pending.sessionId,
      payload: { prompt_id: approval.id },
    });
  }
  async attach(_id: string, _profile: string, file: File): Promise<AgentAttachment> {
    const attachment = await inlineAttachment(file);
    if (attachment.mime === 'application/pdf')
      throw new AcpError(`${this.options.name} accepts images and text files only.`);
    return attachment;
  }
  /** Drops the device copy of a conversation (used by multi-agent asks). */
  async forget(id: string) {
    this.rows.delete(id);
    this.scheduleSave();
  }
}
