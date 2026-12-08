import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync, spawnSync } from 'node:child_process';
import { Buffer } from 'node:buffer';
import process from 'node:process';
import { fileURLToPath, URL } from 'node:url';

const root = fileURLToPath(new URL('../..', import.meta.url));
const script = path.join(root, 'scripts/releases/desktop.mjs');
const manifestPath = path.join(root, 'crates/bridge-pqsig/Cargo.toml');
execFileSync('cargo', ['build', '--release', '--locked', '--manifest-path', manifestPath], {
  stdio: 'inherit',
});
const tool = path.join(
  root,
  'crates/bridge-pqsig/target/release/bridge-pqsig' + (process.platform === 'win32' ? '.exe' : ''),
);

const base = {
  ...process.env,
  BRIDGE_RELEASE_VERSION: '1.2.3',
  BRIDGE_UPDATE_URL: 'https://updates.example/bridge/latest.json',
  BRIDGE_PQSIG_BIN: tool,
};
const run = (args, env) =>
  spawnSync(process.execPath, [script, ...args], { env: { ...base, ...env }, encoding: 'utf8' });

function fixture() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'bridge-release-'));
  const bundles = path.join(dir, 'bundles/desktop-linux-x86_64/x');
  fs.mkdirSync(bundles, { recursive: true });
  fs.writeFileSync(path.join(bundles, 'Bridge.AppImage'), 'package bytes');
  fs.writeFileSync(
    path.join(bundles, 'Bridge.AppImage.sig'),
    Buffer.from('minisign').toString('base64'),
  );
  const secret = path.join(dir, 'sec.key');
  const pub = path.join(dir, 'pub.key');
  execFileSync(tool, ['keygen', secret, pub], { stdio: 'ignore' });
  const feed = path.join(dir, 'feed');
  fs.mkdirSync(feed);
  return {
    dir,
    bundles: path.join(dir, 'bundles/desktop-linux-x86_64'),
    bundle: path.join(bundles, 'Bridge.AppImage'),
    secret: fs.readFileSync(secret, 'utf8'),
    pub: fs.readFileSync(pub, 'utf8'),
    feed,
  };
}

test('signs a package and publishes the signature in the feed, where it verifies', () => {
  const f = fixture();
  const signed = run(['pq-sign', 'linux-x86_64', f.bundles], {
    BRIDGE_PQ_SIGNING_KEY: f.secret,
    BRIDGE_PQ_UPDATE_PUBKEY: f.pub,
  });
  assert.equal(signed.status, 0, signed.stderr);
  assert.ok(fs.existsSync(`${f.bundle}.pqsig`));
  const staged = run(['manifest', f.feed, `linux-x86_64=${f.bundles}`], {
    BRIDGE_PQ_REQUIRED: '1',
  });
  assert.equal(staged.status, 0, staged.stderr);
  const entry = JSON.parse(fs.readFileSync(path.join(f.feed, 'latest.json'), 'utf8')).platforms[
    'linux-x86_64'
  ];
  assert.match(entry.pqSignature, /^bridge-pq-sig-v1:/);
  const args = (version, target) => [
    'verify',
    '--pubkey',
    f.pub,
    '--version',
    version,
    '--target',
    target,
    '--artifact',
    path.join(f.feed, new URL(entry.url).pathname.replace('/bridge/', '')),
    '--signature',
    entry.pqSignature,
  ];
  assert.equal(spawnSync(tool, args('1.2.3', 'linux-x86_64')).status, 0);
  assert.notEqual(spawnSync(tool, args('1.2.4', 'linux-x86_64')).status, 0);
  assert.notEqual(spawnSync(tool, args('1.2.3', 'windows-x86_64')).status, 0);
});

test('a release that must be post-quantum signed is not staged without the signature', () => {
  const f = fixture();
  const required = run(['manifest', f.feed, `linux-x86_64=${f.bundles}`], {
    BRIDGE_PQ_REQUIRED: '1',
  });
  assert.notEqual(required.status, 0);
  assert.match(required.stderr, /Missing post-quantum signature/);
  const f2 = fixture();
  const optional = run(['manifest', f2.feed, `linux-x86_64=${f2.bundles}`], {});
  assert.equal(optional.status, 0, optional.stderr);
  const entry = JSON.parse(fs.readFileSync(path.join(f2.feed, 'latest.json'), 'utf8')).platforms[
    'linux-x86_64'
  ];
  assert.equal(entry.pqSignature, undefined);
});

test('a signing key that does not match the embedded public key fails the release', () => {
  const f = fixture();
  const other = fixture();
  const result = run(['pq-sign', 'linux-x86_64', f.bundles], {
    BRIDGE_PQ_SIGNING_KEY: f.secret,
    BRIDGE_PQ_UPDATE_PUBKEY: other.pub,
  });
  assert.notEqual(result.status, 0);
  assert.ok(!fs.existsSync(`${f.bundle}.pqsig`));
});

test('refuses a malformed signature in the feed', () => {
  const f = fixture();
  fs.writeFileSync(`${f.bundle}.pqsig`, 'not a signature');
  const result = run(['manifest', f.feed, `linux-x86_64=${f.bundles}`], {});
  assert.notEqual(result.status, 0);
});
