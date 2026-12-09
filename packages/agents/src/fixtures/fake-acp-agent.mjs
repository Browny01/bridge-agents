// A scripted ACP v1 agent for contract tests. Shapes are recorded from Muse Code 1.4.25
// (`muse acp`, December 2026): initialize, the unauthenticated session/new error, session/new,
// session/list, agent_message_chunk and usage_update. Tool calls, plans and permission requests
// follow agentclientprotocol.com (protocol v1). The prompt text selects a script.
//   FAKE_ACP_AUTH=required  session/new and session/load answer auth_required like `muse acp`.
//   FAKE_ACP_VERSION=2      initialize reports another protocol version.
import process from 'node:process';
import { randomUUID } from 'node:crypto';
import { setTimeout } from 'node:timers';

const sessions = new Map([
  [
    'seeded-session',
    {
      cwd: '',
      history: [
        ['user_message_chunk', 'What changed?'],
        ['agent_message_chunk', 'Two files changed.'],
      ],
    },
  ],
]);
let nextId = 1000;
const waits = new Map();
const cancels = new Map();
const send = (message) => process.stdout.write(JSON.stringify(message) + '\n');
const update = (sessionId, update) =>
  send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update } });
const chunk = (sessionId, text) =>
  update(sessionId, {
    content: { text, type: 'text' },
    messageId: 'm-1',
    sessionUpdate: 'agent_message_chunk',
  });
const ask = (method, params) =>
  new Promise((resolve) => {
    const id = nextId++;
    waits.set(id, resolve);
    send({ jsonrpc: '2.0', id, method, params });
  });
const authRequired = (id) =>
  send({
    error: { code: -32000, message: 'log in to Muse before opening a session' },
    id,
    jsonrpc: '2.0',
  });

async function prompt(id, { sessionId, prompt }) {
  const text = prompt
    .map((b) => b.text ?? (b.type === 'resource' ? `[${b.resource.uri}]` : `[${b.type}]`))
    .join(' ');
  sessions.get(sessionId)?.history.push(['user_message_chunk', text]);
  update(sessionId, {
    availableCommands: [{ description: "Compact the conversation's context", name: 'compact' }],
    sessionUpdate: 'available_commands_update',
  });
  const done = (stopReason) => send({ id, jsonrpc: '2.0', result: { stopReason } });
  if (text.startsWith('tool')) {
    update(sessionId, {
      sessionUpdate: 'plan',
      entries: [
        { content: 'Read notes', priority: 'high', status: 'completed' },
        { content: 'Edit notes', priority: 'medium', status: 'pending' },
      ],
    });
    update(sessionId, {
      sessionUpdate: 'tool_call',
      toolCallId: 'call-1',
      title: 'Edit notes.md',
      kind: 'edit',
      status: 'pending',
      locations: [{ path: '/project/notes.md', line: 3 }],
      rawInput: { path: 'notes.md' },
    });
    update(sessionId, {
      sessionUpdate: 'tool_call_update',
      toolCallId: 'call-1',
      status: 'in_progress',
    });
    update(sessionId, {
      sessionUpdate: 'tool_call_update',
      toolCallId: 'call-1',
      status: 'completed',
      content: [
        { type: 'diff', path: '/project/notes.md', oldText: 'a', newText: 'b' },
        { type: 'content', content: { type: 'text', text: 'Saved notes.md' } },
      ],
    });
    update(sessionId, {
      sessionUpdate: 'plan',
      entries: [
        { content: 'Read notes', priority: 'high', status: 'completed' },
        { content: 'Edit notes', priority: 'medium', status: 'completed' },
      ],
    });
    chunk(sessionId, 'Edited the notes.');
    return done('end_turn');
  }
  if (text.startsWith('permission')) {
    update(sessionId, {
      sessionUpdate: 'tool_call',
      toolCallId: 'call-2',
      title: 'Run npm test',
      kind: 'execute',
      status: 'pending',
      rawInput: { command: 'npm test' },
    });
    const answer = await ask('session/request_permission', {
      sessionId,
      toolCall: { toolCallId: 'call-2' },
      options: [
        { optionId: 'opt-once', name: 'Allow once', kind: 'allow_once' },
        { optionId: 'opt-always', name: 'Allow always', kind: 'allow_always' },
        { optionId: 'opt-reject', name: 'Reject', kind: 'reject_once' },
      ],
    });
    if (answer.outcome?.outcome === 'cancelled') return done('cancelled');
    chunk(sessionId, `permission: ${answer.outcome.optionId}`);
    return done('end_turn');
  }
  if (text === 'late permission') {
    chunk(sessionId, 'Working');
    await new Promise((resolve) => cancels.set(sessionId, resolve));
    await ask('session/request_permission', {
      sessionId,
      toolCall: { toolCallId: 'late' },
      options: [{ optionId: 'once', name: 'Allow once', kind: 'allow_once' }],
    });
    return done('cancelled');
  }
  if (text.startsWith('slow')) {
    chunk(sessionId, 'Working');
    await new Promise((resolve) => cancels.set(sessionId, resolve));
    return done('cancelled');
  }
  if (text.startsWith('crash')) {
    chunk(sessionId, 'About to');
    process.stderr.write('panic: fake crash in the agent\n');
    setTimeout(() => process.exit(3), 5);
    return;
  }
  if (text.startsWith('refuse')) return done('refusal');
  const reply = `echo: ${text}`;
  chunk(sessionId, reply.slice(0, 5));
  chunk(sessionId, reply.slice(5));
  sessions.get(sessionId)?.history.push(['agent_message_chunk', reply]);
  update(sessionId, {
    _meta: { 'dev.muse': { contextSizeUnknown: true } },
    sessionUpdate: 'usage_update',
    size: 0,
    used: 0,
  });
  return done('end_turn');
}

