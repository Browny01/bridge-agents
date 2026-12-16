export type ConnectionStatus = 'disconnected' | 'connecting' | 'connected' | 'error';
/** Wire contract a connection speaks. Platforms (OpenClaw, Ollama, ...) map onto one of these. */
/**
 * `acp`: a local coding agent Bridge launches over the Agent Client Protocol (desktop only).
 * `link`: agents that check in to Bridge Native's Agent Link MCP endpoint (Grok Bot, Dots, Muse).
 */
export type ProviderKind = 'hermes' | 'openai' | 'a2a' | 'native' | 'acp' | 'link';
export interface ConnectionConfig {
  id: string;
  name: string;
  provider: ProviderKind;
  /** Origin only (scheme, host, port). */
  url: string;
  local?: boolean;
  /** Platform preset id (for example `openclaw` or `ollama`) used for protocol quirks and hints. */
  platform?: string;
  /** Path prefix under the origin, such as `/v1` or `/agents/research`. */
  path?: string;
  /** Model used when the server cannot list models. */
  model?: string;
  /** ACP: the project folder the agent may work in (absolute path the user chose). */
  cwd?: string;
  /** ACP: absolute path to the agent binary the user confirmed; empty means a PATH lookup. */
  command?: string;
}
export interface AgentCapabilities {
  chat: boolean;
  steering?: boolean;
  computer: boolean;
  attachments: boolean;
  approvals: boolean;
  profiles: boolean;
  voice: boolean;
  tasks: boolean;
  memory: boolean;
  mcp: boolean;
}
export interface BotCustomization {
  /** Explicitly clear an existing Native model override on save. */
  useDefaultModel?: boolean;
  title: string;
  description: string;
  soul: string;
  model: string;
  provider: string;
  color: string;
  reasoning?: string;
  serviceTier?: string;
  /** Bridge Native: how the agent trades cost for quality (`cheap`, `balanced`, `best`). */
  compute?: string;
  shape: AvatarShape;
  /** The avatar's expression; `dots` when unset. */
  face?: AvatarFace;
  /** One emoji or up to two letters shown instead of a face. */
  glyph?: string;
  /** Second color of a gradient; empty for a flat color. */
  color2?: string;
  /** A small square picture (data URL) used instead of the drawn avatar. */
  image?: string;
}
export const avatarShapes = [
  'circle',
  'rounded',
  'triangle',
  'hexagon',
  'diamond',
  'blob',
] as const;
export type AvatarShape = (typeof avatarShapes)[number];
export const avatarFaces = ['dots', 'happy', 'calm', 'wink', 'visor', 'none'] as const;
export type AvatarFace = (typeof avatarFaces)[number];
export interface AgentProfile {
  id: string;
  name: string;
  model?: string;
  preview?: string;
  lastActive?: number;
  sessionId?: string;
  appearance?: Partial<BotCustomization>;
  appearanceRevision?: number;
}
export interface AgentAttachment {
  name: string;
  reference?: string;
  image?: { path: string; mime: string };
  /** Inline content for protocols without a separate upload step. */
  mime?: string;
  dataUrl?: string;
  text?: string;
  /** Stored by the provider (Bridge Native): its handle and size in bytes. */
  handle?: string;
  size?: number;
}
/** A file shown with a message: a local preview, a path on the agent host, or a stored file. */
export interface MessageAttachment {
  name: string;
  path?: string;
  url?: string;
  /** Stored file the provider can return with `file()`. */
  handle?: string;
  /** Smaller JPEG copy to show for stored images. */
  thumb?: string;
  mime?: string;
  size?: number;
}
export interface AgentTool {
  id: string;
  name: string;
  status: 'running' | 'complete';
  detail: string;
  /** Number of files this step changed, when the runtime can undo them. */
  undoFiles?: number;
  /** Screenshots this step took (handles the provider can turn into images). */
  images?: string[];
  /** A delivery status (for example a linked agent that has not checked in), shown even when tool activity is hidden. */
  notice?: boolean;
}
/** One generative UI component (`kind` plus its fields); tables and charts hold a data handle. */
export type UiNode = { kind: string; [field: string]: unknown };
/** Components an agent showed with one `ui.show`, and the forms in it already sent. */
export interface UiBlock {
  id: string;
  spec: UiNode;
  /** Values sent per form id. */
  sent?: Record<string, Record<string, unknown>>;
}
/** Rows the runtime serves for a table page or a chart's points. */
export interface UiPage {
  columns: string[];
  kinds?: string[];
  rows: unknown[][];
  total: number;
  xKind?: string;
  note?: string | null;
}
export interface AgentMessage {
  id: string;
  role: 'user' | 'assistant' | 'tool';
  content: string;
  tool?: AgentTool;
  attachments?: MessageAttachment[];
  /** Generative UI shown with this reply. */
  ui?: UiBlock[];
  /** When it was sent or received (epoch milliseconds), where the platform records it. */
  at?: number;
}
export interface AgentSession {
  id: string;
  title: string;
  preview?: string;
  startedAt: number;
  running?: boolean;
}
export interface Approval {
  id: string;
  sessionId: string;
  description: string;
  command?: string;
  choices: string[];
  generation?: number;
  rpc?: boolean;
  /** `send`: a staged send that leaves when `expiresAt` passes unless undone. */
  kind?: 'approval' | 'send' | 'takeover';
  /** Why the runtime is asking (for example, untrusted web content in the conversation). */
  reason?: string;
  /** What is about to be sent, for staged sends. */
  preview?: string;
  /** Epoch milliseconds when the request resolves on its own. */
  expiresAt?: number;
  /** What kind of effect is asked about (for example `desktop` for a screen handoff). */
  effect?: string;
}
/** Spend and a forecast, for runtimes that account for cost. */
export interface UsageSummary {
  today: { cost: number; tokens: number };
  conversation?: { cost: number; tokens: number; calls: number };
  /** Estimated cost of the next model call in this conversation. */
  next?: { cost: number; tokens: number; priced: boolean };
  dailyCap?: number | null;
  turnCap?: number | null;
  /** The model and effort answering now, and why (Bridge Native's compute governor). */
  route?: { model: string; effort?: string | null; reason: string; text: string };
}
export interface AgentEvent {
  type: string;
  sessionId?: string;
  payload: Record<string, unknown>;
  seq?: number;
  epoch?: string;
  generation?: number;
}
export interface ComputerLease {
  holder: 'human' | 'agent';
  epoch: number;
  viewer_hash?: string | null;
}
export interface ComputerStatus {
  supported: boolean;
  installed: boolean;
  running: boolean;
  missing: string[];
  blocker?: string | null;
  lease: ComputerLease;
  profile_key: string;
}
export interface ComputerTicket extends ComputerStatus {
  ticket: string;
  path: string;
  viewer_id: string;
}
export interface AgentComputer {
  status(profile: string): Promise<ComputerStatus>;
  start(profile: string): Promise<ComputerStatus>;
  observe(profile: string, viewerId?: string): Promise<ComputerTicket>;
  takeOver(profile: string, viewerId: string): Promise<ComputerLease>;
  handBack(profile: string, viewerId: string): Promise<ComputerLease>;
}
export interface AgentVoice {
  id: string;
  transcribe(audio: Blob, signal: AbortSignal): AsyncIterable<string>;
  speak(text: string, signal: AbortSignal): AsyncIterable<Uint8Array>;
}
export interface AgentTask {
  id: string;
  name: string;
  status: 'scheduled' | 'running' | 'complete' | 'error';
  nextRun?: number;
}
export interface AgentInteraction {
  id: string | number;
  sessionId: string;
  method: string;
  params: Record<string, unknown>;
  generation?: number;
  canonical?: boolean;
}
export interface SessionSnapshot {
  id: string;
  messages: AgentMessage[];
  running: boolean;
  model?: string;
  approvals: Approval[];
  lastSeq?: number;
  epoch?: string;
}
export interface ModelCatalog {
  providers: {
    id: string;
    name: string;
    models: string[];
    capabilities?: Record<string, { reasoning?: boolean; fast?: boolean }>;
    connected: boolean;
  }[];
}
export interface ManagementApi {
  read(
    section: string,
    profile: string,
    params?: Record<string, unknown>,
  ): Promise<Record<string, unknown>>;
  write(
    action: string,
    profile: string,
    params: Record<string, unknown>,
  ): Promise<Record<string, unknown>>;
}
export interface AgentProvider {
  readonly management?: ManagementApi;
  models?(profile: string, sessionId?: string): Promise<ModelCatalog>;
  readArtifact?(path: string, profile: string, sessionId?: string): Promise<string>;
  readonly capabilities: AgentCapabilities;
  readonly computer: AgentComputer;
  connect(): Promise<void>;
  disconnect(): void;
  profiles(): Promise<AgentProfile[]>;
  createProfile?(
    name: string,
    options?: Partial<BotCustomization>,
  ): Promise<{ id: string; warnings: string[] }>;
  describeProfile?(id: string): Promise<Partial<BotCustomization>>;
  configureProfile?(id: string, options: BotCustomization, revision?: number): Promise<void>;
  /** Deletes an agent and its conversations. The provider explains what it kept. */
  deleteProfile?(id: string): Promise<{ conversations?: number; workspace?: string }>;
  sessions(profile: string, options?: { title?: string; limit?: number }): Promise<AgentSession[]>;
  create(
    profile: string,
    model?: string,
    provider?: string,
    options?: { reasoning?: string; serviceTier?: string },
  ): Promise<SessionSnapshot>;
  resume(id: string, profile: string): Promise<SessionSnapshot>;
  submit(id: string, profile: string, text: string, attachments?: AgentAttachment[]): Promise<void>;
  cancel(id: string, profile: string): Promise<void>;
  interactions?(): AgentInteraction[];
  answerInteraction?(
    request: AgentInteraction,
    answers: Record<string, string | null> | string,
    profile: string,
  ): Promise<void>;
  approve(approval: Approval, profile: string, choice: string): Promise<void>;
  /**
   * True when `management.read('transcript')` pages a conversation's older messages (Hermes).
   * Providers that return the whole conversation on resume (Bridge Native) leave it unset, so
   * Bridge shows no "Load older messages" button.
   */
  historyPaging?: boolean;
  /** Spend today and in a conversation, with a forecast of the next step. */
  usage?(sessionId?: string): Promise<UsageSummary>;
  /** An image a step produced (a browser screenshot), as a data URL. */
  image?(handle: string): Promise<string>;
  /** A stored file as an object or data URL, for showing and downloading attachments. */
  file?(handle: string, mime: string): Promise<string>;
  /** Rows for a generative UI table page or chart (`{offset, limit, sort, desc, filter}` or `{chart, x, y, points}`). */
  uiData?(handle: string, query: Record<string, unknown>): Promise<UiPage>;
  /** Sends a generative UI form's values to the agent. */
  uiSubmit?(
    sessionId: string,
    ui: string,
    form: string,
    values: Record<string, unknown>,
  ): Promise<void>;
  /** Puts files back the way they were before a tool step ran. */
  undoStep?(sessionId: string, toolId: string): Promise<void>;
  attach(id: string, profile: string, file: File): Promise<AgentAttachment>;
  subscribe(listener: (event: AgentEvent) => void): () => void;
}
export interface WireSocket {
  send(text: string): void | Promise<void>;
  close(): void;
  onmessage: ((text: string) => void) | null;
  onclose: (() => void) | null;
}
export type SocketFactory = () => Promise<WireSocket>;
export const noCapabilities: AgentCapabilities = {
  chat: false,
  computer: false,
  attachments: false,
  approvals: false,
  profiles: false,
  voice: false,
  tasks: false,
  memory: false,
  mcp: false,
};
export function validateEndpoint(raw: string): URL {
  const url = new URL(raw);
  if (
    !['https:', 'http:'].includes(url.protocol) ||
    url.username ||
    url.password ||
    url.search ||
    url.hash ||
    !['', '/'].includes(url.pathname)
  )
    throw new Error('Enter an HTTPS origin without a path, credentials, query, or fragment.');
  if (url.protocol === 'http:' && !['localhost', '127.0.0.1', '[::1]'].includes(url.hostname))
    throw new Error(
      'Remote connections require HTTPS. Use a TLS reverse proxy or a local SSH tunnel.',
    );
  return url;
}
