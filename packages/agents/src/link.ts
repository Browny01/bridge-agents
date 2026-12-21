import {
  noCapabilities,
  type AgentAttachment,
  type AgentCapabilities,
  type AgentEvent,
  type AgentMessage,
  type AgentProfile,
  type AgentSession,
  type AgentProvider,
  type SessionSnapshot,
} from '@bridge/core';
import type { AgentHttp } from './http';
import { describeHttpFailure } from './local';

/** Platforms Bridge Native's Agent Link accepts, with the names Bridge shows. */
export const linkPlatforms = {
  'grok-bot': 'Grok Bot',
  'openai-dots': 'OpenAI Dots',
  'muse-app': 'Muse',
} as const;
export type LinkPlatform = keyof typeof linkPlatforms;

export interface LinkPlatformStatus {
  id: LinkPlatform;
  name: string;
  linked: boolean;
  linkedAt?: number | null;
  /** Last authenticated check-in, epoch ms. */
  lastSeen?: number | null;
  /** Your messages it has not fetched yet. */
  waiting: number;
}
/** A free quick tunnel Bridge Native can start for Agent Link (needs `cloudflared`). */
export interface LinkTunnel {
  status: 'stopped' | 'starting' | 'running' | 'failed';
  url?: string | null;
  error?: string | null;
}
export interface LinkStatus {
  /** Whether Agent Link is switched on (saved in the app, or in the runtime's own config). */
  enabled: boolean;
  /** Whether the loopback listener is actually up. */
  listening?: boolean;
  /** The loopback address it listens on, while it runs. */
  address?: string | null;
  listen: string;
  path: string;
  /** The public https address agents in the cloud use, and where it came from. */
  publicUrl?: string | null;
  publicSource?: 'tunnel' | 'custom' | null;
  /** `publicUrl` + `/mcp`: what you give the agent. */
  endpoint?: string | null;
  tunnel?: LinkTunnel;
  tools?: { cloudflared?: { installed: boolean }; tailscale?: { installed: boolean } };
  platforms: LinkPlatformStatus[];
}
export interface LinkCheck {
  url: string;
  reachable: boolean;
  detail: string;
}
interface LinkMessage {
  id: string;
  from: 'user' | 'agent';
  text: string;
  at: number;
  delivered_at?: number | null;
}

/** "3 min ago" style text for a check-in time. */
export function seenText(at: number | null | undefined, now = Date.now()): string {
  if (!at) return 'has not checked in yet';
  const s = Math.max(0, Math.round((now - at) / 1000));
  if (s < 60) return 'checked in just now';
  if (s < 3600) return `checked in ${Math.round(s / 60)} min ago`;
  if (s < 86400) return `checked in ${Math.round(s / 3600)} h ago`;
  return `checked in ${Math.round(s / 86400)} d ago`;
}

/**
 * A linked agent that checks in to Bridge Native's Agent Link (Grok Bot, OpenAI Dots, Muse).
 * Bridge cannot call these agents: your messages wait in a queue until the agent fetches them with
 * `bridge_inbox`, and its answers appear when it posts them. Nothing is streamed or simulated.
 */
export class AgentLinkProvider implements AgentProvider {
  readonly capabilities: AgentCapabilities = { ...noCapabilities, chat: true };
  readonly computer = {
    status: async () => ({
      supported: false,
      installed: false,
      running: false,
      missing: [],
      blocker: 'Linked agents do not share a computer display.',
      lease: { holder: 'agent' as const, epoch: 0 },
      profile_key: '',
    }),
    start: () => Promise.reject(new Error('Computer display is not available for linked agents.')),
    observe: () =>
      Promise.reject(new Error('Computer display is not available for linked agents.')),
    takeOver: () =>
      Promise.reject(new Error('Computer display is not available for linked agents.')),
    handBack: () =>
      Promise.reject(new Error('Computer display is not available for linked agents.')),
  };
  status?: LinkStatus;
  private listeners = new Set<(event: AgentEvent) => void>();
  private drafts = new Set<string>();
  /** Draft id → the conversation the first message created. */
  private aliases = new Map<string, string>();
  private timer: ReturnType<typeof setInterval> | undefined;
  private signature = '';

