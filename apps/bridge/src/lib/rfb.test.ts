import { expect, test } from 'vitest';
// Test the isolated helper without loading Tauri's browser transport.
import { vi } from 'vitest';
vi.mock('./native', () => ({ nativeAvailable: false }));
import { withoutVideoDecoder } from './rfb';
test('noVNC cannot probe VideoDecoder during import, and the browser API is restored afterward', async () => {
  const decoder = () => {};
  const target = { VideoDecoder: decoder };
  expect(
    await withoutVideoDecoder(target, async () => {
      expect('VideoDecoder' in target).toBe(false);
      return 'loaded';
    }),
  ).toBe('loaded');
  expect(target.VideoDecoder).toBe(decoder);
  await expect(
    withoutVideoDecoder(target, async () => {
      throw Error('import failed');
    }),
  ).rejects.toThrow('import failed');
  expect(target.VideoDecoder).toBe(decoder);
});
