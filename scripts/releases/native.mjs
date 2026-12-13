// Reproducible Bridge Native (`bridge`) release builds. Nothing here publishes anything.
//
//   node scripts/releases/native.mjs version
//       Prints the version in native/Cargo.toml (and checks a native-v* tag against it in CI).
//   node scripts/releases/native.mjs build <rust-target>
//       cargo build --release --locked with the settings that make the binary reproducible.
//   node scripts/releases/native.mjs package <rust-target> <binary> <out-dir>
//       Writes bridge-native-<version>-<target>.tar.gz (fixed order, times, owners and gzip header)
//       and its .sha256 file.
//   node scripts/releases/native.mjs checksums <out-dir>
//       Writes SHA256SUMS for every archive in <out-dir>.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import zlib from 'node:zlib';
import { Buffer } from 'node:buffer';
import console from 'node:console';
import { execFileSync } from 'node:child_process';
import { env, argv, exit } from 'node:process';
import { fileURLToPath, URL } from 'node:url';

const root = fileURLToPath(new URL('../..', import.meta.url));
const manifest = path.join(root, 'native/Cargo.toml');
const targets = new Set([
  'x86_64-unknown-linux-gnu',
  'aarch64-unknown-linux-gnu',
  'aarch64-apple-darwin',
  'x86_64-apple-darwin',
]);

export function version() {
  const text = fs.readFileSync(manifest, 'utf8');
  const v = /^\s*version\s*=\s*"([^"]+)"/m.exec(text)?.[1];
  if (!v || !/^\d+\.\d+\.\d+$/.test(v)) throw new Error('native/Cargo.toml has no x.y.z version');
  // A tag push must name the version being built.
  if (env.GITHUB_REF_TYPE === 'tag' && env.GITHUB_REF_NAME !== `native-v${v}`)
    throw new Error(`Tag ${env.GITHUB_REF_NAME} does not match native/Cargo.toml (${v})`);
  return v;
}

/** The commit time, so every build of one commit embeds the same timestamp. */
function sourceDateEpoch(base = env) {
  if (base.SOURCE_DATE_EPOCH) return base.SOURCE_DATE_EPOCH;
  return execFileSync('git', ['log', '-1', '--format=%ct'], { cwd: root, encoding: 'utf8' }).trim();
}

/** Environment for a reproducible cargo build: no local paths or build times in the binary. */
export function buildEnv(base = env) {
  const home = base.CARGO_HOME || path.join(base.HOME || '', '.cargo');
  const remaps = [
    `--remap-path-prefix=${root}=/build`,
    `--remap-path-prefix=${home}=/cargo`,
    ...(base.HOME ? [`--remap-path-prefix=${base.HOME}=/home`] : []),
  ];
  const cmaps = [`-ffile-prefix-map=${root}=/build`, `-ffile-prefix-map=${home}=/cargo`];
  // QuickJS compiles generated sources from Cargo's output directory.
  if (base.CARGO_TARGET_DIR)
    cmaps.push(`-ffile-prefix-map=${path.resolve(base.CARGO_TARGET_DIR)}=/target`);
  return {
    ...base,
    SOURCE_DATE_EPOCH: sourceDateEpoch(base),
    CARGO_INCREMENTAL: '0',
    RUSTFLAGS: [base.RUSTFLAGS, ...remaps].filter(Boolean).join(' '),
    CFLAGS: [base.CFLAGS, ...cmaps].filter(Boolean).join(' '),
    CXXFLAGS: [base.CXXFLAGS, ...cmaps].filter(Boolean).join(' '),
    TZ: 'UTC',
    LC_ALL: 'C',
  };
}

function header(name, size, mode, mtime, type = '0') {
  const h = Buffer.alloc(512);
  const put = (text, at, len) => h.write(text, at, len, 'ascii');
  const octal = (n, len) => n.toString(8).padStart(len - 1, '0') + '\0';
  if (Buffer.byteLength(name) > 100) throw new Error(`Path too long for tar: ${name}`);
  put(name, 0, 100);
  put(octal(mode, 8), 100, 8);
  put(octal(0, 8), 108, 8); // uid
  put(octal(0, 8), 116, 8); // gid
  put(octal(size, 12), 124, 12);
  put(octal(mtime, 12), 136, 12);
  put('        ', 148, 8);
  put(type, 156, 1);
  put('ustar\0', 257, 6);
  put('00', 263, 2);
  put('root', 265, 32);
  put('root', 297, 32);
  let sum = 0;
  for (const b of h) sum += b;
  put(sum.toString(8).padStart(6, '0') + '\0 ', 148, 8);
  return h;
}

