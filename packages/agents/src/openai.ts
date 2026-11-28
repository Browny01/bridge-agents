import type { AgentAttachment, AgentMessage, AgentProfile } from '@bridge/core';
import { describeHttpFailure, LocalProvider, type TurnContext, type TurnResult } from './local';
import { SseParser, type AgentHttp } from './http';
import type { SessionStore } from './local';

export interface OpenAIOptions {
  /** Platform preset, used for model naming and error hints. */
  platform?: string;
  /** Path prefix before `/v1`, when the server is mounted below the origin. */
  path?: string;
  /** Fallback model for servers that cannot list models. */
  model?: string;
  /** Optional system prompt added to every request. */
  system?: string;
}
type Part =
  | { type: 'text'; text: string }
  | { type: 'image_url'; image_url: { url: string } }
  | { type: 'file'; file: { filename: string; file_data: string } };
type ChatMessage = { role: 'system' | 'user' | 'assistant'; content: string | Part[] };

const clean = (path = '') => path.replace(/\/+$/, '');

/**
 * Talks to any OpenAI-compatible server (`/v1/models`, `/v1/chat/completions`):
 * OpenClaw's gateway, Ollama, LM Studio, vLLM, LiteLLM, Open WebUI, OpenRouter, and Hermes' API server.
 * A "bot" is one model id, or for OpenClaw one agent target (`openclaw/<agentId>`).
 */
