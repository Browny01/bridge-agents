import { describe, expect, test } from 'vitest';
import { validateEndpoint } from './index';
describe('endpoint trust boundary', () => {
  test.each(['https://hermes.example', 'http://127.0.0.1:8080', 'http://[::1]:8080'])(
    'allows %s',
    (url) => expect(validateEndpoint(url)).toBeInstanceOf(URL),
  );
  test.each([
    'http://remote.example',
    'https://user:secret@hermes.example',
    'file:///etc/passwd',
    'https://hermes.example?token=secret',
    'https://hermes.example/api/ws',
    'javascript:alert(1)',
  ])('rejects %s', (url) => expect(() => validateEndpoint(url)).toThrow());
});
