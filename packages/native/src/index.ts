import {
  noCapabilities,
  type AgentAttachment,
  type AgentComputer,
  type ComputerLease,
  type ComputerStatus,
  type ComputerTicket,
  type AgentEvent,
  type AgentMessage,
  type AgentProfile,
  type AgentProvider,
  type AgentSession,
  type MessageAttachment,
  type UiBlock,
  type UiNode,
  type UiPage,
  type Approval,
  type BotCustomization,
  type ManagementApi,
  type ModelCatalog,
  type SessionSnapshot,
  type SocketFactory,
  type UsageSummary,
} from '@bridge/core';
import { RpcClient } from '@bridge/hermes';

/** One durable (seq > 0) or transient (seq 0) event from the Bridge Native journal. */
export interface NativeEvent {
  seq: number;
  session: string;
  kind: string;
  data: Record<string, unknown>;
  at: number;
}
interface NativeAgent {
  id: string;
  name: string;
  model: string;
  workspace: string;
  persona: string;
  meta?: Record<string, unknown>;
  sessionId?: string;
  preview?: string;
  lastActive?: number;
}
interface NativeSession {
  id: string;
  title: string;
  created: number;
  updated: number;
  running?: boolean;
}
interface NativeCall {
  id: string;
  name: string;
  args: string;
}

const EPOCH = 'bridge-native';
/** Replay epoch for one journal: `seq` numbers only compare within the same journal. */
export function epochFor(journal?: string) {
  return journal ? `${EPOCH}:${journal}` : EPOCH;
}

/** A Bridge Native agent asking an agent on another platform, through Bridge. */
export interface AgentRequest {
  id: string;
  to: string;
  from: string;
  task: string;
}

interface RoutineRun {
  run: number;
  started: number;
  status: string;
  mode: string;
  summary: string;
  tokens: number;
}
interface Routine {
  id: string;
  name: string;
  when: string;
  description: string;
  enabled: boolean;
  running: boolean;
  nextLocal?: string | null;
  last?: RoutineRun | null;
}

/** A routine in the shape Bridge's Routines & tasks screen shows. */
function jobFrom(r: Routine) {
  return {
    id: r.id,
    name: r.name,
    schedule: r.description,
    enabled: r.enabled,
    state: r.running ? 'Running' : r.enabled ? 'Scheduled' : 'Paused',
    next_run_at: r.enabled ? (r.nextLocal ?? null) : null,
    last_error: r.last?.status === 'failed' ? r.last.summary : null,
  };
}

function callCode(call: NativeCall): string {
  try {
    const parsed = JSON.parse(call.args) as { code?: unknown };
    return typeof parsed.code === 'string' ? parsed.code : call.args;
  } catch {
    return call.args;
  }
}

function toolDetail(code: string | undefined, output: unknown) {
  return `${code ?? ''}\n\n${String(output ?? '')}`.trim();
}

function approvalFrom(sessionId: string, d: Record<string, unknown>): Approval {
  return {
    id: String(d.id),
    sessionId,
    description: String(d.title ?? 'Permission requested'),
    command: typeof d.target === 'string' ? d.target : undefined,
    choices: Array.isArray(d.choices) ? (d.choices as string[]) : ['deny'],
    kind: d.kind === 'send' ? 'send' : d.kind === 'takeover' ? 'takeover' : 'approval',
    ...(typeof d.reason === 'string' && d.reason ? { reason: d.reason } : {}),
    ...(typeof d.preview === 'string' && d.preview ? { preview: d.preview } : {}),
    ...(typeof d.expires === 'number' ? { expiresAt: d.expires } : {}),
    ...(typeof d.effect === 'string' ? { effect: d.effect } : {}),
  };
}

