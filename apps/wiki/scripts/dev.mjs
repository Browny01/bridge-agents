// `npm run dev`: sync ../../wiki, keep it in sync while editing, and start Next.js.
import fs from 'node:fs';
import { spawn } from 'node:child_process';
import { sync, wikiDir } from './sync-content.mjs';

if (!sync()) process.exit(1);
let timer;
fs.watch(wikiDir, { recursive: true }, () => {
  clearTimeout(timer);
  timer = setTimeout(() => sync(), 150);
});
const next = spawn('npx', ['next', 'dev', ...process.argv.slice(2)], { stdio: 'inherit', shell: process.platform === 'win32' });
next.on('exit', (code) => process.exit(code ?? 0));
