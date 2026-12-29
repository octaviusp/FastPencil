// FastPencil has no service worker. This one takes the place of OpenPencil's, which was at this address
// before and shows its own copy of that app without asking the server: it steps in and signs off, so the
// next load is FastPencil. A page still open keeps the files it was made with, as it may hold unsaved work,
// and nothing the old app stored is removed.
self.addEventListener('install', () => self.skipWaiting())
self.addEventListener('activate', (event) => event.waitUntil(self.registration.unregister()))
self.addEventListener('fetch', (event) => {
  const { request } = event
  if (request.method !== 'GET' || request.mode === 'navigate' || new URL(request.url).origin !== self.location.origin) return
  event.respondWith(caches.match(request, { ignoreSearch: true, ignoreVary: true }).then((kept) => kept ?? fetch(request)))
})
