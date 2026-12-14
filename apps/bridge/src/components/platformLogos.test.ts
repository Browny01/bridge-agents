import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { platformFor, platforms } from '@bridge/agents';
import {
  fallbackPlatforms,
  logoPlatform,
  platformLogos,
  savedConnectionLabel,
} from './platformLogos';

const dir = fileURLToPath(new URL('../../public/platforms/', import.meta.url));
const files = readdirSync(dir).filter((f) => f.endsWith('.svg'));
const attribution = readFileSync(`${dir}ATTRIBUTION.md`, 'utf8');

describe('platform logos', () => {
  it('give every platform a mark or a recorded fallback (Bridge Native uses the app icon)', () => {
    const fallback: readonly string[] = fallbackPlatforms;
    for (const p of platforms) {
      if (p.id === 'bridge-native') continue;
      const has = !!platformLogos[p.id]?.length;
      expect(has !== fallback.includes(p.id), `${p.id}: exactly one of logo or fallback`).toBe(
        true,
      );
    }
  });

  it('only reference bundled files, each listed in ATTRIBUTION.md', () => {
    const used = new Set(Object.values(platformLogos).flatMap((m) => m.map((x) => x.file)));
    for (const file of used) {
      expect(files, file).toContain(file);
      expect(attribution, `${file} attributed`).toContain(`\`${file}\``);
    }
    expect(
      files.filter((f) => !used.has(f)),
      'unused logo files',
    ).toEqual([]);
  });

  it('bundle self-contained SVGs: no scripts, handlers, remote or embedded content', () => {
    for (const file of files) {
      const svg = readFileSync(`${dir}${file}`, 'utf8');
      expect(svg, file).toMatch(/^(<\?xml[^>]*>\s*)?<svg[\s>]/);
      // Elements that run code, pull in other documents or carry raster images, namespaced or not.
      expect(svg, file).not.toMatch(/<([\w-]+:)?(script|image|foreignObject|iframe|use)[\s>/]/i);
      // Editor metadata (Illustrator XMP can embed a JPEG thumbnail).
      expect(svg, file).not.toMatch(/<([\w-]+:)?metadata[\s>]|xpacket|xmpGImg|xmlns:x=/i);
      // Event handlers, data: URLs, base64 payloads, external url()/@import references.
      expect(svg, file).not.toMatch(/\son[a-z]+\s*=/i);
      expect(svg, file).not.toMatch(/data:|;base64|@import/i);
      // Raw base64 JPEG/PNG/GIF/WebP bytes, wherever they hide.
      expect(svg, file).not.toMatch(/\/9j\/4|iVBORw0KGgo|R0lGOD|UklGR/);
      for (const [, ref] of svg.matchAll(/url\(\s*['"]?([^'")\s]+)/gi))
        expect(ref, `${file} url()`).toMatch(/^#/);
      for (const [, ref] of svg.matchAll(/href\s*=\s*["']([^"']*)["']/gi))
        expect(ref, `${file} href`).toMatch(/^#/);
    }
  });
});

describe('saved connection logos', () => {
  it.each([
    // Explicit platform ids resolve strictly, and only for the provider that platform uses.
    [{ provider: 'openai', platform: 'ollama' }, 'ollama'],
    [{ provider: 'openai', platform: 'xai' }, 'xai'],
    [{ provider: 'link', platform: 'openai-dots' }, 'openai-dots'],
    [{ provider: 'acp', platform: 'muse-code' }, 'muse-code'],
    [{ provider: 'a2a', platform: 'a2a' }, 'a2a'],
    [{ provider: 'openai', platform: 'openai-compatible' }, 'openai-compatible'],
    [{ provider: 'openai', platform: 'muse-code' }, undefined],
    [{ provider: 'openai', platform: 'retired-platform' }, undefined],
    [{ provider: 'link', platform: 'some-new-bot' }, undefined],
    [{ provider: 'acp', platform: 'claude-code' }, undefined],
    // Without an id only providers that serve a single platform get a logo.
    [{ provider: 'native' }, 'bridge-native'],
    [{ provider: 'hermes' }, 'hermes'],
    [{ provider: 'a2a' }, 'a2a'],
    [{ provider: 'openai' }, undefined],
    [{ provider: 'link' }, undefined],
    [{ provider: 'acp' }, undefined],
  ] as const)('%o → %s', (config, expected) => {
    expect(logoPlatform(config)).toBe(expected);
  });
});

describe('saved connection labels', () => {
  it('keep every connectable platform its own name', () => {
    for (const p of platforms.filter((x) => x.provider))
      expect(savedConnectionLabel({ provider: p.provider!, platform: p.id })).toBe(p.name);
  });

  it('keep the names legacy Hermes, Bridge Native and A2A connections had', () => {
    for (const provider of ['hermes', 'native', 'a2a'] as const)
      expect(savedConnectionLabel({ provider })).toBe(platformFor({ provider })?.name);
  });

  it.each([
    [{ provider: 'openai' }, 'OpenAI-compatible API'],
    [{ provider: 'openai', platform: 'gone' }, 'OpenAI-compatible API'],
    [{ provider: 'openai', platform: 'muse-code' }, 'OpenAI-compatible API'],
    [{ provider: 'link' }, 'Agent Link'],
    [{ provider: 'link', platform: 'new-bot' }, 'Agent Link'],
    [{ provider: 'acp' }, 'ACP agent'],
    [{ provider: 'acp', platform: 'other-cli' }, 'ACP agent'],
    [{ provider: 'a2a', platform: 'muse-code' }, 'A2A agent'],
  ] as const)('give an uncertain %o the generic name %s', (config, expected) => {
    expect(savedConnectionLabel(config)).toBe(expected);
  });
});