/** Files on a journal event (`attachments` on user messages, `files` on step results). */
function storedFiles(list: unknown): MessageAttachment[] {
  if (!Array.isArray(list)) return [];
  return list.flatMap((f: Record<string, unknown>) =>
    typeof f?.handle === 'string'
      ? [
          {
            name: String(f.name ?? 'file'),
            handle: f.handle,
            mime: typeof f.mime === 'string' ? f.mime : 'application/octet-stream',
            ...(typeof f.size === 'number' ? { size: f.size } : {}),
            ...(typeof f.view === 'string' ? { thumb: f.view } : {}),
          },
        ]
      : [],
  );
}

const PIECE = 3 * 1024 * 1024;
const MAX_ATTACHMENT = 25 * 1024 * 1024;

function base64(bytes: Uint8Array) {
  // 32 KB slices: building the string a byte at a time takes seconds for large files.
  const slices: string[] = [];
  for (let i = 0; i < bytes.length; i += 0x8000)
    slices.push(String.fromCharCode(...bytes.subarray(i, i + 0x8000)));
  return btoa(slices.join(''));
}

/** Rebuilds a transcript from durable journal events. */
export function snapshotFromEvents(
  id: string,
  events: NativeEvent[],
  running: boolean,
  epoch = EPOCH,
): SessionSnapshot {
  const messages: AgentMessage[] = [];
  const code = new Map<string, string>();
  const pending = new Map<string, Approval>();
  let lastSeq = 0;
  // Files the agent shared, shown with its next reply (or on their own if none follows).
  let shared: MessageAttachment[] = [];
  // Generative UI likewise shows with the next reply.
  let shown: UiBlock[] = [];
  const blocks = new Map<string, UiBlock>();
  const withExtras = () => ({
    ...(shared.length ? { attachments: shared } : {}),
    ...(shown.length ? { ui: shown } : {}),
  });
  const flushShared = (seq: number) => {
    if (shared.length || shown.length)
      messages.push({ id: `f-${seq}`, role: 'assistant', content: '', ...withExtras() });
    shared = [];
    shown = [];
  };
  for (const e of events) {
    lastSeq = Math.max(lastSeq, e.seq);
    if (e.kind === 'user.message') {
      flushShared(e.seq);
      const attachments = storedFiles(e.data.attachments);
      messages.push({
        id: `u-${e.seq}`,
        role: 'user',
        content: String(e.data.text ?? ''),
        ...(e.at ? { at: e.at } : {}),
        ...(attachments.length ? { attachments } : {}),
      });
    } else if (e.kind === 'assistant.message') {
      const text = String(e.data.text ?? '');
      if (text) {
        messages.push({
          id: `a-${e.seq}`,
          role: 'assistant',
          content: text,
          ...(e.at ? { at: e.at } : {}),
          ...withExtras(),
        });
        shared = [];
        shown = [];
      }
      for (const call of (e.data.calls ?? []) as NativeCall[]) {
        code.set(call.id, callCode(call));
        messages.push({
          id: `tool-${call.id}`,
          role: 'tool',
          content: '',
          tool: { id: call.id, name: 'run', status: 'running', detail: code.get(call.id) ?? '' },
        });
      }
    } else if (e.kind === 'cell.result') {
      const callId = String(e.data.call ?? '');
      const row = messages.find((m) => m.tool?.id === callId);
      if (row?.tool) {
        row.content = String(e.data.receipt ?? '');
        row.tool = {
          ...row.tool,
          status: 'complete',
          detail: toolDetail(code.get(callId), e.data.content),
          ...(e.data.checkpoint ? { undoFiles: Number(e.data.changedCount ?? 0) } : {}),
          ...(Array.isArray(e.data.images) ? { images: e.data.images as string[] } : {}),
        };
      }
      shared.push(...storedFiles(e.data.files));
      for (const u of Array.isArray(e.data.ui) ? (e.data.ui as Record<string, unknown>[]) : []) {
        if (typeof u?.id !== 'string' || typeof u.spec !== 'object' || !u.spec) continue;
        const block: UiBlock = { id: u.id, spec: u.spec as UiNode };
        blocks.set(u.id, block);
        shown.push(block);
      }
    } else if (e.kind === 'ui.submitted') {
      const block = blocks.get(String(e.data.ui));
      if (block)
        block.sent = {
          ...block.sent,
          [String(e.data.form ?? '')]: (e.data.values ?? {}) as Record<string, unknown>,
        };
    } else if (e.kind === 'routine.output') {
      messages.push({ id: `r-${e.seq}`, role: 'assistant', content: String(e.data.text ?? '') });
    } else if (e.kind === 'approval.request') {
      pending.set(String(e.data.id), approvalFrom(id, e.data));
    } else if (e.kind === 'approval.settled') {
      pending.delete(String(e.data.id));
    }
  }
  flushShared(lastSeq + 1);
  return {
    id,
    messages,
    running,
    approvals: running ? [...pending.values()] : [],
    lastSeq,
    epoch,
  };
}

