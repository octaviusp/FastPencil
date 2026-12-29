// The page on the real server, with designs pushed by the real CLI and two people who watch:
//   node online.mjs <folder with fastpencil and fastpencil-server> <a.fig> [folder for pictures]
// All of it is in a temporary folder and ends with it.
import { execFileSync, spawn } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { copyFileSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { Browser, pause } from './browser.mjs'

const [programs, fig, pictures] = process.argv.slice(2)
const folder = mkdtempSync(join(tmpdir(), 'fastpencil-online-'))
const port = await new Promise((done) => {
  const own = createServer().listen(0, '127.0.0.1', () => {
    const { port } = own.address()
    own.close(() => done(port))
  })
})
const url = `http://127.0.0.1:${port}`
const admin = randomBytes(24).toString('hex')
const web = new URL('../dist', import.meta.url).pathname
const start = (more = {}) => spawn(join(programs, 'fastpencil-server'), { env: { FASTPENCIL_URL: url, FASTPENCIL_LISTEN: `127.0.0.1:${port}`, FASTPENCIL_DATA: join(folder, 'data'), FASTPENCIL_WEB: web, FASTPENCIL_ADMIN_KEY: admin, ...more }, stdio: 'ignore' })
let server = start()
const up = async () => {
  for (let tries = 0; tries < 200; tries++, await pause(50)) if (await fetch(`${url}/health`).then((answer) => answer.ok, () => false)) return
  throw new Error('the server does not come up')
}
const home = join(folder, 'home')
mkdirSync(home)
const run = (args, input = '') => execFileSync(resolve(programs, 'fastpencil'), args, { input, cwd: home, env: { HOME: home, PATH: '/usr/bin:/bin', TMPDIR: tmpdir(), FASTPENCIL_AS: 'Claude', FASTPENCIL_SERVER: '' } }).toString()
const ok = (is, what) => {
  if (!is) throw new Error(what)
  console.log(`ok    ${what}`)
}
const browser = await Browser.open({ gpu: process.env.GPU })
try {
  await up()
  run(['login', url], `${admin}\n`)
  copyFileSync(fig, join(home, 'shop.fig'))
  run(['new', 'live.fig'])
  run(['-f', 'live.fig', 'edit', 'new frame "Card" in "Page 1" x=0 y=0 w=400 h=300 fill=#334455; new rect "Dot" in @1 x=40 y=40 w=80 h=80 fill=#C6F432'])
  const address = run(['-f', 'live.fig', 'push']).split(/\s/)[0]
  const shop = run(['-f', 'shop.fig', 'push']).split(/\s/)[0]
  const editor = run(['keys', 'new', 'ana']).split(/\s/)[0]

  const watch = { source: `window.watching = true` }
  const ana = await browser.tab(null, { context: await browser.context() })
  await ana.send('Page.addScriptToEvaluateOnNewDocument', watch)
  await ana.go(url)
  await ana.until(`document.querySelector('#key')`)
  await ana.type('fp_wrong')
  await ana.key('Enter')
  ok(await ana.until(`document.querySelector('#wrong').textContent`), 'a wrong key is refused in words')
  await ana.type(editor)
  await ana.key('Enter')
  await ana.until(`document.querySelectorAll('.picture img').length === 2`)
  ok(true, 'the list has both designs and their pictures')
  if (pictures) await ana.shot(join(pictures, 'real-home.png'))

  await ana.go(shop)
  await ana.until(`window.view?.page && document.querySelector('.state').dataset.state === 'live'`)
  await pause(500)
  if (pictures) await ana.shot(join(pictures, 'real-view.png'))
  ok(true, 'a design opens')

  await ana.go(address)
  await ana.until(`window.view?.page && document.querySelector('.state').dataset.state === 'live'`)
  await ana.run(`document.querySelector('.share').click()`)
  await ana.run(`document.querySelector('#share .main').click()`)
  const link = await ana.until(`document.querySelector('.made input')?.value`)
  const leo = await browser.tab(null, { context: await browser.context() })
  await leo.send('Page.addScriptToEvaluateOnNewDocument', watch)
  await leo.go(link)
  await leo.until(`window.view?.page && document.querySelector('.state').dataset.state === 'live'`)
  ok(!(await leo.run(`!!document.querySelector('.home-link, .share')`)), 'a guest comes in by the link, with no list and no Share')

  await ana.until(`document.querySelectorAll('.faces li').length === 1`)
  for (let at = 0; at < 30; at++) {
    await leo.mouse('mouseMoved', 500 + at * 4, 400)
    await pause(16)
  }
  ok(await ana.until(`[...document.querySelectorAll('.hands > div')].some((hand) => !hand.hidden && hand.style.transform) && document.querySelector('.hands span').textContent`), 'the pointer of the guest is seen')
  await pause(300)
  const far = await ana.run(`(() => { const [, x] = /translate\\((\\S+)px/.exec(document.querySelector('.hands > div').style.transform); return Math.abs(x - 616) })()`)
  ok(far < 1.5, 'and it is where it is')

  const times = []
  for (let at = 0; at < 8; at++) {
    const from = Date.now()
    run(['-f', 'live.fig', 'edit', `set Dot x=${40 + at * 20}`])
    const edited = Date.now()
    run(['-f', 'live.fig', 'push'])
    await ana.until(`view.version === ${at + 2} && view.page`)
    times.push([edited - from, Date.now() - edited])
  }
  const push = times.map(([, push]) => push).sort((a, b) => a - b)
  ok(true, `eight pushes are seen, each from the start of push: median ${push[4]} ms, ${push[0]} to ${push[7]}`)
  ok((await ana.until(`document.querySelector('.news').textContent`)).startsWith('admin with Claude changed 1 layer'), 'it says who changed what')
  await leo.until(`view.version === 9`)
  ok(true, 'the guest has the same version')
  if (pictures) await ana.shot(join(pictures, 'real-live.png'))

  server.kill()
  await new Promise((done) => server.once('exit', done))
  await ana.until(`document.querySelector('.state').dataset.state === 'away'`)
  server = start()
  await up()
  run(['-f', 'live.fig', 'edit', `set Dot x=7`])
  run(['-f', 'live.fig', 'push'])
  await ana.until(`document.querySelector('.state').dataset.state === 'live' && view.version === 10`, 40000)
  ok(true, 'after the server was away the latest version is here')

  await ana.run(`document.querySelector('.share').click()`)
  await ana.until(`document.querySelector('#share li .plain')`)
  await ana.run(`document.querySelector('#share li .plain').click()`)
  await leo.until(`document.querySelector('.alone')?.textContent.includes('This link was ended')`, 15000)
  if (pictures) await leo.shot(join(pictures, 'real-ended.png'))
  ok(true, 'a link that is ended shows nothing more')

  await ana.go(url)
  await ana.until(`document.querySelector('.home')`)
  await ana.run(`[...document.querySelectorAll('button')].find((one) => one.textContent === 'Sign out').click()`)
  await ana.until(`document.querySelector('#key')`)
  ok(true, 'signed out')

  // The same server, open: no key is asked for, and each design says who made it.
  server.kill()
  await new Promise((done) => server.once('exit', done))
  server = start({ FASTPENCIL_OPEN: '1', FASTPENCIL_DATA: join(folder, 'open') })
  await up()
  run(['logout', url])
  await ana.go(url)
  ok((await ana.until(`document.querySelector('.empty')?.textContent`)).includes('fastpencil setup'), 'an open server asks for no key')
  if (pictures) await ana.shot(join(pictures, 'open-empty.png'))
  run(['setup', 'Ana Muñoz', url])
  for (const [workspace, designs] of [['shop', ['checkout', 'home']], ['blog', ['article']]]) {
    run(['ws', 'new', workspace, '--from', 'live.fig'])
    for (const name of designs) copyFileSync(fig, join(home, workspace, `${name}.fig`))
    run(['-w', workspace, 'push'])
  }
  run(['setup', 'rename', 'Leo'])
  run(['-w', 'shop', '-f', 'shop', 'edit', 'set Dot fill=#FF0055'])
  run(['push'])
  await ana.go(url)
  await ana.until(`document.querySelectorAll('.picture img').length === 5`)
  const told = await ana.run(`[...document.querySelectorAll('.folders section')].map((one) => [one.dataset.folder, ...[...one.querySelectorAll('.about')].map((card) => card.querySelector('strong').textContent + ': ' + card.querySelector('span').textContent)])`)
  ok(told.flat().includes('shop: Ana Muñoz, edited by Leo') && told.flat().includes('article: Ana Muñoz') && told.length === 2, `the workspaces and who made what: ${JSON.stringify(told)}`)
  ok(!(await ana.run(`document.querySelector('.home header').textContent.includes('Sign out')`)), 'and there is nobody to sign out')
  if (pictures) await ana.shot(join(pictures, 'open-home.png'))
  await ana.run(`document.querySelector('.folders a').click()`)
  await ana.until(`window.view?.page && document.querySelector('.state').dataset.state === 'live'`)
  ok(true, 'a design opens from the list')

  const wrong = [...ana.said, ...leo.said].filter((said) => !/status of (401|404|429|503)|ERR_|Password forms|GPU stall/.test(said))
  ok(!wrong.length, `nothing in the console: ${wrong}`)
} catch (error) {
  console.log(`WRONG ${error.message}`)
  process.exitCode = 1
} finally {
  await browser.close()
  server.kill()
  rmSync(folder, { recursive: true, force: true })
}
