// Fails if any internal link, image or script in ./out points at a file that does not exist.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const out = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../out');
if (!fs.existsSync(out)) {
  console.error('out/ not found: run `npm run build` first');
  process.exit(1);
}
const walk = (d) =>
  fs.readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(path.join(d, e.name)) : [path.join(d, e.name)]));
const exists = (p) => {
  const clean = decodeURI(p.split('#')[0].split('?')[0]).replace(/\/$/, '');
  if (clean === '') return fs.existsSync(path.join(out, 'index.html'));
  return ['', '.html', '/index.html'].some((s) => {
    const f = path.join(out, clean + s);
    return fs.existsSync(f) && fs.statSync(f).isFile();
  });
};
const bad = [];
let pages = 0;
let links = 0;
for (const file of walk(out).filter((f) => f.endsWith('.html'))) {
  pages++;
  const html = fs.readFileSync(file, 'utf8');
  const ids = new Set([...html.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]));
  for (const m of html.matchAll(/(?:href|src)="([^"]+)"/g)) {
    const u = m[1];
    if (/^(https?:|mailto:|data:|\/\/)/.test(u)) continue;
    links++;
    if (u.startsWith('#')) {
      if (u.length > 1 && !ids.has(decodeURIComponent(u.slice(1)))) bad.push(`${path.relative(out, file)}: missing anchor ${u}`);
      continue;
    }
    if (!u.startsWith('/')) continue;
    if (!exists(u)) bad.push(`${path.relative(out, file)}: ${u}`);
  }
}
if (bad.length) {
  console.error(`${bad.length} broken link(s):\n  ` + [...new Set(bad)].join('\n  '));
  process.exit(1);
}
console.log(`link check ok: ${pages} pages, ${links} references`);
