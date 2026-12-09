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

/**
 * Opt-in check against the real Muse Code ACP server (no paid model calls):
 *   BRIDGE_LIVE_MUSE=1 npx vitest run live
 * The prompt runs with `muse acp --provider echo`, Muse Code's built-in echo provider, in a
 * temporary folder. The auth check uses the default provider and only opens a session: it passes
 * when signed in, and when signed out it must report the `muse login` instruction.
 */
describe.skipIf(!process.env.BRIDGE_LIVE_MUSE)('live Muse Code (ACP)', () => {
  async function provider(args: string[]) {
    const { mkdtempSync } = await import('node:fs');
    const { tmpdir } = await import('node:os');
    const { join } = await import('node:path');
    const { AcpProvider } = await import('./acp');
    const { nodeAcpTransport } = await import('./acp-node');
    const cwd = mkdtempSync(join(tmpdir(), 'bridge-muse-'));
    return new AcpProvider(
      async () => nodeAcpTransport('muse', ['acp', ...args], { cwd }).transport,
      { agentId: 'muse-code', name: 'Muse Code', cwd, loginHint: 'Run `muse login` in a terminal' },
    );
  }
  it('initializes, opens a session and streams an echo turn', async () => {
    const p = await provider(['--provider', 'echo']);
    await p.connect();
    expect(p.info?.protocolVersion).toBe(1);
    const session = await p.create('muse-code');
    const done = collect(p, session.id);
    await p.submit(session.id, 'muse-code', 'bridge live check');
    const complete = (await done).at(-1)!;
    expect(complete.payload.text).toBe('echo: bridge live check');
    expect((await p.sessions('muse-code')).some((s) => s.id === session.id)).toBe(true);
    p.disconnect();
  }, 60_000);
  it('reports sign-in state honestly', async () => {
    const p = await provider([]);
    await p.connect();
    try {
      await p.create('muse-code');
      expect(p.auth).toBe('ok');
    } catch (e) {
      expect(String(e)).toMatch(/muse login/);
      expect(p.auth).toBe('required');
    }
    p.disconnect();
  }, 60_000);
});