function splitModel(ref: string) {
  const i = ref.indexOf('/');
  return i < 0
    ? { provider: '', model: ref }
    : { provider: ref.slice(0, i), model: ref.slice(i + 1) };
}

/** Bridge's client for its own runtime (`native/` in this repository). */
/** What Bridge keeps in an agent's `meta`. Empty strings clear a field (null leaves it). */
function looks(o: Partial<BotCustomization>) {
  return {
    color: o.color,
    shape: o.shape,
    description: o.description,
    face: o.face,
    glyph: o.glyph ?? '',
    color2: o.color2 ?? '',
    image: o.image ?? '',
    ...(o.compute ? { compute: { dial: o.compute } } : {}),
  };
}

export type NativeProviderInfo = {
  id: string;
  name: string;
  kind: string;
  managed: boolean;
  source: string;
  connected: boolean;
  models: string[];
  /** True once the list holds what the provider itself reported (`providers.models`). */
  live?: boolean;
  selected?: string;
  login?: string;
  install?: string;
  note?: string;
  /** CLI providers: `supported` (opt-out), `experimental` (opt-in) or `disabled`. */
  status?: string;
  /** CLI providers that must be acknowledged before they can be enabled. */
  warning?: string | null;
  enabled?: boolean;
  acknowledged?: boolean;
};
export type NativeProviderList = { defaultModel: string; providers: NativeProviderInfo[] };

/** A provider's usage window as it reported it (`providers.usage`). */
export type NativeUsageWindow = {
  label: string;
  windowMinutes?: number | null;
  /** Percent of the window used, or null when the provider gave no share. */
  usedPercent?: number | null;
  /** Unix milliseconds. */
  resetsAt?: number | null;
  status?: string | null;
};
export type NativeProviderLimits = {
  source: string;
  /** When the provider reported these numbers (Unix milliseconds). */
  asOf?: number | null;
  plan?: string | null;
  windows: NativeUsageWindow[];
  credits?: {
    unit: string;
    used?: number | null;
    limit?: number | null;
    remaining?: number | null;
    resets?: string | null;
    unlimited?: boolean;
  } | null;
  spend?: { day?: number | null; week?: number | null; month?: number | null } | null;
};
/** One day of Bridge's own counted model calls for one provider and model. */
export type NativeCountedUsage = {
  day: number;
  provider: string;
  model: string;
  calls: number;
  input: number;
  cached: number;
  output: number;
  cost: number;
};
export type NativeUsageReport = {
  now: number;
  days: number;
  since: number;
  rows: NativeCountedUsage[];
  providers: {
    id: string;
    name: string;
    kind: string;
    connected: boolean;
    limits: NativeProviderLimits | null;
    /** Why there are no limits: "Not reported by provider", or what to do first. */
    note: string | null;
  }[];
};
export type Probe = {
  installed: boolean;
  version?: string;
  auth?: string;
  compatible?: boolean;
  log?: string;
  models?: string[];
};
export class BridgeNativeProvider implements AgentProvider {
  readonly capabilities = {
    ...noCapabilities,
    chat: true,
    steering: true,
    profiles: true,
    approvals: true,
    memory: true,
    mcp: true,
    tasks: true,
    computer: true,
    attachments: true,
  };

