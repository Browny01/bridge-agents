import type { Page } from '@playwright/test';

/**
 * Stands in for the Tauri host for the new platforms: `agent_fetch` serves an in-page copy of
 * Bridge Native's Agent Link owner API and the xAI and Meta model lists; `acp_spawn`/`acp_send` play a
 * Muse Code ACP agent using the shapes recorded from Muse Code 1.4.25.
 */
export async function installPlatformHost(page: Page) {
  await page.addInitScript(() => {
    type Args = {
      target?: { url: string; token: string | null; remember: boolean };
      request?: {
        path: string;
        method: string;
        body: string | null;
        stream: boolean;
        agent?: string;
        args?: string[];
        project?: string;
        command?: string | null;
      };
      events?: { onmessage(event: unknown): void };
      id?: number;
      text?: string;
    };
    const link = {
      token: '',
      linked: false,
      lastSeen: null as number | null,
      convos: [] as {
        id: string;
        platform: string;
        title: string;
        created: number;
        messages: {
          id: string;
          from: string;
          text: string;
          at: number;
          delivered_at: number | null;
        }[];
      }[],
      requests: [] as { path: string; method: string; token: string | null }[],
    };
    const modelRequests: { url: string; path: string; keyAccepted: boolean; remember: boolean }[] =
      [];
    const acp = {
      auth: 'ok',
      spawns: [] as unknown[],
      sent: [] as { method?: string; params?: unknown }[],
      channel: undefined as undefined | { onmessage(event: unknown): void },
    };
    let n = 0;
    const json = (status: number, body: unknown) => ({
      status,
      contentType: 'application/json',
      body: JSON.stringify(body),
    });
    function owner(path: string, method: string, body: Record<string, string>) {
      if (path === '/link/status')
        return json(200, {
          enabled: true,
          listen: '127.0.0.1:9151',
          path: '/mcp',
          platforms: [
            {
              id: 'grok-bot',
              name: 'Grok Bot',
              linked: link.linked,
              lastSeen: link.lastSeen,
              waiting: 0,
            },
            { id: 'openai-dots', name: 'OpenAI Dots', linked: false, lastSeen: null, waiting: 0 },
            { id: 'muse-app', name: 'Muse', linked: false, lastSeen: null, waiting: 0 },
          ],
        });
      if (path === '/link/platforms/grok-bot/token' && method === 'POST') {
        link.linked = true;
        return json(200, { token: 'bl_fixture_token' });
      }
      if (path === '/link/platforms/grok-bot/conversations')
        return json(
          200,
          link.convos.map((c) => ({
            id: c.id,
            title: c.title,
            created: c.created,
            updated: c.messages.at(-1)!.at,
            preview: c.messages.at(-1)!.text,
            waiting: c.messages.some((m) => m.from === 'user' && !m.delivered_at),
          })),
        );
      if (path === '/link/platforms/grok-bot/messages') {
        let c = link.convos.find((x) => x.id === body.conversation);
        if (!c)
          link.convos.push(
            (c = {
              id: `c${++n}`,
              platform: 'grok-bot',
              title: body.text!,
              created: Date.now(),
              messages: [],
            }),
          );
        c.messages.push({
          id: `m${++n}`,
          from: 'user',
          text: body.text!,
          at: Date.now(),
          delivered_at: null,
        });
        return json(200, { conversation_id: c.id, message_id: `m${n}` });
      }
      const convo = /^\/link\/conversations\/(.+)$/.exec(path);
      if (convo)
        return json(
          200,
          link.convos.find((c) => c.id === convo[1]),
        );
      return json(404, { error: 'not found' });
    }
    const line = (message: unknown) =>
      acp.channel?.onmessage({ kind: 'line', text: JSON.stringify(message) });
    function agent(text: string) {
      const m = JSON.parse(text) as {
        id?: number;
        method?: string;
        params?: Record<string, unknown>;
      };
      acp.sent.push(m);
      const reply = (result: unknown) => line({ id: m.id, jsonrpc: '2.0', result });
      switch (m.method) {
        case 'initialize':
          return reply({
            agentCapabilities: {
              loadSession: true,
              mcpCapabilities: { http: true, sse: false },
              promptCapabilities: { audio: false, embeddedContext: true, image: true },
              sessionCapabilities: { additionalDirectories: {}, list: {}, resume: {} },
            },
            agentInfo: { name: 'muse', version: '1.4.25' },
            authMethods: [
              {
                description: 'Sign in with a device code shown in your browser.',
                id: 'muse-login',
                name: 'Log in to Muse',
              },
            ],
            protocolVersion: 1,
          });
        case 'session/list':
          return reply({ sessions: [] });
        case 'session/new':
          if (acp.auth === 'required')
            return line({
              error: { code: -32000, message: 'log in to Muse before opening a session' },
              id: m.id,
              jsonrpc: '2.0',
            });
          return reply({
            sessionId: 'fixture-session',
            modes: { currentModeId: 'onRequest', availableModes: [] },
          });
        case 'session/prompt': {
          const prompt = (m.params?.prompt as { text?: string }[])[0]?.text ?? '';
          const sessionId = m.params?.sessionId;
          line({
            jsonrpc: '2.0',
            method: 'session/update',
            params: {
              sessionId,
              update: {
                sessionUpdate: 'tool_call',
                toolCallId: 't1',
                title: 'Read README.md',
                kind: 'read',
                status: 'completed',
              },
            },
          });
          line({
            jsonrpc: '2.0',
            method: 'session/update',
            params: {
              sessionId,
              update: {
                content: { text: `echo: ${prompt.split('\n')[0]}`, type: 'text' },
                messageId: 'x',
                sessionUpdate: 'agent_message_chunk',
              },
            },
          });
          return reply({ stopReason: 'end_turn' });
        }
      }
    }
    Object.assign(window, {
      isTauri: true,
      __platformFixture: { link, acp, modelRequests },
      __TAURI_INTERNALS__: {
        transformCallback: () => 0,
        async invoke(command: string, args: Args) {
          if (command === 'agent_fetch') {
            const { target, request } = args;
            const body = request!.body ? (JSON.parse(request!.body) as Record<string, string>) : {};
            let response;
            if (target!.url === 'http://127.0.0.1:9150') {
              link.requests.push({
                path: request!.path,
                method: request!.method,
                token: target!.token,
              });
              response =
                target!.token === 'pairing-token'
                  ? owner(request!.path, request!.method, body)
                  : json(401, { error: 'missing or wrong pairing token' });
            } else if (
              target!.url === 'https://api.x.ai' ||
              target!.url === 'https://api.meta.ai'
            ) {
              const grok = target!.url === 'https://api.x.ai';
              const model = grok ? 'grok-4.7' : 'muse-spark-1.3';
              const owner = grok ? 'xai' : 'meta';
              const keyAccepted = target!.token === `${owner}-fixture-key`;
              modelRequests.push({
                url: target!.url,
                path: request!.path,
                keyAccepted,
                remember: target!.remember,
              });
              if (!keyAccepted) return json(401, {});

              if (request!.path === '/v1/models')
                response = json(200, {
                  object: 'list',
                  data: [{ id: model, object: 'model', owned_by: owner }],
                });
              else if (request!.path === '/v1/chat/completions') {
                const chunk = {
                  choices: [
                    { delta: { content: grok ? 'Hello from Grok' : 'Hello from Muse Spark' } },
                  ],
                };
                args.events!.onmessage({
                  kind: 'head',
                  status: 200,
                  contentType: 'text/event-stream',
                });
                args.events!.onmessage({
                  kind: 'data',
                  text: `data: ${JSON.stringify(chunk)}\n\ndata: [DONE]\n\n`,
                });
                args.events!.onmessage({ kind: 'end' });
                return { status: 200, contentType: 'text/event-stream', body: '' };
              } else response = json(404, {});
            } else response = json(404, {});
            return response;
          }
          if (command === 'agent_cancel' || command === 'forget_agent_credential') return null;
          if (command === 'acp_spawn') {
            acp.spawns.push(args.request);
            acp.channel = args.events;
            return 1;
          }
          if (command === 'acp_send') {
            setTimeout(() => agent(args.text!), 0);
            return null;
          }
          if (command === 'acp_close') return null;
          if (command === 'system_notification') return 'granted';
          throw Error(`Unexpected fixture IPC: ${command}`);
        },
      },
    });
  });
}
