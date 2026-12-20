import type { AgentInteraction } from '@bridge/core';
import {
  noCapabilities,
  avatarFaces,
  avatarShapes,
  type AgentProvider,
  type AgentCapabilities,
  type AgentEvent,
  type AgentProfile,
  type ManagementApi,
  type ModelCatalog,
  type BotCustomization,
  type AgentSession,
  type SessionSnapshot,
  type AgentMessage,
  type AgentAttachment,
  type Approval,
  type SocketFactory,
  type ComputerStatus,
  type ComputerTicket,
  type ComputerLease,
} from '@bridge/core';
import { RpcClient, RpcError, type RpcFrame } from './rpc';
export { RpcClient, RpcError } from './rpc';
type Row = Record<string, unknown>;
const object = (v: unknown): Row => (v && typeof v === 'object' ? (v as Row) : {});
export function contentText(value: unknown): string {
  if (typeof value === 'string') return value;
  if (!Array.isArray(value)) return '';
  return value
    .map((p) => {
      const part = object(p);
      return part.type === 'text'
        ? String(part.text ?? '')
        : part.type === 'image_url'
          ? '[Image attachment]'
          : '';
    })
    .filter(Boolean)
    .join('\n');
}
export function normalizeMessages(rows: unknown[]): AgentMessage[] {
  return rows.flatMap((v, i) => {
    const r = object(v);
    if (r.display_kind === 'hidden' || !['user', 'assistant', 'tool'].includes(String(r.role)))
      return [];
    const content = contentText(r.content ?? r.text);
    return content
      ? [
          {
            id: String(r._row_id ?? r.row_id ?? r.id ?? `history-${i}`),
            role: r.role as AgentMessage['role'],
            content,
            attachments: Array.isArray(r.content)
              ? r.content.flatMap((part: unknown) => {
                  const p = object(part);
                  const u = object(p.image_url);
                  return p.type === 'image_url' &&
                    typeof u.url === 'string' &&
                    /^data:image\/(png|jpeg|gif|webp);base64,/.test(u.url)
                    ? [{ name: 'Image attachment', url: u.url }]
                    : [];
                })
              : undefined,
          },
        ]
      : [];
  });
}
export class HermesProvider implements AgentProvider {
  readonly rpc = new RpcClient();
  capabilities: AgentCapabilities = { ...noCapabilities };
  canonical = false;
  private listeners = new Set<(e: AgentEvent) => void>();
  private generations = new Map<string, number>();
  private ready?: () => void;
  private earlyReady = false;
  private heartbeat?: ReturnType<typeof setInterval>;
  constructor(
    private factory: SocketFactory,
    private httpTransport?: (
      route: string,
      method: string,
      query: Record<string, string>,
      body?: unknown,
    ) => Promise<Record<string, unknown>>,
    private readonly relayed = false,
  ) {
    this.rpc.onEvent = (frame) => this.handle(frame);
    this.rpc.onDisconnect = () => {
      clearInterval(this.heartbeat);
      this.emit({ type: 'connection.closed', payload: {} });
    };
  }
  private requests = new Map<string, AgentInteraction>();
  interactions() {
    return [...this.requests.values()];
  }
  async answerInteraction(
    request: AgentInteraction,
    answer: Record<string, string | null> | string,
    profile = 'default',
  ) {
    if (!this.requests.has(String(request.id))) throw Error('This request is no longer active.');
    if (request.canonical) {
      await this.rpc.call('clarify.respond', {
        profile,
        session_id: request.sessionId,
        prompt_id: request.id,
        execution_generation: request.generation,
        answer: typeof answer === 'string' ? answer : (answer.question ?? ''),
      });
    } else {
      await this.rpc.respond(
        request.id,
        request.method === 'clarify'
          ? { answers: answer, outcome: 'submitted' }
          : { value: answer },
      );
    }
    this.requests.delete(String(request.id));
    this.emit({ type: 'interaction.changed', sessionId: request.sessionId, payload: {} });
  }
  private emit(event: AgentEvent) {
    for (const listener of this.listeners) listener(event);
  }
  private handle(frame: RpcFrame) {
    const p = frame.params ?? {};
    if (frame.method === 'event') {
      const e: AgentEvent = {
        type: String(p.type),
        sessionId: typeof p.session_id === 'string' ? p.session_id : undefined,
        payload: object(p.payload),
        seq: typeof p.seq === 'number' ? p.seq : undefined,
        epoch: typeof p.replay_epoch === 'string' ? p.replay_epoch : undefined,
        generation: typeof p.execution_generation === 'number' ? p.execution_generation : undefined,
      };
      if (e.type === 'gateway.ready') {
        this.canonical = e.payload.session_authority === true;
        this.earlyReady = true;
        this.ready?.();
      }
      if (e.sessionId && e.generation !== undefined)
        this.generations.set(e.sessionId, e.generation);
      if (e.type === 'clarify.request' && e.sessionId)
        this.requests.set(String(e.payload.prompt_id), {
          id: String(e.payload.prompt_id),
          sessionId: e.sessionId,
          method: 'clarify',
          canonical: true,
          generation: Number(e.payload.execution_generation ?? e.generation),
          params: {
            questions: [
              {
                qid: 'question',
                question: e.payload.question,
                choices: e.payload.choices,
                multi_select: e.payload.multi_select,
              },
            ],
          },
        });
      if (e.type === 'request.cancel' || e.type === 'clarify.settled')
        this.requests.delete(String(e.payload.id ?? e.payload.prompt_id));
      this.emit(e);
    } else if (frame.id !== undefined && frame.method) {
      if (['clarify', 'secret', 'sudo', 'vault.unlock_prompt'].includes(frame.method)) {
        this.requests.set(String(frame.id), {
          id: frame.id,
          sessionId: String(p.session_id ?? ''),
          method: frame.method,
          params: p,
        });
        this.emit({
          type: 'interaction.changed',
          sessionId: String(p.session_id ?? ''),
          payload: {},
        });
      } else if (frame.method === 'approval')
        this.emit({
          type: 'approval.request',
          sessionId: String(p.session_id ?? p.gateway_session_id ?? ''),
          payload: { ...p, rpc_id: frame.id },
        });
      else
        void this.rpc.respond(frame.id, undefined, {
          code: -32601,
          message: 'This client does not support that interaction. Use a supported Hermes client.',
        });
    }
  }
  async connect() {
    try {
      await this.rpc.connect(this.factory);
      if (!this.earlyReady)
        await new Promise<void>((resolve, reject) => {
          const timer = setTimeout(
            () => reject(new Error('Hermes did not send gateway.ready.')),
            15000,
          );
          this.ready = () => {
            clearTimeout(timer);
            resolve();
          };
        });
      await this.rpc.call('client.capabilities', { server_requests: true });
      if (this.canonical) await this.rpc.call('runtime.describe');
      // Only implemented surfaces are enabled. Method-not-found disables optional surfaces below.
      this.capabilities = {
        ...noCapabilities,
        chat: true,
        attachments: !this.relayed,
        approvals: true,
        profiles: true,
        tasks: !!this.httpTransport,
        memory: !!this.httpTransport,
        mcp: !this.relayed,
      };
      if (!this.relayed)
        try {
          await this.computer.status('default');
          this.capabilities.computer = true;
        } catch (e) {
          if (!(e instanceof RpcError && e.code === -32601))
            this.emit({
              type: 'notice',
              payload: {
                message: 'Computer status unavailable. Check the Computer pane after connecting.',
              },
            });
        }
      this.heartbeat = setInterval(() => {
        void this.rpc.call('ping', {}, 10000).catch(() => this.disconnectWithEvent());
      }, 20000);
    } catch (e) {
      this.disconnect();
      throw e;
    }
  }
  private disconnectWithEvent() {
    this.disconnect();
    this.emit({ type: 'connection.closed', payload: {} });
  }
  disconnect() {
    this.requests.clear();
    clearInterval(this.heartbeat);
    this.rpc.close();
    this.earlyReady = false;
  }
  subscribe(listener: (e: AgentEvent) => void) {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }
  private async http(
    route: string,
    method: string,
    profile: string,
    params: Record<string, unknown> = {},
  ) {
    const transport = this.httpTransport;
    if (!transport)
      throw new Error('This connection does not provide authenticated file/management access.');
    const query: Record<string, string> = { profile };
    if (method === 'GET')
      for (const [k, v] of Object.entries(params)) if (v !== undefined) query[k] = String(v);
    return transport(route, method, query, method === 'GET' ? undefined : params);
  }
  async models(profile: string, sessionId?: string): Promise<ModelCatalog> {
    const r = await this.rpc.call<Row>('model.options', {
      profile,
      ...(sessionId ? { session_id: sessionId } : {}),
    });
    return {
      providers: (Array.isArray(r.providers) ? r.providers : []).map((raw) => {
        const p = object(raw);
        return {
          id: String(p.slug),
          capabilities: object(p.capabilities) as Record<
            string,
            { reasoning?: boolean; fast?: boolean }
          >,
          name: String(p.name ?? p.slug),
          models: Array.isArray(p.models) ? p.models.map(String) : [],
          connected:
            p.authenticated === true || p.is_current === true || p.is_user_defined === true,
        };
      }),
    };
  }
  async readArtifact(path: string, profile: string, sessionId?: string) {
    const r = await this.http('/api/fs/read-data-url', 'GET', profile, {
      path,
      ...(sessionId ? { session_id: sessionId } : {}),
    });
    if (typeof r.dataUrl !== 'string' || !r.dataUrl.startsWith('data:'))
      throw new Error('No downloadable file returned.');
    return r.dataUrl;
  }
  /** `session.transcript` pages older messages. */
  readonly historyPaging = true;
  readonly management: ManagementApi = {
    read: async (section, profile, params = {}) => {
      const rpc: Record<string, string> = {
        capabilities: 'profiles.describe',
        commands: 'commands.catalog',
        transcript: 'session.transcript',
        groupCapabilities: 'groups.capabilities',
        groups: 'groups.list',
        groupState: 'groups.state',
        groupLog: 'groups.log',
        mcp: 'mcp.servers.list',
        skills: 'skills.manage',
        usage: 'usage.bars',
      };
      if (rpc[section])
        return this.rpc.call<Row>(rpc[section], {
          profile,
          ...(section === 'capabilities' ? { name: profile } : {}),
          ...params,
        });
      if (section === 'memory.file') {
        const r = await this.rpc.call<Row>('config.get', { key: 'profile', profile });
        const path =
          String(r.home) + '/memories/' + (params.kind === 'user' ? 'USER.md' : 'MEMORY.md');
        try {
          const value = await this.http('/api/fs/read-text', 'GET', profile, { path });
          if (value.truncated)
            throw new Error(
              'Memory is too large to edit safely in Bridge. Use Hermes to edit this file.',
            );
          return value;
        } catch (error) {
          if (String(error).includes('HTTP 404')) return { path, text: '' };
          throw error;
        }
      }
      const routes: Record<string, string> = {
        tasks: '/api/cron/jobs',
        memory: '/api/memory',
        logs: '/api/logs',
        text: '/api/fs/read-text',
      };
      if (section === 'task')
        return this.http('/api/cron/jobs/' + encodeURIComponent(String(params.id)), 'GET', profile);
      if (section === 'runs')
        return this.http(
          '/api/cron/jobs/' + encodeURIComponent(String(params.id)) + '/runs',
          'GET',
          profile,
        );
      if (!routes[section]) throw new Error('Unsupported management section');
      const r = await this.http(routes[section], 'GET', profile, params);
      return section === 'tasks' ? { jobs: Array.isArray(r) ? r : (r.jobs ?? []) } : r;
    },
    write: async (action, profile, params) => {
      const rpc: Record<string, string> = {
        'capabilities.save': 'profiles.configure',
        'mcp.add': 'mcp.servers.add',
        'mcp.credential': 'mcp.servers.set_api_key',
        'group.create': 'groups.create',
        'group.disband': 'groups.disband',
        'group.send': 'groups.send',
        'group.stop': 'groups.stop',
        'group.approve': 'groups.approve',
        command: 'command.dispatch',
        'mcp.remove': 'mcp.servers.remove',
        'mcp.test': 'mcp.servers.test',
      };
      if (rpc[action]) {
        const r = await this.rpc.call<Row>(rpc[action], {
          profile,
          ...(action === 'capabilities.save' ? { name: profile } : {}),
          ...params,
        });
        if (r.ok === false) throw new Error(String(r.error ?? 'Changes were not applied'));
        return r;
      }
      if (action === 'memory.save') return this.http('/api/fs/write-text', 'POST', profile, params);
      if (action === 'memory.provider')
        return this.http('/api/memory/provider', 'PUT', profile, params);
      const { id, ...body } = params;
      const base = '/api/cron/jobs' + (id ? '/' + encodeURIComponent(String(id)) : '');
      const methods: Record<string, string> = {
        'tasks.create': 'POST',
        'tasks.update': 'PUT',
        'tasks.delete': 'DELETE',
        'tasks.pause': 'POST',
        'tasks.resume': 'POST',
        'tasks.trigger': 'POST',
        'tasks.cancel': 'POST',
      };
      if (!methods[action]) throw new Error('Unsupported management action');
      const suffix = ['tasks.pause', 'tasks.resume', 'tasks.trigger', 'tasks.cancel'].includes(
        action,
      )
        ? '/' + action.split('.')[1]
        : '';
      return this.http(
        base + suffix,
        methods[action],
        profile,
        action === 'tasks.update' ? { updates: body } : body,
      );
    },
  };
  async profiles(): Promise<AgentProfile[]> {
    try {
      const r = await this.rpc.call<{ profiles: Row[] }>('profiles.list');
      return r.profiles.map((p) => {
        const canonicalSession = object(p.canonical_session),
          lastSession = object(p.last_session);
        const session =
          Number(lastSession.last_active ?? lastSession.updated_at ?? 0) >
          Number(canonicalSession.last_active ?? canonicalSession.updated_at ?? 0)
            ? lastSession
            : object(p.canonical_session ?? p.last_session);
        const appearance = object(object(p.ui_meta)['bridge-agents']);
        const lastActive = Number(session.last_active || session.started_at || 0);
        return {
          id: String(p.name ?? p.id),
          name: String(appearance.title || p.display_name || p.name || p.id),
          appearance: {
            reasoning: typeof appearance.reasoning === 'string' ? appearance.reasoning : undefined,
            serviceTier:
              typeof appearance.serviceTier === 'string' ? appearance.serviceTier : undefined,
            title: String(appearance.title || p.display_name || p.name || p.id),
            color: /^#[0-9a-f]{6}$/i.test(String(appearance.color))
              ? String(appearance.color)
              : undefined,
            shape: (avatarShapes as readonly string[]).includes(String(appearance.shape))
              ? (appearance.shape as BotCustomization['shape'])
              : undefined,
            face: (avatarFaces as readonly string[]).includes(String(appearance.face))
              ? (appearance.face as BotCustomization['face'])
              : undefined,
            glyph: typeof appearance.glyph === 'string' ? appearance.glyph.slice(0, 8) : undefined,
            color2: /^#[0-9a-f]{6}$/i.test(String(appearance.color2))
              ? String(appearance.color2)
              : undefined,
          },
          appearanceRevision: Number(object(p.ui_meta_revisions)['bridge-agents'] || 0),
          model: typeof p.model === 'string' ? p.model : undefined,
          preview: typeof session.preview === 'string' ? session.preview : undefined,
          lastActive:
            Number.isFinite(lastActive) && lastActive > 0 && lastActive < 8.64e12 ? lastActive : 0,
          sessionId:
            typeof (session.resolved_id ?? session.id) === 'string'
              ? String(session.resolved_id ?? session.id)
              : undefined,
        };
      });
    } catch (e) {
      if (e instanceof RpcError && e.code === -32601) {
        this.capabilities.profiles = false;
        return [{ id: 'default', name: 'Default' }];
      }
      throw e;
    }
  }
  async createProfile(
    name: string,
    options: Partial<BotCustomization> = {},
  ): Promise<{ id: string; warnings: string[] }> {
    if (!/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$/.test(name))
      throw new Error('Use 1–64 letters, numbers, hyphens, or underscores for the agent name.');
    const result = await this.rpc.call<{ name: string; warnings?: string[] }>('profiles.create', {
      name,
      ...(options.description ? { description: options.description } : {}),
      ...(options.soul ? { soul: options.soul } : {}),
      ...(options.model && options.provider
        ? { model: options.model, provider: options.provider }
        : {}),
    });
    return { id: result.name, warnings: result.warnings ?? [] };
  }
  async describeProfile(id: string): Promise<Partial<BotCustomization>> {
    const r = await this.rpc.call<Row>('profiles.describe', { name: id });
    const model = object(r.model);
    return {
      description: String(r.description ?? ''),
      soul: String(r.soul ?? ''),
      model: String(model.default ?? ''),
      provider: String(model.provider ?? ''),
      reasoning: String(object(object(r.ui_meta)['bridge-agents']).reasoning ?? ''),
      serviceTier: String(object(object(r.ui_meta)['bridge-agents']).serviceTier ?? ''),
    };
  }
  async configureProfile(id: string, options: BotCustomization, revision = 0): Promise<void> {
    if (Boolean(options.model.trim()) !== Boolean(options.provider.trim()))
      throw new Error('Set both model and provider, or leave both blank.');
    const r = await this.rpc.call<Row>('profiles.configure', {
      name: id,
      description: options.description,
      soul: options.soul,
      ui_meta: {
        'bridge-agents': {
          title: options.title,
          color: options.color,
          shape: options.shape,
          face: options.face,
          glyph: options.glyph,
          color2: options.color2,
          reasoning: options.reasoning,
          serviceTier: options.serviceTier,
        },
      },
      ui_meta_expected_revisions: { 'bridge-agents': revision },
      ...(options.model && options.provider
        ? { model: options.model, provider: options.provider }
        : {}),
    });
    if (r.confirm_required)
      throw new Error(
        String(
          r.confirm_message ||
            'Confirm this model in Hermes before selecting it. Other settings may have saved.',
        ),
      );
    if (r.ok !== true || Object.keys(object(object(r.applied).ui_meta_conflicts)).length)
      throw new Error(
        'Some settings were not saved. Reopen the editor to load current settings before retrying.',
      );
  }
  async sessions(
    profile: string,
    options: { title?: string; limit?: number } = {},
  ): Promise<AgentSession[]> {
    const replies = this.canonical
      ? await Promise.all([
          this.rpc.call<{ sessions: Row[] }>('session.list', {
            profile,
            limit: options.limit ?? 200,
            ...(options.title ? { title: options.title } : {}),
            scope: 'live',
          }),
          this.rpc.call<{ sessions: Row[] }>('session.list', {
            profile,
            limit: options.limit ?? 200,
            ...(options.title ? { title: options.title } : {}),
            scope: 'stored',
          }),
        ])
      : [await this.rpc.call<{ sessions: Row[] }>('session.list', { profile, limit: 200 })];
    const rows = new Map<string, AgentSession>();
    for (const reply of replies)
      for (const s of reply.sessions) {
        const id = String(s.resolved_id ?? s.session_id ?? s.id);
        if (!rows.has(id))
          rows.set(id, {
            id,
            title: String(s.title || 'Untitled conversation'),
            preview: typeof s.preview === 'string' ? s.preview : undefined,
            startedAt: Number(s.started_at ?? 0),
            running: s.running === true,
          });
      }
    return [...rows.values()].sort((a, b) => b.startedAt - a.startedAt);
  }

