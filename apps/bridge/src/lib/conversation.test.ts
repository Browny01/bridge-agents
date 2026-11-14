import { expect, test } from 'vitest';
import { applyEvent, type Conversation } from './conversation';
const empty = (): Conversation => ({ messages: [], running: false, approvals: [] });
test('streams across turns without appending to the previous response', () => {
  let s = empty();
  for (const e of [
    { type: 'message.start', payload: {} },
    { type: 'message.delta', payload: { text: 'Hello' } },
    { type: 'message.complete', payload: { text: 'Hello' } },
    { type: 'message.start', payload: {} },
    { type: 'message.delta', payload: { text: 'World' } },
    { type: 'message.complete', payload: { text: 'World' } },
  ])
    s = applyEvent(s, e);
  expect(s.messages.map((m) => m.content)).toEqual(['Hello', 'World']);
  expect(s.running).toBe(false);
});
test('drops duplicate sequence numbers within a replay epoch', () => {
  const e = { type: 'message.delta', payload: { text: 'a' }, seq: 1, epoch: 'first' };
  const state = applyEvent(empty(), e);
  expect(applyEvent(state, e)).toBe(state);
  expect(applyEvent(state, { ...e, epoch: 'second' }).messages[0].content).toBe('aa');
});
test('reconciles tool execution and limits huge output', () => {
  let s = applyEvent(empty(), {
    type: 'tool.start',
    payload: { tool_id: 't', name: 'shell', args: { command: 'pwd' } },
  });
  s = applyEvent(s, {
    type: 'tool.complete',
    payload: { tool_id: 't', summary: 'Done', result_text: 'x'.repeat(60000) },
  });
  expect(s.messages[0].tool?.status).toBe('complete');
  expect(s.messages[0].tool?.detail.length).toBe(50000);
});
test('approval cards preserve exactly the backend choices', () => {
  const s = applyEvent(empty(), {
    type: 'approval.request',
    sessionId: 's',
    generation: 4,
    payload: { prompt_id: 'p', choices: ['deny', 'once'] },
  });
  expect(s.approvals[0]).toMatchObject({
    id: 'p',
    sessionId: 's',
    choices: ['deny', 'once'],
    generation: 4,
  });
});
