import fs from 'node:fs';
import path from 'node:path';
import { URL } from 'node:url';
import { env, argv } from 'node:process';

const [action, directory, ...assets] = argv.slice(2);
const version =
  env.BRIDGE_RELEASE_VERSION ||
  (env.GITHUB_REF_TYPE === 'tag' && env.GITHUB_REF_NAME?.replace(/^desktop-v/, ''));
if (!/^\d+\.\d+\.\d+$/.test(version ?? '')) throw new Error('Set BRIDGE_RELEASE_VERSION to x.y.z');
const feed = new URL(env.BRIDGE_UPDATE_URL);
if (
  feed.protocol !== 'https:' ||
  feed.username ||
  feed.password ||
  feed.search ||
  feed.hash ||
  !feed.pathname.endsWith('/latest.json')
)
  throw new Error('BRIDGE_UPDATE_URL must be an HTTPS URL ending in /latest.json');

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
    const pattern = {
      'darwin-aarch64': /\.app\.tar\.gz\.sig$/,
      'darwin-x86_64': /\.app\.tar\.gz\.sig$/,
      'linux-x86_64': /\.AppImage\.sig$/,
      'windows-x86_64': /\.msi\.sig$/,
    }[target];
    if (!pattern || !source || platforms[target]) throw new Error('Invalid or duplicate target');
    const signatureFiles = fs
      .readdirSync(source, { recursive: true })
      .filter((file) => pattern.test(file));
    if (signatureFiles.length !== 1)
      throw new Error(`Expected one updater signature for ${target}`);
    const signatureFile = path.join(source, signatureFiles[0]);
    const signature = fs.readFileSync(signatureFile, 'utf8').trim();
    if (!/^[A-Za-z0-9+/]+=*$/.test(signature))
      throw new Error(`Invalid signature file for ${target}`);
    const bundle = signatureFile.slice(0, -4);
    const relative = `releases/${version}/${target}/${path.basename(bundle)}`;
    const destination = path.join(directory, relative);
    fs.mkdirSync(path.dirname(destination), { recursive: true });
    fs.copyFileSync(bundle, destination, fs.constants.COPYFILE_EXCL);
    platforms[target] = { signature, url: new URL(relative, feed).href };
  }
  const temporary = path.join(directory, 'latest.json.new');
  fs.writeFileSync(temporary, JSON.stringify({ version, platforms }, null, 2) + '\n', {
    flag: 'wx',
  });
  fs.renameSync(temporary, path.join(directory, 'latest.json'));
} else {
  throw new Error('Use config <overlay.json> or manifest <directory> <target=bundle-directory>…');
}
