import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { platforms } from '@bridge/agents';
import { fallbackPlatforms, platformLogos } from './platformLogos';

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

  it('bundle self-contained SVGs: no scripts, remote references or embedded rasters', () => {
    for (const file of files) {
      const svg = readFileSync(`${dir}${file}`, 'utf8');
      expect(svg, file).toMatch(/^(<\?xml[^>]*>\s*)?<svg[\s>]/);
      expect(svg, file).not.toMatch(/<script|<image|<foreignObject|href="https?:/i);
    }
  });
});
