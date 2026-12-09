import {
  noCapabilities,
  type AgentAttachment,
  type AgentCapabilities,
  type AgentComputer,
  type AgentEvent,
  type AgentMessage,
  type AgentProfile,
  type AgentProvider,
  type AgentSession,
  type Approval,
  type SessionSnapshot,
} from '@bridge/core';
import type { AgentHttp } from './http';

export interface LocalSession {
  id: string;
  profile: string;
  title: string;
  startedAt: number;
  messages: AgentMessage[];
  /** Protocol-specific continuity data, for example an A2A context id. */
  meta: Record<string, string>;
}
/** Persists conversations for protocols whose servers do not keep transcripts. */
export interface SessionStore {
  load(): Promise<LocalSession[]>;
  save(sessions: LocalSession[]): Promise<void>;
}
export class MemorySessionStore implements SessionStore {
  private rows: LocalSession[] = [];
  async load() {
    return structuredClone(this.rows);
  }
  async save(sessions: LocalSession[]) {
    this.rows = structuredClone(sessions);
  }
}
export interface TurnContext {
  session: LocalSession;
  /** Messages before the new user turn. */
  history: AgentMessage[];
  text: string;
  attachments: AgentAttachment[];
  signal: AbortSignal;
  delta(text: string): void;
  tool(name: string, detail: string): void;
}
export interface TurnResult {
  /** Final answer when it was not (fully) streamed. */
  text?: string;
  error?: string;
}

const unsupportedComputer: AgentComputer = {
  status: async () => ({
    supported: false,
    installed: false,
    running: false,
    missing: [],
    blocker: 'This agent platform does not provide a computer display.',
    lease: { holder: 'agent', epoch: 0 },
    profile_key: '',
  }),
  start: () => Promise.reject(new Error('Computer display is not available for this platform.')),
  observe: () => Promise.reject(new Error('Computer display is not available for this platform.')),
  takeOver: () => Promise.reject(new Error('Computer display is not available for this platform.')),
  handBack: () => Promise.reject(new Error('Computer display is not available for this platform.')),
};

export function describeHttpFailure(
  status: number,
  body: string,
  hints: { notFound?: string; auth?: string } = {},
): string {
  let detail = '';
  try {
    const parsed = JSON.parse(body) as {
      error?: { message?: string } | string;
      message?: string;
      detail?: string;
    };
    detail =
      (typeof parsed.error === 'string' ? parsed.error : parsed.error?.message) ??
      parsed.message ??
      parsed.detail ??
      '';
  } catch {
    detail = body.trim().slice(0, 200);
  }
  if (status === 401 || status === 403)
    return (
      hints.auth ??
      `The server refused the API key or token (HTTP ${status}). Check it and try again.`
    );
  if (status === 404 && hints.notFound) return hints.notFound;
  if (status === 429) return `The agent is rate limited. ${detail}`.trim();
  return `The agent returned HTTP ${status}${detail ? `: ${detail}` : ''}`;
}

/** Reads an image, PDF or text file into an inline attachment (12 MB at most). */
export async function inlineAttachment(file: File): Promise<AgentAttachment> {
  const mime = file.type || 'application/octet-stream';
  if (file.size > 12 * 1024 * 1024) throw new Error(`${file.name} is larger than 12 MB.`);
  if (mime.startsWith('image/') || mime === 'application/pdf') {
    const bytes = new Uint8Array(await file.arrayBuffer());
    let binary = '';
    for (let i = 0; i < bytes.length; i += 0x8000)
      binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return { name: file.name, mime, dataUrl: `data:${mime};base64,${btoa(binary)}` };
  }
  if (
    mime.startsWith('text/') ||
    /\.(md|txt|json|csv|ya?ml|toml|log|[jt]sx?|py|rs|go)$/i.test(file.name)
  )
    return { name: file.name, mime, text: await file.text() };
  throw new Error(`${file.name}: this platform accepts images, PDFs and text files.`);
}

/**
 * Base for protocols without server-side Bridge sessions (OpenAI-style chat, A2A).
 * Bridge keeps the transcript, emits the same events the Hermes adapter does, and
 * leaves protocol details to `runTurn`.
 */