function handle(message) {
  const { id, method, params } = message;
  if (!method) {
    waits.get(id)?.(message.result ?? {});
    waits.delete(id);
    return;
  }
  switch (method) {
    case 'initialize':
      return send({
        id,
        jsonrpc: '2.0',
        result: {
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
          protocolVersion: Number(process.env.FAKE_ACP_VERSION ?? 1),
        },
      });
    case 'session/new': {
      if (process.env.FAKE_ACP_AUTH === 'required') return authRequired(id);
      const sessionId = randomUUID();
      sessions.set(sessionId, { cwd: params.cwd, history: [] });
      return send({
        id,
        jsonrpc: '2.0',
        result: {
          modes: {
            availableModes: [
              {
                description: 'Ask for approval only when the action requires it',
                id: 'onRequest',
                name: 'Ask on request',
              },
            ],
            currentModeId: 'onRequest',
          },
          sessionId,
        },
      });
    }
    case 'session/load': {
      if (process.env.FAKE_ACP_AUTH === 'required') return authRequired(id);
      const s = sessions.get(params.sessionId);
      if (!s)
        return send({ id, jsonrpc: '2.0', error: { code: -32002, message: 'Resource not found' } });
      for (const [kind, text] of s.history)
        update(params.sessionId, { sessionUpdate: kind, content: { type: 'text', text } });
      return send({ id, jsonrpc: '2.0', result: {} });
    }
    case 'session/list':
      return send({
        id,
        jsonrpc: '2.0',
        result: {
          sessions: [...sessions].map(([sessionId, s]) => ({
            cwd: s.cwd || params.cwd,
            sessionId,
            updatedAt: '2026-12-09T02:31:13.966382Z',
            ...(sessionId === 'seeded-session' ? { title: 'Seeded review' } : {}),
          })),
        },
      });
    case 'session/prompt':
      return void prompt(id, params);
    case 'session/cancel':
      cancels.get(params.sessionId)?.();
      return;
    default:
      if (id !== undefined)
        send({
          id,
          jsonrpc: '2.0',
          error: { code: -32601, message: `Method not found: ${method}` },
        });
  }
}

let buffer = '';
process.stdin.setEncoding('utf8');
process.stdin.on('data', (data) => {
  buffer += data;
  let i;
  while ((i = buffer.indexOf('\n')) >= 0) {
    const line = buffer.slice(0, i);
    buffer = buffer.slice(i + 1);
    if (line.trim()) handle(JSON.parse(line));
  }
});
process.stdin.on('end', () => process.exit(0));
