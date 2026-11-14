import { expect, test, vi } from 'vitest';
vi.mock('../lib/store', () => ({ useBridge: () => undefined }));
import { artifactPaths, visibleMessage } from './Artifacts';
test('extracts generated file references without turning remote URLs into host paths', () => {
  expect(
    artifactPaths(
      'Image: `/home/agent/image.png` and [file](/workspace/report.pdf) MEDIA:/tmp/result.webp',
    ),
  ).toEqual(['/home/agent/image.png', '/workspace/report.pdf', '/tmp/result.webp']);
  expect(artifactPaths('https://example.com/image.png')).toEqual([]);
});

test('hides host file references while retaining response prose', () => {
  expect(visibleMessage('Here is the guide.\nMEDIA:/home/user/.hermes/cache/guide.pdf')).toBe(
    'Here is the guide.',
  );
  expect(visibleMessage('Image: /tmp/image.png')).toBe('Image:');
});
