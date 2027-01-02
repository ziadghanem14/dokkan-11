// Dokkan service worker: the app shell and assets work offline after
// the first load, so the POS opens with the connection down. API calls
// are never cached here — data caching/outbox live in the app itself.
const CACHE = 'cashier-shell-v4';
// Scope-relative: '/' at root, '/c/<sub>/' for a company path install.
const BASE = new URL('./', self.location.href).pathname;
const API_PREFIXES = [
  '/auth/', '/me', '/branches', '/warehouses', '/parties', '/items',
  '/invoices', '/payments', '/stock/', '/aging', '/trial-balance',
  '/period-lock', '/reports/', '/import/', '/sync/', '/users', '/health',
  // Money/state endpoints must never be served cache-first either:
  // a stale cash balance or shift state is worse than an error.
  '/cash-balance', '/cheques', '/drawer-movements', '/expenses',
  '/installments', '/reps', '/shifts', '/backup', '/pending-purchases',
  '/updates/',
];

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches.open(CACHE).then((cache) => cache.add(BASE)).then(() => self.skipWaiting()),
  );
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener('fetch', (event) => {
  const url = new URL(event.request.url);
  if (event.request.method !== 'GET' || url.origin !== self.location.origin) return;
  if (!url.pathname.startsWith(BASE)) return;
  const rel = `/${url.pathname.slice(BASE.length)}`;
  if (API_PREFIXES.some((prefix) => rel === prefix || rel.startsWith(prefix))) {
    return;
  }
  // Navigations are network-first: the cached shell once pinned the
  // phone to an old build, so updates never appeared. Hashed assets
  // stay cache-first with background refresh.
  if (event.request.mode === 'navigate') {
    event.respondWith(
      fetch(event.request)
        .then(async (response) => {
          if (response.ok) {
            const cache = await caches.open(CACHE);
            cache.put(BASE, response.clone());
          }
          return response;
        })
        .catch(() => caches.match(BASE)),
    );
    return;
  }
  event.respondWith(
    caches.match(event.request).then(async (cached) => {
      const network = fetch(event.request)
        .then(async (response) => {
          if (response.ok) {
            const cache = await caches.open(CACHE);
            cache.put(event.request, response.clone());
          }
          return response;
        })
        .catch(() => cached);
      if (cached) return cached;
      const response = await network;
      if (response) return response;
      return Response.error();
    }),
  );
});