/**
 * A gzipped ustar archive whose bytes depend only on the file contents and `mtime`: entries in
 * the given order, owner root, fixed modes, and a gzip header with no time or OS.
 */
export function deterministicTarGz(entries, mtime) {
  const parts = [];
  for (const e of entries) {
    if (e.dir) {
      parts.push(header(`${e.name.replace(/\/$/, '')}/`, 0, 0o755, mtime, '5'));
      continue;
    }
    parts.push(header(e.name, e.data.length, e.mode ?? 0o644, mtime));
    parts.push(e.data);
    const pad = (512 - (e.data.length % 512)) % 512;
    if (pad) parts.push(Buffer.alloc(pad));
  }
  parts.push(Buffer.alloc(1024));
  const gz = zlib.gzipSync(Buffer.concat(parts), { level: 9 });
  gz.writeUInt32LE(0, 4); // no modification time
  gz[9] = 255; // "unknown" OS, the same on every platform
  return gz;
}

export function packageBinary(target, binary, outDir, { mtime } = {}) {
  if (!targets.has(target)) throw new Error(`Unsupported target ${target}`);
  const v = version();
  const name = `bridge-native-${v}-${target}`;
  const time = Number(mtime ?? sourceDateEpoch());
  const read = (p) => fs.readFileSync(path.join(root, p));
  const archive = deterministicTarGz(
    [
      { name, dir: true },
      { name: `${name}/bridge`, data: fs.readFileSync(binary), mode: 0o755 },
      { name: `${name}/LICENSE`, data: read('LICENSE') },
      { name: `${name}/README.md`, data: read('native/README.md') },
      { name: `${name}/THIRD_PARTY_NOTICES.md`, data: read('THIRD_PARTY_NOTICES.md') },
    ],
    time,
  );
  fs.mkdirSync(outDir, { recursive: true });
  const file = path.join(outDir, `${name}.tar.gz`);
  fs.writeFileSync(file, archive);
  const sum = crypto.createHash('sha256').update(archive).digest('hex');
  fs.writeFileSync(`${file}.sha256`, `${sum}  ${path.basename(file)}\n`);
  return { file, sha256: sum };
}

export function checksums(dir) {
  const lines = fs
    .readdirSync(dir)
    .filter((f) => f.endsWith('.tar.gz'))
    .sort()
    .map((f) => {
      const sum = crypto
        .createHash('sha256')
        .update(fs.readFileSync(path.join(dir, f)))
        .digest('hex');
      return `${sum}  ${f}`;
    });
  if (!lines.length) throw new Error(`No archives in ${dir}`);
  fs.writeFileSync(path.join(dir, 'SHA256SUMS'), lines.join('\n') + '\n');
  return lines;
}

if (argv[1] && fileURLToPath(import.meta.url) === path.resolve(argv[1])) {
  const [action, ...args] = argv.slice(2);
  try {
    if (action === 'version') console.log(version());
    else if (action === 'build' || action === 'sidecar') {
      const [target] = args;
      if (!targets.has(target) || (action === 'sidecar' && target === 'aarch64-unknown-linux-gnu'))
        throw new Error(`Unsupported target ${target}`);
      execFileSync(
        'cargo',
        [
          'build',
          '--release',
          '--locked',
          '--manifest-path',
          manifest,
          '--bin',
          'bridge',
          '--target',
          target,
        ],
        { env: buildEnv(), stdio: 'inherit' },
      );
      if (action === 'sidecar') {
        const dir = path.join(root, 'apps/bridge/src-tauri/binaries');
        const out = path.join(dir, `bridge-runtime-${target}`);
        const build = env.CARGO_TARGET_DIR || path.join(root, 'native/target');
        fs.mkdirSync(dir, { recursive: true });
        fs.copyFileSync(path.join(build, target, 'release/bridge'), out);
        fs.chmodSync(out, 0o755);
      }
    } else if (action === 'package') {
      const [target, binary, outDir] = args;
      const { file, sha256 } = packageBinary(target, binary, outDir);
      console.log(`${sha256}  ${file}`);
    } else if (action === 'checksums') console.log(checksums(args[0]).join('\n'));
    else
      throw new Error(
        'Use version, sidecar <target>, build <target>, package <target> <binary> <out-dir>, or checksums <dir>',
      );
  } catch (e) {
    console.error(String(e.message ?? e));
    exit(1);
  }
}