  /** Memory today; skills, MCP and routines arrive in later Bridge Native releases. */
  readonly management: ManagementApi = {
    read: async (section, profile, params = {}) => {
      if (section === 'memory')
        return {
          native: true,
          ...(await this.rpc.call<Record<string, unknown>>('memory.list', { agent: profile })),
        };
      if (section === 'memory.history')
        return { changes: await this.rpc.call<unknown[]>('memory.history', params) };
      if (section === 'memory.show')
        return this.rpc.call<Record<string, unknown>>('memory.show', params);
      if (section === 'capabilities') {
        const skills =
          await this.rpc.call<{ name: string; description: string; enabled: boolean }[]>(
            'skills.list',
          );
        return {
          skills: skills.map((k) => ({
            name: k.name,
            description: k.description,
            enabled: k.enabled,
          })),
          toolsets: [],
        };
      }
      if (section === 'mcp') return { servers: await this.rpc.call<unknown[]>('mcp.list') };
      if (section === 'evolution')
        return this.rpc.call<Record<string, unknown>>('learner.list', { agent: profile });
      if (section === 'tasks') {
        const rows = await this.rpc.call<Routine[]>('routines.list', { agent: profile });
        return { native: true, jobs: rows.map(jobFrom) };
      }
      if (section === 'task') {
        const r = await this.rpc.call<Routine>('routines.get', params);
        return { native: true, job: { ...r, schedule: r.when } };
      }
      if (section === 'runs') {
        const runs = await this.rpc.call<RoutineRun[]>('routines.runs', params);
        return {
          runs: runs.map((r) => ({
            status: r.status,
            started_at: new Date(r.started).toLocaleString(),
            summary: [
              r.mode,
              r.tokens ? `${r.tokens.toLocaleString()} tokens` : 'no tokens',
              r.summary,
            ]
              .filter(Boolean)
              .join(' · '),
          })),
        };
      }
      if (section === 'schedule.preview')
        return this.rpc.call<Record<string, unknown>>('routines.preview', params);
      // Bridge's slash menu: `[name, description]` pairs for the commands this runtime handles.
      // An older runtime lists none.
      if (section === 'commands') {
        const d = await this.rpc.call<{ commands?: unknown }>('runtime.describe');
        const pairs = Array.isArray(d.commands)
          ? d.commands.filter(
              (c): c is [string, string] =>
                Array.isArray(c) && typeof c[0] === 'string' && typeof c[1] === 'string',
            )
          : [];
        return { pairs };
      }
      throw new Error('Bridge Native manages this from runtime files for now (see ROADMAP.md).');
    },
    write: async (action, profile, params) => {
      // Every message starting with "/" comes here first. The runtime reads its own commands
      // from the message, and anything else (a path such as /etc/hosts) is ordinary text, so
      // Bridge sends the message exactly as typed: no `message` field keeps the original text.
      if (action === 'command') return { type: 'send' };
      if (action === 'capabilities.save') {
        if (Array.isArray(params.disabled_skills))
          await this.rpc.call('skills.configure', { disabled: params.disabled_skills });
        if (Array.isArray(params.enabled_mcp_servers))
          await this.rpc.call('mcp.configure', {
            action: 'enabled',
            names: params.enabled_mcp_servers,
          });
        return { ok: true };
      }
      const routines: Record<string, string> = {
        'tasks.trigger': 'routines.trigger',
        'tasks.cancel': 'routines.cancel',
        'tasks.delete': 'routines.delete',
        'tasks.compile': 'routines.compile',
      };
      if (routines[action]) return this.rpc.call<Record<string, unknown>>(routines[action], params);
      if (action === 'tasks.pause' || action === 'tasks.resume')
        return this.rpc.call<Record<string, unknown>>('routines.save', {
          id: params.id,
          enabled: action === 'tasks.resume',
        });
      if (action === 'tasks.create' || action === 'tasks.update') {
        const { schedule, ...rest } = params;
        return this.rpc.call<Record<string, unknown>>('routines.save', {
          ...rest,
          when: schedule,
          agent: profile,
        });
      }
      const learner: Record<string, string> = {
        'evolution.run': 'learner.run',
        'evolution.approve': 'learner.approve',
        'evolution.remove': 'learner.remove',
        'evolution.test': 'learner.test',
      };
      if (learner[action])
        return this.rpc.call<Record<string, unknown>>(
          learner[action],
          { agent: profile, ...params },
          120_000,
        );
      const mcp: Record<string, string> = {
        'mcp.add': 'add',
        'mcp.remove': 'remove',
        'mcp.test': 'test',
        'mcp.credential': 'credential',
      };
      if (mcp[action])
        return this.rpc.call<Record<string, unknown>>(
          'mcp.configure',
          { ...params, action: mcp[action] },
          120_000,
        );
      const methods: Record<string, string> = {
        'memory.write': 'memory.write',
        'memory.forget': 'memory.forget',
        'memory.revert': 'memory.revert',
      };
      if (!methods[action]) throw new Error('Unsupported management action');
      return this.rpc.call<Record<string, unknown>>(methods[action], { agent: profile, ...params });
    },
  };
  /** The agent's own screen (Linux virtual desktop): viewing tickets and Take Over / Hand Back. */
  readonly computer: AgentComputer = {
    status: (profile) => this.rpc.call<ComputerStatus>('display.status', { profile }),
    start: (profile) => this.rpc.call<ComputerStatus>('display.start', { profile }, 120_000),
    observe: (profile, viewerId) =>
      this.rpc.call<ComputerTicket>('display.observe', {
        profile,
        ...(viewerId ? { viewer_id: viewerId } : {}),
      }),
    takeOver: async (profile, viewerId) =>
      (
        await this.rpc.call<{ lease: ComputerLease }>('display.lease.acquire', {
          profile,
          viewer_id: viewerId,
          reason: 'Bridge user requested control',
        })
      ).lease,
    handBack: async (profile, viewerId) =>
      (
        await this.rpc.call<{ lease: ComputerLease }>('display.lease.release', {
          profile,
          viewer_id: viewerId,
        })
      ).lease,
  };
  private rpc = new RpcClient();
  providerManagement = false;
  listProviders() {
    return this.rpc.call<NativeProviderList>('providers.list');
  }
  manageProvider(
    action: 'save' | 'remove' | 'test' | 'probe' | 'install' | 'setDefault' | 'models',
    params: Record<string, unknown>,
  ) {
    return this.rpc.call<Partial<Probe> & { live?: boolean }>(
      'providers.' + action,
      params,
      action === 'install' ? 150000 : 30000,
    );
  }
  /** Limits each provider reports, and the tokens Bridge counted per provider and model. */
  providerUsage() {
    return this.rpc.call<NativeUsageReport>('providers.usage', {}, 60000);
  }
  private listeners = new Set<(event: AgentEvent) => void>();
  private lastSeq?: number;
  private journal?: string;
  private epoch = EPOCH;
  private code = new Map<string, string>();
  private finalText = new Map<string, string>();

