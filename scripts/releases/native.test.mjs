import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { Buffer } from 'node:buffer';
import process from 'node:process';
import { spawnSync, execFileSync } from 'node:child_process';
import { fileURLToPath, URL } from 'node:url';
import { buildEnv, checksums, deterministicTarGz, packageBinary, version } from './native.mjs';

const root = fileURLToPath(new URL('../..', import.meta.url));
const script = path.join(root, 'scripts/releases/native.mjs');
const tmp = () => fs.mkdtempSync(path.join(os.tmpdir(), 'bridge-native-release-'));

test('the version comes from native/Cargo.toml and must match a native-v tag', () => {
  const v = version();
  assert.match(v, /^\d+\.\d+\.\d+$/);
  const run = (env) =>
    spawnSync(process.execPath, [script, 'version'], {
      env: { ...process.env, ...env },
      encoding: 'utf8',
    });
  assert.equal(run({ GITHUB_REF_TYPE: 'tag', GITHUB_REF_NAME: `native-v${v}` }).stdout.trim(), v);
  const wrong = run({ GITHUB_REF_TYPE: 'tag', GITHUB_REF_NAME: 'native-v99.0.0' });
  assert.equal(wrong.status, 1);
  assert.match(wrong.stderr, /does not match/);
});

test('archives are byte-for-byte identical for the same inputs, whatever the clock', () => {
  const entries = [
    { name: 'pkg', dir: true },
    { name: 'pkg/bridge', data: Buffer.from('binary'), mode: 0o755 },
  ];
  const a = deterministicTarGz(entries, 1_700_000_000);
  const b = deterministicTarGz(entries, 1_700_000_000);
  assert.deepEqual(a, b);
  assert.equal(a.readUInt32LE(4), 0, 'no gzip time');
  assert.equal(a[9], 255, 'no gzip OS');
  assert.notDeepEqual(deterministicTarGz(entries, 1_700_000_001), a);
});

test('the package is a tar that system tar reads, with an executable bridge', () => {
  const dir = tmp();
  const bin = path.join(dir, 'bridge');
  fs.writeFileSync(bin, '#!/bin/sh\necho bridge\n');
  const out = path.join(dir, 'out');
  const first = packageBinary('x86_64-unknown-linux-gnu', bin, out, { mtime: 1_700_000_000 });
  const again = packageBinary('x86_64-unknown-linux-gnu', bin, path.join(dir, 'again'), {
    mtime: 1_700_000_000,
  });
  assert.equal(first.sha256, again.sha256, 'reproducible');
  const name = path.basename(first.file, '.tar.gz');
  assert.match(name, /^bridge-native-\d+\.\d+\.\d+-x86_64-unknown-linux-gnu$/);
  assert.equal(
    fs.readFileSync(`${first.file}.sha256`, 'utf8'),
    `${first.sha256}  ${name}.tar.gz\n`,
  );
  const listing = execFileSync('tar', ['-tvzf', first.file], { encoding: 'utf8' });
  assert.match(listing, new RegExp(`^-rwxr-xr-x .*${name}/bridge$`, 'm'));
  for (const f of ['LICENSE', 'README.md', 'THIRD_PARTY_NOTICES.md'])
    assert.match(listing, new RegExp(`${name}/${f}$`, 'm'));
  const tar = zlib.gunzipSync(fs.readFileSync(first.file));
  assert.equal(tar.subarray(257, 262).toString(), 'ustar');
  const sums = checksums(out);
  assert.deepEqual(sums, [`${first.sha256}  ${name}.tar.gz`]);
  assert.throws(() => packageBinary('x86_64-pc-windows-msvc', bin, out), /Unsupported target/);
});

test('reproducible build settings strip local paths and pin time', () => {
  const env = buildEnv({ HOME: '/home/someone', SOURCE_DATE_EPOCH: '1700000000' });
  assert.equal(env.SOURCE_DATE_EPOCH, '1700000000');
  assert.equal(env.CARGO_INCREMENTAL, '0');
  assert.match(env.RUSTFLAGS, /--remap-path-prefix=\/home\/someone\/\.cargo=\/cargo/);
  assert.match(env.RUSTFLAGS, new RegExp(`--remap-path-prefix=${root.replace(/\/$/, '')}`));
  assert.match(env.CFLAGS, /-ffile-prefix-map=/);
});

test('native compiler flags remap generated sources in a custom target directory', () => {
  const target = path.join(root, 'target', 'custom');
  const env = buildEnv({ CARGO_TARGET_DIR: target, SOURCE_DATE_EPOCH: '1700000000' });
  const mapping = `-ffile-prefix-map=${target}=/target`;
  assert.ok(env.CFLAGS.endsWith(mapping));
  assert.ok(env.CXXFLAGS.endsWith(mapping));
});

test('desktop staging rejects unsupported targets and missing output independently of desktop tags', () => {
  const dir = tmp();
  fs.writeFileSync(path.join(dir, 'cargo'), '#!/bin/sh\nexit 0\n', { mode: 0o755 });
  const run = (target) =>
    spawnSync(process.execPath, [script, 'sidecar', target], {
      encoding: 'utf8',
      env: {
        ...process.env,
        PATH: dir,
        SOURCE_DATE_EPOCH: '1',
        CARGO_TARGET_DIR: dir,
        GITHUB_REF_TYPE: 'tag',
        GITHUB_REF_NAME: 'v0.3.1',
      },
    });
  assert.match(run('aarch64-unknown-linux-gnu').stderr, /Unsupported target/);
  assert.match(run('x86_64-unknown-linux-gnu').stderr, /ENOENT.*copyfile/);
});
