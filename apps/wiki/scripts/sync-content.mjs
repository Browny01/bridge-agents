// Builds .content/docs and public/images from the repository's ../../wiki folder.
// ../../wiki stays the single source of truth; nothing generated here is committed.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const appDir = path.resolve(here, '..');
export const wikiDir = path.resolve(appDir, '../../wiki');
const outDir = path.join(appDir, '.content/docs');
const imagesOut = path.join(appDir, 'public/images');

const walk = (dir) =>
  fs.readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = path.join(dir, e.name);
    return e.isDirectory() ? walk(p) : [p];
  });

const slugOf = (rel) => rel.replace(/\.md$/, '').replace(/(^|\/)README$/, '$1index').replace(/^\/?index$/, 'index');

function parseFrontmatter(text) {
  const m = /^---\n([\s\S]*?)\n---\n?/.exec(text);
  if (!m) return { data: {}, body: text };
  const data = {};
  for (const line of m[1].split('\n')) {
    const kv = /^([A-Za-z_-]+):\s*(.*)$/.exec(line);
    if (kv) data[kv[1]] = kv[2].replace(/^["']|["']$/g, '');
  }
  return { data, body: text.slice(m[0].length) };
}

// Split off the first H1 outside code fences.
function takeTitle(body) {
  let fenced = false;
  const lines = body.split('\n');
  for (let i = 0; i < lines.length; i++) {
    if (/^```/.test(lines[i])) fenced = !fenced;
    const h = !fenced && /^# (.+)$/.exec(lines[i]);
    if (h) {
      lines.splice(i, 1);
      return { title: h[1].trim(), body: lines.join('\n').replace(/^\n+/, '') };
    }
  }
  return { title: null, body };
}

export function sync() {
  fs.rmSync(path.join(appDir, '.content'), { recursive: true, force: true });
  fs.mkdirSync(outDir, { recursive: true });
  const files = walk(wikiDir).filter((f) => f.endsWith('.md'));
  const known = new Set(files.map((f) => path.relative(wikiDir, f)));
  const errors = [];

  for (const file of files) {
    const rel = path.relative(wikiDir, file);
    if (rel === 'SUMMARY.md') continue;
    const { data, body: raw } = parseFrontmatter(fs.readFileSync(file, 'utf8'));
    const { title: h1, body } = takeTitle(raw);
    const title = data.title || h1;
    if (!title) errors.push(`${rel}: no title (frontmatter title or first # heading)`);
    let out = body
      // relative links to wiki pages: x.md#a -> x.mdx#a, verifying the target exists
      .replace(/\]\((?!https?:|mailto:|#|\/)([^)\s]+?\.md)(#[^)\s]*)?\)/g, (all, href, hash = '') => {
        const target = path.normalize(path.join(path.dirname(rel), href));
        if (!known.has(target)) {
          errors.push(`${rel}: broken link ${href}`);
          return all;
        }
        return `](${href.replace(/README\.md$/, 'index.md').replace(/\.md$/, '.mdx')}${hash})`;
      })
      // relative image paths into wiki/images -> /images (copied to public/)
      .replace(/\]\((?:\.\.\/|\.\/)*images\/([^)\s]+)\)/g, '](/images/$1)');
    const description = data.description || '';
    const fm = ['---', `title: ${JSON.stringify(title ?? rel)}`];
    if (description) fm.push(`description: ${JSON.stringify(description)}`);
    fm.push('---', '');
    const dest = path.join(outDir, slugOf(rel) + '.mdx');
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    fs.writeFileSync(dest, fm.join('\n') + '\n' + out);
  }

  // Sidebar: SUMMARY.md groups -> root meta.json (separators + folder spreads) and per-folder meta.json.
  const summary = fs.readFileSync(path.join(wikiDir, 'SUMMARY.md'), 'utf8');
  const groups = [];
  let cur = { title: null, links: [] };
  for (const line of summary.split('\n')) {
    const h = /^## (.+)$/.exec(line);
    if (h) {
      groups.push(cur);
      cur = { title: h[1].trim(), links: [] };
    }
    const l = /^\* \[[^\]]+\]\(([^)]+)\)/.exec(line);
    if (l) {
      if (!known.has(l[1])) errors.push(`SUMMARY.md: missing page ${l[1]}`);
      cur.links.push(l[1]);
    }
  }
  groups.push(cur);
  const rootPages = [];
  const listed = new Set();
  for (const g of groups) {
    if (!g.links.length) continue;
    if (g.title) rootPages.push(`---${g.title}---`);
    const dirs = new Set(g.links.map((p) => path.dirname(p)));
    if (dirs.size === 1 && !dirs.has('.')) {
      const dir = [...dirs][0];
      fs.writeFileSync(
        path.join(outDir, dir, 'meta.json'),
        JSON.stringify({ title: g.title, pages: g.links.map((p) => path.basename(p, '.md')) }, null, 2),
      );
      rootPages.push(`...${dir}`);
    } else {
      for (const p of g.links) rootPages.push(slugOf(p));
    }
    g.links.forEach((p) => listed.add(p));
  }
  for (const rel of known) {
    if (rel !== 'SUMMARY.md' && !listed.has(rel)) errors.push(`${rel}: not listed in SUMMARY.md`);
  }
  fs.writeFileSync(path.join(outDir, 'meta.json'), JSON.stringify({ pages: rootPages }, null, 2));

  // Images
  const imgSrc = path.join(wikiDir, 'images');
  fs.rmSync(imagesOut, { recursive: true, force: true });
  if (fs.existsSync(imgSrc)) fs.cpSync(imgSrc, imagesOut, { recursive: true });

  if (errors.length) {
    console.error('wiki sync failed:\n  ' + errors.join('\n  '));
    return false;
  }
  console.log(`wiki sync: ${files.length - 1} pages`);
  return true;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  if (!sync()) process.exit(1);
}