  private snapshot(r: Row): SessionSnapshot {
    const id = String(r.session_id);
    const info = object(r.info);
    this.generations.set(id, Number(r.execution_generation ?? 0));
    for (const [key, request] of this.requests)
      if (request.sessionId === id) this.requests.delete(key);
    for (const prompt of Array.isArray(r.prompts) ? (r.prompts as Row[]) : []) {
      if (prompt.kind === 'clarify')
        this.handle({
          method: 'event',
          params: { type: 'clarify.request', session_id: id, payload: prompt },
        });
    }
    const approvals: Approval[] = (Array.isArray(r.prompts) ? (r.prompts as Row[]) : [])
      .filter((p) => p.kind === 'approval')
      .map((p) => ({
        id: String(p.prompt_id),
        sessionId: id,
        description: String(p.description ?? 'Permission requested'),
        command: String(p.command ?? ''),
        choices: Array.isArray(p.choices) ? (p.choices as string[]) : ['deny'],
        generation: Number(p.execution_generation),
      }));
    for (const request of Array.isArray(r.open_requests) ? (r.open_requests as Row[]) : []) {
      const p = object(request.params);
      if (request.method === 'approval')
        approvals.push({
          id: String(request.id),
          sessionId: id,
          description: String(p.description ?? 'Permission requested'),
          command: String(p.command ?? ''),
          choices: Array.isArray(p.choices) ? (p.choices as string[]) : ['deny'],
          rpc: true,
        });
      else
        this.handle({
          id: String(request.id),
          method: String(request.method),
          params: { ...p, session_id: id },
        });
    }
    return {
      id,
      messages: normalizeMessages(Array.isArray(r.messages) ? r.messages : []),
      running: r.running === true,
      model: typeof info.model === 'string' ? info.model : undefined,
      approvals,
      lastSeq: typeof r.last_sequence === 'number' ? r.last_sequence : undefined,
      epoch: typeof r.replay_epoch === 'string' ? r.replay_epoch : undefined,
    };
  }
  async create(
    profile: string,
    model?: string,
    provider?: string,
    options: { reasoning?: string; serviceTier?: string } = {},
  ) {
    const r = await this.rpc.call<Row>('session.create', {
      profile,
      source: this.canonical ? 'gui' : 'desktop',
      ...(model ? { model, ...(provider ? { provider } : {}) } : {}),
      ...(options.reasoning
        ? this.canonical
          ? { reasoning: options.reasoning }
          : { reasoning_effort: options.reasoning }
        : {}),
      ...(options.serviceTier ? { service_tier: options.serviceTier } : {}),
      ...(this.canonical
        ? { request_id: crypto.randomUUID() }
        : { close_on_disconnect: false, idempotency_key: crypto.randomUUID() }),
    });
    return this.snapshot(r);
  }
  async resume(id: string, profile: string) {
    return this.snapshot(
      await this.rpc.call<Row>('session.resume', {
        session_id: id,
        profile,
        source: this.canonical ? 'gui' : 'desktop',
      }),
    );
  }
  async submit(id: string, profile: string, text: string, attachments: AgentAttachment[] = []) {
    const images = attachments.flatMap((a) => (a.image ? [a.image] : []));
    await this.rpc.call(
      'prompt.submit',
      {
        session_id: id,
        profile,
        text,
        ...(this.canonical
          ? {
              submission_id: crypto.randomUUID(),
              ...(images.length ? { attachments: images } : {}),
            }
          : {}),
      },
      120000,
    );
  }
  async cancel(id: string, profile: string) {
    await this.rpc.call('session.interrupt', {
      session_id: id,
      profile,
      ...(this.canonical ? { execution_generation: this.generations.get(id) ?? 0 } : {}),
    });
  }
  async approve(approval: Approval, profile: string, choice: string) {
    if (!approval.choices.includes(choice))
      throw new Error('That choice was not offered by Hermes.');
    if (approval.rpc) {
      await this.rpc.respond(approval.id, { choice });
      return;
    }
    await this.rpc.call('approval.respond', {
      session_id: approval.sessionId,
      profile,
      choice,
      ...(this.canonical
        ? {
            prompt_id: approval.id,
            execution_generation: approval.generation ?? this.generations.get(approval.sessionId),
          }
        : { request_id: approval.id }),
    });
  }
  async attach(id: string, profile: string, file: File) {
    if (file.size > 10 * 1024 * 1024) throw new Error('Attachments are limited to 10 MB.');
    const data = new Uint8Array(await file.arrayBuffer());
    // Encode in 32 KB slices; per-byte string concatenation takes seconds for 10 MB files.
    const slices: string[] = [];
    for (let i = 0; i < data.length; i += 0x8000)
      slices.push(String.fromCharCode(...data.subarray(i, i + 0x8000)));
    const base64 = btoa(slices.join(''));
    if (file.type.startsWith('image/')) {
      const r = await this.rpc.call<{ attached: boolean; path: string; mime?: string }>(
        'image.attach_bytes',
        { session_id: id, profile, filename: file.name, content_base64: base64 },
      );
      if (!r.attached) throw new Error('Hermes did not attach the image.');
      return {
        name: file.name,
        ...(this.canonical ? { image: { path: r.path, mime: r.mime ?? file.type } } : {}),
      };
    }
    const r = await this.rpc.call<{ ref_text: string }>('file.attach', {
      session_id: id,
      profile,
      name: file.name,
      data_url: `data:${file.type || 'application/octet-stream'};base64,${base64}`,
    });
    return { name: file.name, reference: r.ref_text };
  }
  readonly computer = {
    status: (profile: string) => this.rpc.call<ComputerStatus>('display.status', { profile }),
    start: (profile: string) => this.rpc.call<ComputerStatus>('display.start', { profile }, 120000),
    observe: (profile: string, viewerId?: string) =>
      this.rpc.call<ComputerTicket>('display.observe', {
        profile,
        ...(viewerId ? { viewer_id: viewerId } : {}),
      }),
    takeOver: async (profile: string, viewerId: string) =>
      (
        await this.rpc.call<{ lease: ComputerLease }>('display.lease.acquire', {
          profile,
          viewer_id: viewerId,
          reason: 'Bridge user requested control',
        })
      ).lease,
    handBack: async (profile: string, viewerId: string) =>
      (
        await this.rpc.call<{ lease: ComputerLease }>('display.lease.release', {
          profile,
          viewer_id: viewerId,
        })
      ).lease,
  };
}
