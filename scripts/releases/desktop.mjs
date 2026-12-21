import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath, URL } from 'node:url';
import { env, argv, platform } from 'node:process';

const [action, directory, ...assets] = argv.slice(2);
const version =
  env.BRIDGE_RELEASE_VERSION ||
  (env.GITHUB_REF_TYPE === 'tag' && env.GITHUB_REF_NAME?.replace(/^(?:desktop-)?v/, ''));
if (!/^\d+\.\d+\.\d+$/.test(version ?? '')) throw new Error('Set BRIDGE_RELEASE_VERSION to x.y.z');
const releases = 'https://github.com/itsbrownyy/bridge-agents/releases';
const githubFeed = `${releases}/latest/download/latest.json`;
const feed = new URL(env.BRIDGE_UPDATE_URL || githubFeed);
const github = feed.href === githubFeed;
const downloadBase = github ? `${releases}/download/v${version}/` : feed;
if (
  feed.protocol !== 'https:' ||
  feed.username ||
  feed.password ||
  feed.search ||
  feed.hash ||
  !feed.pathname.endsWith('/latest.json')
)
  throw new Error('BRIDGE_UPDATE_URL must be an HTTPS URL ending in /latest.json');

// What the Tauri updater signs for each platform key in latest.json.
const bundlePatterns = {
  'darwin-aarch64': /\.app\.tar\.gz\.sig$/,
  'darwin-x86_64': /\.app\.tar\.gz\.sig$/,
  'linux-x86_64': /\.AppImage\.sig$/,
  'windows-x86_64': /\.msi\.sig$/,
};
// The two macOS bundles both arrive as Bridge.app.tar.gz. Keep the existing Linux installer name.
const githubAssets = {
  'darwin-aarch64': `Bridge-${version}-macOS-arm64.app.tar.gz`,
  'darwin-x86_64': `Bridge-${version}-macOS-x86_64.app.tar.gz`,
  'linux-x86_64': `Bridge-${version}-linux-amd64.AppImage`,
  'windows-x86_64': `Bridge-${version}-windows-x86_64.msi`,
};
const pqSignature = /^bridge-pq-sig-v1:[A-Za-z0-9+/]+=*$/;

// The updater package for `target` inside `source`: the file its Tauri `.sig` signs.
function findBundle(target, source) {
  const pattern = bundlePatterns[target];
  if (!pattern || !source) throw new Error('Invalid or duplicate target');
  const signatureFiles = fs
    .readdirSync(source, { recursive: true })
    .filter((file) => pattern.test(file));
  if (signatureFiles.length !== 1) throw new Error(`Expected one updater signature for ${target}`);
  const signatureFile = path.join(source, signatureFiles[0]);
  return { signatureFile, bundle: signatureFile.slice(0, -4) };
}

if (action === 'config') {
  const pubkey = env.BRIDGE_UPDATER_PUBKEY?.trim();
  if (!pubkey || !/^[A-Za-z0-9+/]+=*$/.test(pubkey))
    throw new Error('Set BRIDGE_UPDATER_PUBKEY to the contents of the updater .pub file');
  fs.writeFileSync(
    directory,
    JSON.stringify({
      version,
      bundle: { createUpdaterArtifacts: true },
      plugins: { updater: { pubkey, endpoints: [feed.href], requireSignedVersion: true } },
    }),
  );
} else if (action === 'manifest') {
  const platforms = {};
  if (!assets.length) throw new Error('Provide target=bundle-directory for each target');
  for (const entry of assets) {
    const [target, source] = entry.split('=');
    if (platforms[target]) throw new Error('Invalid or duplicate target');
    const { signatureFile, bundle } = findBundle(target, source);
    const signature = fs.readFileSync(signatureFile, 'utf8').trim();
    if (!/^[A-Za-z0-9+/]+=*$/.test(signature))
      throw new Error(`Invalid signature file for ${target}`);
    const relative = github
      ? githubAssets[target]
      : `releases/${version}/${target}/${path.basename(bundle)}`;
    const destination = path.join(directory, relative);
    fs.mkdirSync(path.dirname(destination), { recursive: true });
    fs.copyFileSync(bundle, destination, fs.constants.COPYFILE_EXCL);
    fs.copyFileSync(signatureFile, `${destination}.sig`);
    // The hybrid post-quantum signature travels beside the Tauri one. Builds that embed the
    // post-quantum public key refuse an update without it, so a release that is meant to carry it
    // must not be staged without it (BRIDGE_PQ_REQUIRED=1).
    platforms[target] = { signature, url: new URL(relative, downloadBase).href };
    if (fs.existsSync(`${bundle}.pqsig`)) {
      const hybrid = fs.readFileSync(`${bundle}.pqsig`, 'utf8').trim();
      if (!pqSignature.test(hybrid))
        throw new Error(`Invalid post-quantum signature for ${target}`);
      fs.copyFileSync(`${bundle}.pqsig`, `${destination}.pqsig`);
      platforms[target].pqSignature = hybrid;
    } else if (env.BRIDGE_PQ_REQUIRED === '1') {
      throw new Error(`Missing post-quantum signature for ${target}`);
    }
  }
  const temporary = path.join(directory, 'latest.json.new');
  fs.writeFileSync(temporary, JSON.stringify({ version, platforms }, null, 2) + '\n', {
    flag: 'wx',
  });
  fs.renameSync(temporary, path.join(directory, 'latest.json'));
} else if (action === 'pq-sign') {
  // pq-sign <target> <bundle-directory>: writes <bundle>.pqsig next to the updater package, using
  // the secret key in BRIDGE_PQ_SIGNING_KEY and checking the result against the public key the
  // app is built with (BRIDGE_PQ_UPDATE_PUBKEY), so a mismatched pair fails the release here.
  const target = directory;
  const [source] = assets;
  const secret = env.BRIDGE_PQ_SIGNING_KEY;
  const pubkey = env.BRIDGE_PQ_UPDATE_PUBKEY?.trim();
  if (!secret || !pubkey) throw new Error('Set BRIDGE_PQ_SIGNING_KEY and BRIDGE_PQ_UPDATE_PUBKEY');
  const tool =
    env.BRIDGE_PQSIG_BIN ||
    fileURLToPath(
      new URL(
        `../../crates/bridge-pqsig/target/release/bridge-pqsig${platform === 'win32' ? '.exe' : ''}`,
        import.meta.url,
      ),
    );
  const { bundle } = findBundle(target, source);
  const common = ['--version', version, '--target', target, '--artifact', bundle];
  const signature = execFileSync(tool, ['sign', ...common], {
    env: { ...env, BRIDGE_PQ_SIGNING_KEY: secret },
    encoding: 'utf8',
  }).trim();
  if (!pqSignature.test(signature))
    throw new Error('The signing tool returned an invalid signature');
  execFileSync(tool, ['verify', ...common, '--pubkey', pubkey, '--signature', signature], {
    stdio: 'ignore',
  });
  fs.writeFileSync(`${bundle}.pqsig`, signature + '\n', { flag: 'wx' });
} else {
  throw new Error(
    'Use config <overlay.json>, pq-sign <target> <bundle-directory>, or manifest <directory> <target=bundle-directory>…',
  );
}
