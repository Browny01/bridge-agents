import type { LocalSession, SessionStore } from '@bridge/agents';

/**
 * Keeps transcripts for platforms whose servers do not (OpenAI-style APIs, A2A) in this device's
 * IndexedDB, one record per connection. Hermes-style hosts keep their own history instead.
 */
const DB = 'bridge-agent-sessions';
function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB, 1);
    request.onupgradeneeded = () => request.result.createObjectStore('sessions');
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}
export function deviceSessionStore(connectionId: string): SessionStore {
  return {
    async load() {
      try {
        const db = await open();
        return await new Promise<LocalSession[]>((resolve) => {
          const get = db.transaction('sessions').objectStore('sessions').get(connectionId);
          get.onsuccess = () => resolve((get.result as LocalSession[] | undefined) ?? []);
          get.onerror = () => resolve([]);
        });
      } catch {
        return [];
      }
    },
    async save(sessions) {
      try {
        const db = await open();
        await new Promise<void>((resolve) => {
          const tx = db.transaction('sessions', 'readwrite');
          tx.objectStore('sessions').put(sessions.slice(-300), connectionId);
          tx.oncomplete = () => resolve();
          tx.onerror = () => resolve();
        });
      } catch {
        // Private windows may block IndexedDB; the conversation still works until reload.
      }
    },
  };
}
export async function forgetDeviceSessions(connectionId: string) {
  try {
    const db = await open();
    db.transaction('sessions', 'readwrite').objectStore('sessions').delete(connectionId);
  } catch {
    // nothing stored
  }
}
