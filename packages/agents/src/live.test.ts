import { describe, expect, it } from 'vitest';
import { fetchHttp } from './http';
import { OpenAIProvider } from './openai';
import { collect } from './testing';

/**
 * Opt-in contract check against a real OpenClaw gateway:
 *   BRIDGE_LIVE_OPENCLAW=http://127.0.0.1:18999 BRIDGE_LIVE_OPENCLAW_TOKEN=... npx vitest run live
 * Start a throwaway gateway with its own OPENCLAW_CONFIG_PATH/OPENCLAW_STATE_DIR and
 * gateway.http.endpoints.chatCompletions.enabled=true. Chat turns may fail without model credentials;
 * the test only requires that Bridge lists agents and returns a completed turn (answer or error).
 */
const origin = process.env.BRIDGE_LIVE_OPENCLAW;
describe.skipIf(!origin)('live OpenClaw gateway', () => {
  it('lists agents and completes a turn', async () => {
    const provider = new OpenAIProvider(
      fetchHttp(origin!, process.env.BRIDGE_LIVE_OPENCLAW_TOKEN),
      { platform: 'openclaw' },
    );
    await provider.connect();
    const bots = await provider.profiles();
    expect(bots.length).toBeGreaterThan(0);
    const session = await provider.create(bots[0]!.id);
    const done = collect(provider, session.id);
    await provider.submit(session.id, bots[0]!.id, 'Reply with the single word: pong');
    const events = await done;
    const complete = events.at(-1)!;
    expect(complete.type).toBe('message.complete');
    console.log('live OpenClaw turn:', JSON.stringify(complete.payload).slice(0, 300));
  }, 120_000);
  it('rejects a wrong token', async () => {
    const provider = new OpenAIProvider(fetchHttp(origin!, 'wrong'), { platform: 'openclaw' });
    await expect(provider.connect()).rejects.toThrow(/refused/);
  });
});
