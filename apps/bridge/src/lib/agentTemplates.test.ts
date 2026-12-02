import { expect, test } from 'vitest';
import { agentId, agentTemplates, initials } from './agentTemplates';

test('agent ids come from names and never collide', () => {
  expect(agentId('Travel Planner', [])).toBe('travel-planner');
  expect(agentId('Café ☕ bot!', [])).toBe('cafe-bot');
  expect(agentId('🦊', [])).toBe('agent');
  expect(agentId('Research', ['research', 'research-2'])).toBe('research-3');
});

test('initials and templates', () => {
  expect(initials('Inbox Manager')).toBe('IM');
  expect(initials('writer')).toBe('WR');
  expect(new Set(agentTemplates.map((t) => t.id)).size).toBe(agentTemplates.length);
  expect(agentTemplates[0].id).toBe('blank');
});