export abstract class LocalProvider implements AgentProvider {
  readonly capabilities: AgentCapabilities = {
    ...noCapabilities,
    chat: true,
    attachments: true,
  };
  readonly computer = unsupportedComputer;
  protected sessionRows = new Map<string, LocalSession>();
  protected listeners = new Set<(event: AgentEvent) => void>();
  private aborts = new Map<string, AbortController>();
  private loaded = false;
  private saveTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    protected readonly http: AgentHttp,
    protected readonly store: SessionStore = new MemorySessionStore(),
    protected readonly scope = 'agent',
  ) {}

  abstract connect(): Promise<void>;
  abstract profiles(): Promise<AgentProfile[]>;
  protected abstract runTurn(context: TurnContext): Promise<TurnResult>;

  protected async restore() {
    if (this.loaded) return;
    this.loaded = true;
    for (const row of await this.store.load()) this.sessionRows.set(row.id, row);
  }
  disconnect() {
    for (const controller of this.aborts.values()) controller.abort();
    this.aborts.clear();
    clearTimeout(this.saveTimer);
    void this.flush();
  }
  subscribe(listener: (event: AgentEvent) => void) {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }
  protected emit(event: AgentEvent) {
    for (const listener of this.listeners) listener(event);
  }
  private async flush() {
    await this.store.save([...this.sessionRows.values()]).catch(() => {});
  }
  private scheduleSave() {
    clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => void this.flush(), 400);
  }
  private snapshot(row: LocalSession): SessionSnapshot {
    return {
      id: row.id,
      messages: structuredClone(row.messages),
      running: this.aborts.has(row.id),
      approvals: [] as Approval[],
    };
  }
  async sessions(profile: string, options: { title?: string; limit?: number } = {}) {
    await this.restore();
    const query = options.title?.toLowerCase();
    return [...this.sessionRows.values()]
      .filter((s) => s.profile === profile && (!query || s.title.toLowerCase().includes(query)))
      .toSorted((a, b) => b.startedAt - a.startedAt)
      .slice(0, options.limit ?? 200)
      .map((s): AgentSession => ({
        id: s.id,
        title: s.title,
        preview: s.messages.at(-1)?.content.slice(0, 160),
        startedAt: s.startedAt,
        running: this.aborts.has(s.id),
      }));
  }
  async create(profile: string): Promise<SessionSnapshot> {
    await this.restore();
    const row: LocalSession = {
      id: crypto.randomUUID(),
      profile,
      title: 'New conversation',
      startedAt: Date.now() / 1000,
      messages: [],
      meta: {},
    };
    this.sessionRows.set(row.id, row);
    return this.snapshot(row);
  }
  async resume(id: string): Promise<SessionSnapshot> {
    await this.restore();
    const row = this.sessionRows.get(id);
    if (!row) throw new Error('Conversation not found on this device.');
    return this.snapshot(row);
  }
  async submit(id: string, profile: string, text: string, attachments: AgentAttachment[] = []) {
    await this.restore();
    const row = this.sessionRows.get(id);
    if (!row) throw new Error('Conversation not found on this device.');
    if (this.aborts.has(id)) throw new Error('This agent is still answering.');
    const history = [...row.messages];
    row.profile = profile;
    row.messages.push({
      id: crypto.randomUUID(),
      role: 'user',
      content: text,
      attachments: attachments.map((a) => ({ name: a.name, url: a.dataUrl })),
    });
    if (!history.length) row.title = text.replace(/\s+/g, ' ').trim().slice(0, 60) || row.title;
    const controller = new AbortController();
    this.aborts.set(id, controller);
    this.emit({ type: 'message.start', sessionId: id, payload: {} });
    this.emit({ type: 'sessions.changed', payload: {} });
    void this.drive(row, history, text, attachments, controller);
  }
  private async drive(
    row: LocalSession,
    history: AgentMessage[],
    text: string,
    attachments: AgentAttachment[],
    controller: AbortController,
  ) {
    let answer = '';
    let error: string | undefined;
    try {
      const result = await this.runTurn({
        session: row,
        history,
        text,
        attachments,
        signal: controller.signal,
        delta: (chunk) => {
          answer += chunk;
          this.emit({ type: 'message.delta', sessionId: row.id, payload: { text: chunk } });
        },
        tool: (name, detail) => {
          const id = crypto.randomUUID();
          this.emit({
            type: 'tool.start',
            sessionId: row.id,
            payload: { tool_id: id, name, args_text: detail },
          });
          this.emit({ type: 'tool.complete', sessionId: row.id, payload: { tool_id: id } });
        },
      });
      if (result.text && !answer) answer = result.text;
      error = result.error;
    } catch (e) {
      if (!controller.signal.aborted) error = e instanceof Error ? e.message : String(e);
    }
    this.aborts.delete(row.id);
    if (answer) row.messages.push({ id: crypto.randomUUID(), role: 'assistant', content: answer });
    this.scheduleSave();
    this.emit({
      type: 'message.complete',
      sessionId: row.id,
      payload: { text: answer, ...(error ? { error } : {}) },
    });
    this.emit({ type: 'sessions.changed', payload: {} });
  }
  async cancel(id: string) {
    this.aborts.get(id)?.abort();
  }
  async approve(): Promise<void> {
    throw new Error('This agent platform does not request approvals through Bridge.');
  }
  async attach(_id: string, _profile: string, file: File): Promise<AgentAttachment> {
    return inlineAttachment(file);
  }
  /** Used by Bridge's multi-agent features: drop transcripts for sessions created for a run. */
  async forget(id: string) {
    this.sessionRows.delete(id);
    this.scheduleSave();
  }
}