  /** Answers agent.ask requests for agents on other platforms (set by Bridge's agent hub). */
  onAgentRequest?: (request: AgentRequest) => Promise<string>;

  constructor(private factory: SocketFactory) {
    this.rpc.onEvent = (frame) => {
      if (frame.method === 'event' && frame.params)
        this.handle(frame.params as unknown as NativeEvent);
      if (frame.method === 'agent.request' && frame.params)
        void this.answerAgent(frame.params as unknown as AgentRequest);
    };
    this.rpc.onDisconnect = () => this.emit({ type: 'connection.closed', payload: {} });
  }

  async connect() {
    await this.rpc.connect(this.factory);
    const described = await this.rpc.call<{
      seq: number;
      journal?: string;
      providerManagement?: boolean;
    }>('runtime.describe');
    this.providerManagement = described.providerManagement === true;
    // A different journal (the runtime's home was replaced or restored) or one that is behind
    // what we saw: the `seq` we remember means nothing there. Start live and have Bridge reload,
    // instead of replaying from a number that would hide every new event.
    const replaced =
      this.lastSeq !== undefined &&
      ((this.journal !== undefined && described.journal !== this.journal) ||
        described.seq < this.lastSeq);
    if (replaced) this.lastSeq = undefined;
    this.journal = described.journal;
    this.epoch = epochFor(described.journal);
    // After a reconnect, replay everything durable that happened while away.
    const fromSeq = this.lastSeq ?? described.seq;
    this.lastSeq = fromSeq;
    const sub = await this.rpc.call<{ reset?: boolean }>('events.subscribe', {
      fromSeq,
    });
    if (sub?.reset) this.lastSeq = undefined;
    if (replaced || sub?.reset)
      this.emit({ type: 'sessions.changed', payload: { reason: 'runtime-reset' } });
  }

