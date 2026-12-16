import type { AgentEvent, AgentMessage, Approval } from '@bridge/core';
export interface Conversation {
  messages: AgentMessage[];
  running: boolean;
  approvals: Approval[];
  error?: string;
  lastSeq?: number;
  epoch?: string;
}
export function applyEvent(state: Conversation, event: AgentEvent): Conversation {
  if (event.seq !== undefined && event.epoch === state.epoch && event.seq <= (state.lastSeq ?? -1))
    return state;
  const next = {
    ...state,
    ...(event.seq === undefined ? {} : { lastSeq: event.seq, epoch: event.epoch }),
  };
  const p = event.payload;
  const assistant = (text: string, append: boolean) => {
    const rows = [...next.messages];
    const last = rows.at(-1);
    if (last?.role === 'assistant' && last.id.startsWith('stream-'))
      rows[rows.length - 1] = { ...last, content: append ? last.content + text : text };
    else
      rows.push({
        id: `stream-${crypto.randomUUID()}`,
        role: 'assistant',
        content: text,
        at: Date.now(),
      });
    return rows;
  };
  switch (event.type) {
    case 'message.start':
      return {
        ...next,
        running: true,
        error: undefined,
        messages: next.messages.map((m) =>
          m.id.startsWith('stream-') ? { ...m, id: m.id.replace('stream-', 'sealed-') } : m,
        ),
      };
    case 'message.delta':
      return typeof p.text === 'string'
        ? { ...next, running: true, messages: assistant(p.text, true) }
        : next;
    case 'message.interim':
      return {
        ...next,
        messages: assistant(String(p.text ?? ''), false).map((m) =>
          m.id.startsWith('stream-') ? { ...m, id: m.id.replace('stream-', 'sealed-') } : m,
        ),
      };
    case 'message.complete': {
      const messages =
        typeof p.text === 'string' && p.text && !p.response_reused
          ? assistant(p.text, false)
          : next.messages;
      return {
        ...next,
        running: false,
        messages: messages.map((m) =>
          m.id.startsWith('stream-') ? { ...m, id: m.id.replace('stream-', 'sealed-') } : m,
        ),
        error: typeof p.error === 'string' ? p.error : undefined,
      };
    }
    case 'tool.start':
      return {
        ...next,
        messages: [
          ...next.messages,
          {
            id: `tool-${String(p.tool_id)}`,
            role: 'tool',
            content: String(p.preview ?? p.context ?? ''),
            tool: {
              id: String(p.tool_id),
              name: String(p.name),
              status: 'running',
              detail: String(p.args_text ?? JSON.stringify(p.args ?? {}, null, 2)),
            },
          },
        ],
      };
    case 'tool.complete':
      return {
        ...next,
        messages: next.messages.map((m) =>
          m.tool && m.tool.id === p.tool_id
            ? {
                ...m,
                content: String(p.summary ?? p.result_text ?? ''),
                tool: {
                  ...m.tool,
                  status: 'complete',
                  detail: String(p.result_text ?? JSON.stringify(p.result ?? '', null, 2)).slice(
                    0,
                    50000,
                  ),
                  ...(typeof p.undo_files === 'number' ? { undoFiles: p.undo_files } : {}),
                  ...(Array.isArray(p.images) ? { images: p.images as string[] } : {}),
                },
              }
            : m,
        ),
      };
    case 'approval.request': {
      const id = String(p.rpc_id ?? p.prompt_id ?? p.request_id);
      const a: Approval = {
        id,
        sessionId: event.sessionId ?? '',
        description: String(p.description ?? 'Permission requested'),
        command: typeof p.command === 'string' ? p.command : undefined,
        choices: Array.isArray(p.choices) ? (p.choices as string[]) : ['deny'],
        generation: event.generation,
        rpc: p.rpc_id !== undefined,
        ...(p.kind === 'send' || p.kind === 'approval' || p.kind === 'takeover'
          ? { kind: p.kind }
          : {}),
        ...(typeof p.effect === 'string' ? { effect: p.effect } : {}),
        ...(typeof p.reason === 'string' && p.reason ? { reason: p.reason } : {}),
        ...(typeof p.preview === 'string' && p.preview ? { preview: p.preview } : {}),
        ...(typeof p.expires === 'number' ? { expiresAt: p.expires } : {}),
      };
      return { ...next, approvals: [...next.approvals.filter((a) => a.id !== id), a] };
    }
    case 'approval.settled':
      return { ...next, approvals: next.approvals.filter((a) => a.id !== p.prompt_id) };
    case 'error':
      return { ...next, running: false, error: String(p.message ?? 'Agent error') };
    default:
      return next;
  }
}