  constructor(
    private readonly http: AgentHttp,
    readonly platform: LinkPlatform,
    private readonly pollMs = 15_000,
    /** The Bridge Native on this computer: only then can the app change Agent Link's settings. */
    readonly local = false,
  ) {}

  get name() {
    return linkPlatforms[this.platform];
  }
  private async json<T>(path: string, method: 'GET' | 'POST' | 'DELETE' = 'GET', body?: unknown) {
    const response = await this.http.request({
      path,
      method,
      ...(body === undefined
        ? {}
        : { headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) }),
    });
    if (response.status < 200 || response.status >= 300)
      throw new Error(
        describeHttpFailure(response.status, response.body, {
          notFound: this.local
            ? 'This version of Bridge Native has no Agent Link. Update Bridge.'
            : 'The Bridge Native you connected to has no Agent Link. Update Bridge Native on that computer.',
          auth: this.local
            ? 'Bridge Native refused the app’s access. Quit and reopen Bridge, then try again.'
            : 'Bridge Native refused the pairing token. Run bridge token on that computer and paste it here.',
        }),
      );
    return JSON.parse(response.body) as T;
  }
  subscribe(listener: (event: AgentEvent) => void) {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }
  private emit(event: AgentEvent) {
    for (const listener of this.listeners) listener(event);
  }
  async refreshStatus() {
    this.status = await this.json<LinkStatus>('/link/status');
    return this.status;
  }
  private get mine() {
    return this.status?.platforms.find((p) => p.id === this.platform);
  }
  async connect() {
    await this.refreshStatus();
    if (!this.mine) throw new Error(`This Bridge Native does not support ${this.name} yet.`);
    await this.poll();
    clearInterval(this.timer);
    if (this.pollMs > 0)
      this.timer = setInterval(() => void this.poll().catch(() => {}), this.pollMs);
  }
  /** Notices replies and check-ins; the store then reloads the open conversation. */
  async poll() {
    const [status, rows] = await Promise.all([
      this.refreshStatus(),
      this.json<{ id: string; updated: number; waiting: boolean }[]>(
        `/link/platforms/${this.platform}/conversations`,
      ),
    ]);
    const mine = status.platforms.find((p) => p.id === this.platform);
    const signature = JSON.stringify([
      mine?.lastSeen,
      mine?.linked,
      rows.map((r) => [r.id, r.updated, r.waiting]),
    ]);
    if (this.signature && signature !== this.signature)
      this.emit({ type: 'sessions.changed', payload: {} });
    this.signature = signature;
  }
  disconnect() {
    clearInterval(this.timer);
    this.timer = undefined;
  }
  async issueToken() {
    const { token } = await this.json<{ token: string }>(
      `/link/platforms/${this.platform}/token`,
      'POST',
    );
    await this.refreshStatus();
    return token;
  }
  async revokeToken() {
    await this.json(`/link/platforms/${this.platform}/token`, 'DELETE');
    await this.refreshStatus();
  }
  /** Settings can only be changed on the Bridge Native running on this computer. */
  private async admin<T>(path: string, body: unknown = {}) {
    if (!this.local)
      throw new Error(
        'Agent Link settings can only be changed in the Bridge app on the computer that runs Bridge Native.',
      );
    return this.json<T>(`/link/admin/${path}`, 'POST', body);
  }
  /** Turns Agent Link on or off now (no restart) and remembers the choice. */
  async setEnabled(enabled: boolean) {
    this.status = await this.admin<LinkStatus>('enabled', { enabled });
    return this.status;
  }
  /** Uses a tunnel you already run (`https://…`), or `null` to forget it. */
  async setPublicUrl(url: string | null) {
    this.status = await this.admin<LinkStatus>('public-url', { url });
    return this.status;
  }
  /** Starts the free quick tunnel (cloudflared). The address appears in `status.tunnel`. */
  async startTunnel() {
    this.status = await this.admin<LinkStatus>('tunnel/start', { tool: 'cloudflared' });
    return this.status;
  }
  async stopTunnel() {
    this.status = await this.admin<LinkStatus>('tunnel/stop');
    return this.status;
  }
  /** Asks whether agents on the internet can reach the public address right now. */
  checkPublic() {
    return this.admin<LinkCheck>('check');
  }
  private waitingText() {
    const mine = this.mine;
    if (!mine?.linked) return `Not linked yet: finish setting up ${this.name} in Connections.`;
    return `Waiting for ${this.name} to check in · ${seenText(mine.lastSeen)}`;
  }
  async profiles(): Promise<AgentProfile[]> {
    const rows = await this.sessions(this.platform, { limit: 1 });
    return [
      {
        id: this.platform,
        name: this.name,
        model: 'Agent Link',
        sessionId: rows[0]?.id,
        lastActive: rows[0]?.startedAt,
        preview: this.mine?.linked
          ? `${this.name} ${seenText(this.mine.lastSeen)}`
          : this.waitingText(),
      },
    ];
  }
  async sessions(
    _profile: string,
    options: { title?: string; limit?: number } = {},
  ): Promise<AgentSession[]> {
    const rows = await this.json<
      { id: string; title: string; created: number; updated: number; preview?: string }[]
    >(`/link/platforms/${this.platform}/conversations`);
    const query = options.title?.toLowerCase();
    return rows
      .filter((r) => !query || r.title.toLowerCase().includes(query))
      .slice(0, options.limit ?? 200)
      .map((r) => ({
        id: r.id,
        title: r.title,
        preview: r.preview,
        startedAt: r.updated / 1000,
        running: false,
      }));
  }
  async create(): Promise<SessionSnapshot> {
    const id = `draft-${crypto.randomUUID()}`;
    this.drafts.add(id);
    return { id, messages: [], running: false, approvals: [] };
  }
  async resume(id: string): Promise<SessionSnapshot> {
    const real = this.aliases.get(id) ?? id;
    if (this.drafts.has(real)) return { id, messages: [], running: false, approvals: [] };
    const convo = await this.json<{ id: string; messages: LinkMessage[] }>(
      `/link/conversations/${encodeURIComponent(real)}`,
    );
    const messages: AgentMessage[] = convo.messages.map((m) => ({
      id: m.id,
      role: m.from === 'agent' ? 'assistant' : 'user',
      content: m.text,
    }));
    // Show where your newest message is, honestly: queued, or fetched and awaiting a reply.
    const lastAgent = convo.messages.findLastIndex((m) => m.from === 'agent');
    const unanswered = convo.messages.slice(lastAgent + 1).filter((m) => m.from === 'user');
    if (unanswered.length) {
      await this.refreshStatus().catch(() => {});
      const queued = unanswered.some((m) => !m.delivered_at);
      const delivered = unanswered.at(-1)?.delivered_at;
      messages.push({
        id: `link-status-${real}`,
        role: 'tool',
        content: '',
        tool: {
          id: `link-status-${real}`,
          name: queued
            ? this.waitingText()
            : `${this.name} read your message${delivered ? ` at ${new Date(delivered).toLocaleTimeString()}` : ''} · waiting for its reply`,
          status: 'running',
          notice: true,
          detail: queued
            ? `${this.name} cannot be called directly. It reads this message the next time it checks bridge_inbox.`
            : `Replies appear here when ${this.name} posts them with bridge_reply.`,
        },
      });
    }
    return { id: convo.id, messages, running: false, approvals: [] };
  }
  async submit(id: string, _profile: string, text: string, attachments: AgentAttachment[] = []) {
    if (attachments.length)
      throw new Error(`${this.name} can only receive text through Agent Link.`);
    const real = this.aliases.get(id) ?? id;
    const draft = this.drafts.has(real);
    const sent = await this.json<{ conversation_id: string }>(
      `/link/platforms/${this.platform}/messages`,
      'POST',
      { text, ...(draft ? {} : { conversation: real }) },
    );
    if (draft) {
      this.drafts.delete(real);
      this.aliases.set(id, sent.conversation_id);
    }
    // Queued, not answered: end the turn now; the reply comes later through polling.
    this.emit({ type: 'message.complete', sessionId: id, payload: { text: '' } });
    this.emit({ type: 'sessions.changed', payload: {} });
  }
  async cancel() {
    throw new Error(
      `A message to ${this.name} cannot be recalled once queued; it is only text waiting in Bridge.`,
    );
  }
  async approve(): Promise<void> {
    throw new Error('Linked agents do not request approvals through Bridge.');
  }
  async attach(): Promise<AgentAttachment> {
    throw new Error(`${this.name} can only receive text through Agent Link.`);
  }
}