  disconnect() {
    this.rpc.close();
  }

  subscribe(listener: (event: AgentEvent) => void) {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  private emit(event: AgentEvent) {
    for (const listener of this.listeners) listener(event);
  }

  /** Maps journal events onto the event vocabulary Bridge's conversation reducer uses. */
  handle(e: NativeEvent) {
    if (e.seq) {
      // Each durable event once: overlapping subscriptions (a reconnect racing a slow close)
      // replay events already delivered.
      if (e.seq <= (this.lastSeq ?? 0)) return;
      this.lastSeq = e.seq;
    }
    const base = { sessionId: e.session, ...(e.seq ? { seq: e.seq, epoch: this.epoch } : {}) };
    switch (e.kind) {
      case 'turn.state':
        if (e.data.state === 'thinking') this.emit({ type: 'message.start', ...base, payload: {} });
        break;
      case 'assistant.delta':
        this.emit({ type: 'message.delta', ...base, payload: { text: e.data.text } });
        break;
      case 'assistant.message': {
        const text = String(e.data.text ?? '');
        const calls = (e.data.calls ?? []) as NativeCall[];
        for (const call of calls) this.code.set(call.id, callCode(call));
        if (calls.length) {
          this.finalText.delete(e.session);
          if (text) this.emit({ type: 'message.interim', ...base, payload: { text } });
        } else {
          this.finalText.set(e.session, text);
        }
        break;
      }
      case 'cell.start':
        this.emit({
          type: 'tool.start',
          ...base,
          payload: { tool_id: e.data.call, name: 'run', args_text: e.data.code },
        });
        break;
      case 'cell.result': {
        const id = String(e.data.call ?? '');
        this.emit({
          type: 'tool.complete',
          ...base,
          payload: {
            tool_id: id,
            summary: e.data.receipt,
            result_text: toolDetail(this.code.get(id), e.data.content),
            ...(e.data.checkpoint ? { undo_files: Number(e.data.changedCount ?? 0) } : {}),
            ...(Array.isArray(e.data.images) ? { images: e.data.images } : {}),
          },
        });
        this.code.delete(id);
        break;
      }
      case 'turn.done':
        this.emit({
          type: 'message.complete',
          ...base,
          payload: { text: this.finalText.get(e.session) ?? '' },
        });
        this.finalText.delete(e.session);
        break;
      case 'turn.cancelled':
        this.emit({ type: 'message.complete', ...base, payload: { text: '' } });
        break;
      case 'turn.error':
        this.emit({ type: 'error', ...base, payload: { message: e.data.message } });
        break;
      case 'approval.request': {
        const a = approvalFrom(e.session, e.data);
        this.emit({
          type: 'approval.request',
          ...base,
          payload: {
            prompt_id: a.id,
            description: a.description,
            command: a.command,
            choices: a.choices,
            kind: a.kind,
            reason: a.reason,
            preview: a.preview,
            expires: a.expiresAt,
            effect: a.effect,
          },
        });
        break;
      }
      case 'routine.output':
        this.emit({
          type: 'message.complete',
          ...base,
          payload: { text: String(e.data.text ?? '') },
        });
        break;
      case 'approval.settled':
        this.emit({ type: 'approval.settled', ...base, payload: { prompt_id: e.data.id } });
        break;
      case 'user.message':
        this.emit({ type: 'sessions.changed', ...base, payload: {} });
        break;
      case 'display.lease':
      case 'display.status':
        this.emit({ type: e.kind, payload: e.data });
        break;
    }
  }

  async profiles(): Promise<AgentProfile[]> {
    const agents = await this.rpc.call<NativeAgent[]>('agents.list');
    return agents.map((a) => ({
      id: a.id,
      name: a.name,
      model: a.model,
      preview: a.preview,
      lastActive: a.lastActive,
      sessionId: a.sessionId,
      appearance: (a.meta ?? {}) as Partial<BotCustomization>,
    }));
  }

  async createProfile(name: string, options: Partial<BotCustomization> = {}) {
    const model = options.model
      ? options.provider
        ? `${options.provider}/${options.model}`
        : options.model
      : undefined;
    const agent = await this.rpc.call<NativeAgent>('agents.create', {
      name,
      persona: options.soul,
      model,
      meta: looks(options),
    });
    return { id: agent.id, warnings: [] };
  }

  async describeProfile(id: string): Promise<Partial<BotCustomization>> {
    const agent = (await this.rpc.call<NativeAgent[]>('agents.list')).find((a) => a.id === id);
    if (!agent) throw new Error('That agent no longer exists.');
    const { provider, model } = splitModel(
      agent.meta?.modelSource === 'default' ? '' : agent.model,
    );
    const meta = agent.meta ?? {};
    return {
      title: agent.name,
      soul: agent.persona,
      model,
      provider,
      description: typeof meta.description === 'string' ? meta.description : '',
      color: typeof meta.color === 'string' ? meta.color : undefined,
      shape: meta.shape as BotCustomization['shape'] | undefined,
      face: meta.face as BotCustomization['face'] | undefined,
      glyph: typeof meta.glyph === 'string' ? meta.glyph : '',
      color2: typeof meta.color2 === 'string' ? meta.color2 : '',
      image: typeof meta.image === 'string' ? meta.image : '',
      compute:
        typeof (meta.compute as { dial?: unknown } | undefined)?.dial === 'string'
          ? String((meta.compute as { dial: string }).dial)
          : 'balanced',
    };
  }

  async configureProfile(id: string, options: BotCustomization) {
    await this.rpc.call('agents.update', {
      id,
      name: options.title || undefined,
      persona: options.soul,
      model: options.model
        ? options.provider
          ? `${options.provider}/${options.model}`
          : options.model
        : this.providerManagement && options.useDefaultModel
          ? ''
          : undefined,
      meta: looks(options),
    });
  }

  async deleteProfile(id: string) {
    return this.rpc.call<{ conversations: number; workspace: string }>('agents.delete', { id });
  }

  async models(): Promise<ModelCatalog> {
    const d = await this.rpc.call<{
      providers: { id: string; name?: string; connected?: boolean; models: string[] }[];
    }>('runtime.describe');
    return {
      providers: d.providers.map((p) => ({
        id: p.id,
        name: p.name ?? p.id,
        models: p.models,
        connected: p.connected ?? true,
      })),
    };
  }

  async sessions(profile: string): Promise<AgentSession[]> {
    const rows = await this.rpc.call<NativeSession[]>('sessions.list', { agent: profile });
    return rows.map((s) => ({
      id: s.id,
      title: s.title || 'New conversation',
      startedAt: Math.floor(s.created / 1000),
      running: s.running,
    }));
  }

  async create(profile: string): Promise<SessionSnapshot> {
    const s = await this.rpc.call<NativeSession>('sessions.create', { agent: profile });
    return { id: s.id, messages: [], running: false, approvals: [], epoch: this.epoch };
  }

  async resume(id: string): Promise<SessionSnapshot> {
    const r = await this.rpc.call<{ events: NativeEvent[]; running: boolean }>('sessions.get', {
      id,
    });
    return snapshotFromEvents(id, r.events, r.running, this.epoch);
  }

  async submit(id: string, _profile: string, text: string, attachments: AgentAttachment[] = []) {
    const files = attachments.flatMap((a) =>
      a.handle ? [{ handle: a.handle, name: a.name, mime: a.mime ?? '' }] : [],
    );
    await this.rpc.call('turn.submit', {
      session: id,
      text,
      ...(files.length ? { attachments: files } : {}),
    });
  }

  async cancel(id: string) {
    await this.rpc.call('turn.cancel', { session: id });
  }

  async approve(approval: Approval, _profile: string, choice: string) {
    await this.rpc.call('approval.answer', { id: approval.id, choice });
  }

  /** Tells the runtime which agents on other platforms its agents can ask through Bridge. */
  async setRelay(agents: { name: string; platform: string; description?: string }[]) {
    await this.rpc.call('agents.relay', { agents });
  }

  private async answerAgent(request: AgentRequest) {
    let reply: { text?: string; error?: string };
    try {
      if (!this.onAgentRequest) throw new Error('Bridge is not routing agent requests right now.');
      reply = { text: await this.onAgentRequest(request) };
    } catch (e) {
      reply = { error: e instanceof Error ? e.message : String(e) };
    }
    await this.rpc.call('agents.reply', { id: request.id, ...reply }).catch(() => {});
  }

  usage(sessionId?: string): Promise<UsageSummary> {
    return this.rpc.call<UsageSummary>('usage.summary', sessionId ? { session: sessionId } : {});
  }

  async image(handle: string) {
    const r = await this.rpc.call<{ dataUrl: string }>('blobs.read', { handle, image: true });
    return r.dataUrl;
  }

  async undoStep(sessionId: string, toolId: string) {
    await this.rpc.call('checkpoints.restore', { session: sessionId, call: toolId });
  }

  /** Uploads a file in 3 MB pieces (relays between Bridge and the runtime limit frame sizes). */
  async attach(_id: string, _profile: string, file: File): Promise<AgentAttachment> {
    if (file.size > MAX_ATTACHMENT) throw new Error(`${file.name} is larger than 25 MB.`);
    let upload: string | undefined;
    let offset = 0;
    for (;;) {
      const piece = new Uint8Array(await file.slice(offset, offset + PIECE).arrayBuffer());
      offset += piece.length;
      const more = offset < file.size;
      const r = await this.rpc.call<{ upload?: string; handle?: string; size?: number }>(
        'blobs.write',
        { data: base64(piece), name: file.name, ...(upload ? { upload } : {}), more },
        60000,
      );
      if (!more) {
        if (!r.handle) throw new Error(`The runtime did not store ${file.name}.`);
        return {
          name: file.name,
          handle: r.handle,
          mime: file.type || 'application/octet-stream',
          size: r.size ?? file.size,
        };
      }
      upload = r.upload;
    }
  }

  uiData(handle: string, query: Record<string, unknown>) {
    return this.rpc.call<UiPage>('ui.data', { handle, ...query });
  }

  async uiSubmit(sessionId: string, ui: string, form: string, values: Record<string, unknown>) {
    await this.rpc.call('ui.submit', { session: sessionId, ui, form, values });
  }

  /** A stored file as an object URL, read in pieces. */
  async file(handle: string, mime: string): Promise<string> {
    const parts: BlobPart[] = [];
    let offset = 0;
    for (;;) {
      const r = await this.rpc.call<{ data: string; size: number }>(
        'blobs.read',
        { handle, offset, length: PIECE },
        60000,
      );
      const bytes = Uint8Array.from(atob(r.data), (c) => c.charCodeAt(0));
      parts.push(bytes);
      offset += bytes.length;
      if (offset >= r.size || !bytes.length) break;
    }
    return URL.createObjectURL(new Blob(parts, { type: mime }));
  }
}
