import type { AgentProvider } from '@bridge/core';
// Memory only: provider identity and session scope prevent cross-connection reuse.
const caches = new WeakMap<AgentProvider, Map<string, { value: string; expires: number }>>();
const pending = new WeakMap<AgentProvider, Map<string, Promise<string>>>();
const MAX_CHARS = 16 * 1024 * 1024;
export function readImage(
  provider: AgentProvider,
  path: string,
  profile: string,
  session?: string,
): Promise<string> {
  if (!provider.readArtifact) return Promise.reject(Error('Image unavailable'));
  const key = JSON.stringify([profile, session, path]);
  let cache = caches.get(provider);
  if (!cache) caches.set(provider, (cache = new Map()));
  const hit = cache.get(key);
  if (hit && hit.expires > Date.now()) {
    cache.delete(key);
    cache.set(key, hit);
    return Promise.resolve(hit.value);
  }
  cache.delete(key);
  let requests = pending.get(provider);
  if (!requests) pending.set(provider, (requests = new Map()));
  const existing = requests.get(key);
  if (existing) return existing;
  const request = provider
    .readArtifact(path, profile, session)
    .then((value) => {
      if (!/^data:image\/(png|jpeg|gif|webp);base64,/.test(value)) throw Error('Unsupported image');
      if (value.length <= MAX_CHARS) {
        cache.set(key, { value, expires: Date.now() + 10 * 60_000 });
        let size = [...cache.values()].reduce((sum, item) => sum + item.value.length, 0);
        for (const [oldKey, item] of cache) {
          if (size <= MAX_CHARS) break;
          cache.delete(oldKey);
          size -= item.value.length;
        }
      }
      return value;
    })
    .finally(() => requests.delete(key));
  requests.set(key, request);
  return request;
}
