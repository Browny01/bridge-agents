import { afterEach, expect, it, vi } from 'vitest';
import type { AgentProvider } from '@bridge/core';
import { readImage } from './artifactCache';
const image = 'data:image/png;base64,AAAA';
afterEach(() => vi.useRealTimers());
it('shares concurrent reads and caches within one profile and session', async () => {
  const readArtifact = vi.fn().mockResolvedValue(image);
  const provider = { readArtifact } as unknown as AgentProvider;
  await Promise.all([
    readImage(provider, '/a.png', 'chief', 'one'),
    readImage(provider, '/a.png', 'chief', 'one'),
  ]);
  await readImage(provider, '/a.png', 'chief', 'one');
  expect(readArtifact).toHaveBeenCalledTimes(1);
  await readImage(provider, '/a.png', 'other', 'one');
  await readImage(provider, '/a.png', 'chief', 'two');
  expect(readArtifact).toHaveBeenCalledTimes(3);
});
it('expires cached images and retries failed or invalid responses', async () => {
  vi.useFakeTimers();
  const readArtifact = vi
    .fn()
    .mockRejectedValueOnce(Error('offline'))
    .mockResolvedValueOnce('data:text/html;base64,AAAA')
    .mockResolvedValue(image);
  const provider = { readArtifact } as unknown as AgentProvider;
  await expect(readImage(provider, '/a.png', 'chief')).rejects.toThrow('offline');
  await expect(readImage(provider, '/a.png', 'chief')).rejects.toThrow('Unsupported image');
  await readImage(provider, '/a.png', 'chief');
  vi.advanceTimersByTime(10 * 60_000 + 1);
  await readImage(provider, '/a.png', 'chief');
  expect(readArtifact).toHaveBeenCalledTimes(4);
});
it('evicts older previews when the memory budget is exceeded', async () => {
  const readArtifact = vi
    .fn()
    .mockResolvedValue('data:image/png;base64,' + 'A'.repeat(9 * 1024 * 1024));
  const provider = { readArtifact } as unknown as AgentProvider;
  await readImage(provider, '/a.png', 'chief');
  await readImage(provider, '/b.png', 'chief');
  await readImage(provider, '/a.png', 'chief');
  expect(readArtifact).toHaveBeenCalledTimes(3);
});