export class OpenAIProvider extends LocalProvider {
  private modelIds: string[] = [];
  constructor(
    http: AgentHttp,
    private readonly options: OpenAIOptions = {},
    store?: SessionStore,
  ) {
    super(http, store, 'openai');
  }
  private get openclaw() {
    return this.options.platform === 'openclaw';
  }
  private path(route: string) {
    const base = clean(this.options.path);
    return `${base.endsWith('/v1') ? base : `${base}/v1`}${route}`;
  }
  private hint() {
    return this.openclaw
      ? {
          notFound:
            'OpenClaw’s OpenAI-compatible endpoint is off. Enable gateway.http.endpoints.chatCompletions.enabled in your OpenClaw config, then reconnect.',
          auth: 'OpenClaw refused the gateway token or password. Use the shared secret from gateway.auth.',
        }
      : {
          notFound: 'This server has no OpenAI-compatible /v1 API at that address.',
        };
  }
  async connect() {
    await this.restore();
    const response = await this.http.request({ path: this.path('/models') });
    if (response.status === 404 && this.options.model) return;
    if (response.status < 200 || response.status >= 300)
      throw new Error(describeHttpFailure(response.status, response.body, this.hint()));
    try {
      const data = (JSON.parse(response.body) as { data?: { id?: unknown }[] }).data ?? [];
      this.modelIds = data.map((m) => String(m.id ?? '')).filter(Boolean);
    } catch {
      throw new Error(
        'The server answered, but not with an OpenAI-style model list. Check the address and path.',
      );
    }
  }
  async profiles(): Promise<AgentProfile[]> {
    let ids = this.modelIds.length ? this.modelIds : this.options.model ? [this.options.model] : [];
    // OpenClaw lists `openclaw` and `openclaw/default` as aliases of the default agent, which
    // is also listed by its own id.
    if (this.openclaw && ids.some((id) => /^openclaw\/(?!default$)/.test(id)))
      ids = ids.filter((id) => id !== 'openclaw' && id !== 'openclaw/default');
    const latest = new Map<string, { id: string; at: number }>();
    for (const s of this.sessionRows.values()) {
      const seen = latest.get(s.profile);
      if (!seen || s.startedAt > seen.at) latest.set(s.profile, { id: s.id, at: s.startedAt });
    }
    return ids.slice(0, 200).map((id) => {
      const last = [...this.sessionRows.values()]
        .filter((s) => s.profile === id)
        .toSorted((a, b) => b.startedAt - a.startedAt)[0];
      return {
        id,
        name: this.displayName(id),
        model: id,
        sessionId: latest.get(id)?.id,
        lastActive: last?.startedAt,
        preview: last?.messages.at(-1)?.content.slice(0, 160),
      };
    });
  }
  private displayName(id: string) {
    if (this.openclaw) {
      if (id === 'openclaw' || id === 'openclaw/default') return 'OpenClaw';
      return id.replace(/^openclaw[/:]/, '');
    }
    return id;
  }
  private userContent(text: string, attachments: AgentAttachment[]): string | Part[] {
    if (!attachments.length) return text;
    const parts: Part[] = [];
    let body = text;
    for (const a of attachments) {
      if (a.text !== undefined) body += `\n\n--- ${a.name} ---\n${a.text}`;
      else if (a.dataUrl && a.mime?.startsWith('image/'))
        parts.push({ type: 'image_url', image_url: { url: a.dataUrl } });
      else if (a.dataUrl)
        parts.push({ type: 'file', file: { filename: a.name, file_data: a.dataUrl } });
    }
    return [{ type: 'text', text: body }, ...parts];
  }
  private toMessages(history: AgentMessage[]): ChatMessage[] {
    return history
      .filter((m) => m.role !== 'tool' && m.content)
      .map((m) => ({ role: m.role === 'assistant' ? 'assistant' : 'user', content: m.content }));
  }
  protected async runTurn(context: TurnContext): Promise<TurnResult> {
    const { session, history, text, attachments, signal } = context;
    const user: ChatMessage = { role: 'user', content: this.userContent(text, attachments) };
    // OpenClaw keeps its own session for a session key; other servers are stateless.
    const messages: ChatMessage[] = this.openclaw
      ? [user]
      : [
          ...(this.options.system
            ? [{ role: 'system' as const, content: this.options.system }]
            : []),
          ...this.toMessages(history),
          user,
        ];
    const request = {
      path: this.path('/chat/completions'),
      method: 'POST' as const,
      headers: {
        'content-type': 'application/json',
        accept: 'text/event-stream, application/json',
        ...(this.openclaw ? { 'x-openclaw-session-key': `bridge-${session.id}` } : {}),
      },
      body: JSON.stringify({ model: session.profile, messages, stream: true }),
    };
    const parser = new SseParser();
    let streamed = false;
    let raw = '';
    let streamError = '';
    const reasoningOnly = { seen: false };
    const response = await this.http.stream(
      request,
      (chunk) => {
        if (raw.length < 4_000_000) raw += chunk;
        for (const event of parser.push(chunk)) {
          if (event.data === '[DONE]') continue;
          try {
            const parsed = JSON.parse(event.data) as { error?: { message?: string } | string };
            // Servers such as OpenClaw report failures inside a 200 stream.
            if (parsed.error)
              streamError =
                typeof parsed.error === 'string'
                  ? parsed.error
                  : (parsed.error.message ?? 'The agent reported an error.');
            const choice = (
              parsed as {
                choices?: {
                  delta?: { content?: unknown; reasoning_content?: unknown };
                  finish_reason?: string;
                }[];
                error?: { message?: string };
              }
            ).choices?.[0];
            const content = choice?.delta?.content;
            const piece =
              typeof content === 'string'
                ? content
                : Array.isArray(content)
                  ? content.map((p: { text?: string }) => p?.text ?? '').join('')
                  : '';
            if (piece) {
              streamed = true;
              context.delta(piece);
            } else if (choice?.delta?.reasoning_content) reasoningOnly.seen = true;
          } catch {
            // Ignore keep-alives and non-JSON comment payloads.
          }
        }
      },
      signal,
    );
    if (response.status < 200 || response.status >= 300)
      return { error: describeHttpFailure(response.status, response.body, this.hint()) };
    if (streamError) return { error: streamError.slice(0, 400) };
    if (!streamed && /json/i.test(response.contentType)) {
      // Some servers ignore `stream: true` and reply with one JSON document.
      const full = raw || response.body;
      try {
        const content = (JSON.parse(full) as { choices?: { message?: { content?: unknown } }[] })
          .choices?.[0]?.message?.content;
        if (typeof content === 'string') return { text: content };
      } catch {
        // fall through
      }
    }
    if (!streamed && reasoningOnly.seen)
      return { error: 'The model only produced reasoning and no answer. Try again.' };
    if (!streamed) return { error: 'The agent finished without an answer.' };
    return {};
  }
}
