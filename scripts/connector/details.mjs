import { createHash, randomBytes } from 'node:crypto';
import { mkdirSync, writeFileSync, readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';

export function connectionDetails(origin) {
  const directory = join(homedir(), '.local', 'share', 'bridge-connector');
  mkdirSync(directory, { recursive: true, mode: 0o700 });
  const id = createHash('sha256').update(origin).digest('hex').slice(0, 20);
  const path = join(directory, `connection-${id}.txt`);
  try {
    writeFileSync(
      path,
      `Gateway origin: ${origin}\nSession token: ${randomBytes(32).toString('hex')}\n`,
      {
        flag: 'wx',
        mode: 0o600,
      },
    );
  } catch (error) {
    if (error.code !== 'EEXIST') throw error;
    if (!readFileSync(path, 'utf8').startsWith(`Gateway origin: ${origin}\n`))
      throw new Error('Stored connection origin does not match');
  }
  return path;
}
