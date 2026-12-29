// A browser that still has OpenPencil, which was at the same address before, comes to FastPencil:
//   node before.mjs <folder with fastpencil-server>
import { spawn } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { Browser, pause } from './browser.mjs'

const folder = mkdtempSync(join(tmpdir(), 'fastpencil-before-'))
const ok = (is, what) => {
  if (!is) throw new Error(what)
  console.log(`ok    ${what}`)
}
// What OpenPencil's worker does: its files are kept at install, and every page is the one kept.
const old = {
  '/': ['text/html', '<!doctype html><title>OpenPencil</title><script src="/assets/old.js"></script>'],
  '/assets/old.js': ['text/javascript', `navigator.serviceWorker.register('/sw.js')`],
  '/assets/late.js': ['text/javascript', 'window.late = true'],
  '/sw.js': ['text/javascript', `
    self.addEventListener('install', (event) => event.waitUntil(caches.open('workbox-precache-v2').then((kept) => kept.addAll(['/', '/assets/old.js', '/assets/late.js?__WB_REVISION__=1']))))
    self.addEventListener('fetch', (event) => event.respondWith(caches.match(event.request.mode === 'navigate' ? '/' : event.request, { ignoreSearch: true }).then((kept) => kept ?? fetch(event.request))))`],
}
const before = createServer(({ url }, answer) => {
  const [kind, text] = old[url.split('?')[0]] ?? ['text/plain', '']
  answer.writeHead(text ? 200 : 404, { 'content-type': kind }).end(text)
})
await new Promise((done) => before.listen(0, '127.0.0.1', done))
const { port } = before.address()
const url = `http://127.0.0.1:${port}`
const browser = await Browser.open()
let server
try {
  const tab = await browser.tab(url)
  await tab.until(`navigator.serviceWorker.ready.then(() => true)`)
  await tab.run(`new Promise((done, fail) => { const open = indexedDB.open('recent', 1); open.onupgradeneeded = () => open.result.createObjectStore('files').put('a design', 'one'); open.onsuccess = () => { open.result.close(); done() }; open.onerror = fail })`)
  await tab.go(url)
  before.closeAllConnections()
  await new Promise((done) => before.close(done))
  server = spawn(join(process.argv[2], 'fastpencil-server'), { env: { FASTPENCIL_URL: url, FASTPENCIL_LISTEN: `127.0.0.1:${port}`, FASTPENCIL_DATA: join(folder, 'data'), FASTPENCIL_WEB: new URL('../dist', import.meta.url).pathname, FASTPENCIL_OPEN: '1' }, stdio: 'ignore' })
  for (let tries = 0; tries < 200 && !(await fetch(`${url}/health`).then((answer) => answer.ok, () => false)); tries++) await pause(50)

  await tab.go(url)
  ok((await tab.run('document.title')) === 'OpenPencil', 'the browser shows what it kept, though the server is another')
  await tab.until(`navigator.serviceWorker.getRegistration().then((left) => !left)`)
  ok(true, 'the old worker is gone by itself')
  await tab.run(`new Promise((done, fail) => { const script = document.createElement('script'); script.src = '/assets/late.js'; script.onload = done; script.onerror = () => fail(new Error('late.js')); document.head.append(script) })`)
  ok(await tab.run('window.late'), 'the page still open finds the files it loads later')
  await tab.go(url)
  ok(await tab.until(`document.title.includes('FastPencil') && !!document.querySelector('.state, h1, main')`), 'the next load is FastPencil')
  ok((await tab.run(`new Promise((done) => { const open = indexedDB.open('recent', 1); open.onsuccess = () => { const got = open.result.transaction('files').objectStore('files').get('one'); got.onsuccess = () => done(got.result) } })`)) === 'a design', 'what the old app stored is still there')
  await tab.go(url)
  ok((await tab.run('document.title')).includes('FastPencil') && (await tab.run('!navigator.serviceWorker.controller')), 'and it stays so')
} finally {
  await browser.close()
  server?.kill()
  rmSync(folder, { recursive: true, force: true })
}
process.exit(0)
