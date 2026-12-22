// Minimal IndexedDB wrapper for persisting imported books locally.
const DB_NAME = 'rsvp';
const DB_VERSION = 1;

let dbPromise = null;

function openDb() {
  if (dbPromise) return dbPromise;
  dbPromise = new Promise((resolve) => {
    try {
      const req = indexedDB.open(DB_NAME, DB_VERSION);
      req.onupgradeneeded = () => {
        const db = req.result;
        if (!db.objectStoreNames.contains('meta')) {
          db.createObjectStore('meta', { keyPath: 'id' });
        }
        if (!db.objectStoreNames.contains('text')) {
          db.createObjectStore('text');
        }
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => resolve(null);
    } catch {
      resolve(null);
    }
  });
  return dbPromise;
}

function wrapRequest(request) {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

export async function dbPut(meta, text) {
  const db = await openDb();
  if (!db) return;
  const tx = db.transaction(['meta', 'text'], 'readwrite');
  tx.objectStore('meta').put(meta);
  tx.objectStore('text').put(text, meta.id);
}

export async function dbMetas() {
  const db = await openDb();
  if (!db) return [];
  const tx = db.transaction('meta', 'readonly');
  return await wrapRequest(tx.objectStore('meta').getAll());
}

export async function dbGet(id) {
  const db = await openDb();
  if (!db) throw new Error('IndexedDB unavailable');
  const tx = db.transaction(['meta', 'text'], 'readonly');
  const [meta, text] = await Promise.all([
    wrapRequest(tx.objectStore('meta').get(id)),
    wrapRequest(tx.objectStore('text').get(id)),
  ]);
  if (!meta || typeof text !== 'string') {
    throw new Error('Book not found');
  }
  return { meta, text };
}

export async function dbDelete(id) {
  const db = await openDb();
  if (!db) return;
  const tx = db.transaction(['meta', 'text'], 'readwrite');
  tx.objectStore('meta').delete(id);
  tx.objectStore('text').delete(id);
}
