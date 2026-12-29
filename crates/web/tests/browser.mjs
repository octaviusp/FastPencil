// A headless Chrome of its own, driven by its debugger's protocol: Node's own WebSocket and
// nothing to install. It never shows a window.
import { spawn } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const CHROME = process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'

export const pause = (ms) => new Promise((done) => setTimeout(done, ms))

export class Browser {
  static async open({ gpu = 'metal', flags = [] } = {}) {
    const made = new Browser()
    made.profile = mkdtempSync(join(tmpdir(), 'fastpencil-chrome-'))
    const angle = gpu === 'software' ? ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] : ['--use-angle=metal']
    made.process = spawn(CHROME, ['--headless=new', '--remote-debugging-port=0', `--user-data-dir=${made.profile}`, '--no-first-run', '--no-default-browser-check', '--disable-background-networking', '--disable-component-update', '--disable-sync', '--mute-audio', '--force-color-profile=srgb', ...angle, ...flags, 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'] })
    process.on('exit', () => {
      made.process.kill('SIGKILL')
      rmSync(made.profile, { recursive: true, force: true })
    })
    for (const signal of ['SIGINT', 'SIGTERM']) process.once(signal, () => process.exit(1))
    const url = await new Promise((done, fail) => {
      let said = ''
      made.process.stderr.on('data', (data) => {
        said += data
        const found = /DevTools listening on (ws:\S+)/.exec(said)
        if (found) done(found[1])
      })
      made.process.on('exit', () => fail(new Error(said)))
    })
    made.socket = new WebSocket(url)
    made.waiting = new Map()
    made.tabs = new Map()
    made.last = 0
    made.socket.onmessage = ({ data }) => {
      const { id, result, error, method, params, sessionId } = JSON.parse(data)
      if (id) {
        const { done, fail } = made.waiting.get(id)
        made.waiting.delete(id)
        error ? fail(new Error(JSON.stringify(error))) : done(result)
      } else made.tabs.get(sessionId)?.heard(method, params)
    }
    await new Promise((done) => (made.socket.onopen = done))
    return made
  }

  send(method, params = {}, sessionId) {
    const id = ++this.last
    this.socket.send(JSON.stringify({ id, method, params, sessionId }))
    return new Promise((done, fail) => this.waiting.set(id, { done, fail }))
  }

  async tab(url, { width = 1280, height = 800, scale = 1, mobile = false, context } = {}) {
    const { targetId } = await this.send('Target.createTarget', { url: 'about:blank', browserContextId: context })
    const { sessionId } = await this.send('Target.attachToTarget', { targetId, flatten: true })
    const tab = new Tab(this, sessionId, targetId)
    this.tabs.set(sessionId, tab)
    for (const domain of ['Page', 'Runtime', 'Log', 'Network']) await tab.send(`${domain}.enable`)
    await tab.size(width, height, scale, mobile)
    if (url) await tab.go(url)
    return tab
  }

  context() {
    return this.send('Target.createBrowserContext').then(({ browserContextId }) => browserContextId)
  }

  async close() {
    const over = new Promise((done) => this.process.once('exit', done))
    this.process.kill()
    await Promise.race([over, pause(5000)])
    this.process.kill('SIGKILL')
    rmSync(this.profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
  }
}

export class Tab {
  constructor(browser, session, target) {
    Object.assign(this, { browser, session, target, said: [], bytes: 0, asked: [] })
  }

  send(method, params) {
    return this.browser.send(method, params, this.session)
  }

  heard(method, params) {
    if (method === 'Runtime.exceptionThrown') this.said.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text)
    if (method === 'Runtime.consoleAPICalled' && params.type !== 'log') this.said.push(params.args.map((arg) => arg.value ?? arg.description).join(' '))
    if (method === 'Log.entryAdded') this.said.push(`${params.entry.text} ${params.entry.url ?? ''}`)
    if (method === 'Network.loadingFinished') this.bytes += params.encodedDataLength
    if (method === 'Network.responseReceived') this.asked.push([params.response.status, params.response.url])
    if (method === 'Page.loadEventFired') this.loaded?.()
  }

  size(width, height, scale = 1, mobile = false) {
    return this.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: scale, mobile })
  }

  async go(url) {
    const loaded = new Promise((done) => (this.loaded = done))
    await this.send('Page.navigate', { url })
    await loaded
  }

  async run(text) {
    const { result, exceptionDetails } = await this.send('Runtime.evaluate', { expression: text, awaitPromise: true, returnByValue: true })
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text)
    return result.value
  }

  async until(text, ms = 10000) {
    for (const from = Date.now(); Date.now() - from < ms; await pause(20)) {
      const value = await this.run(text).catch(() => null)
      if (value) return value
    }
    throw new Error(`it did not come to be: ${text}\n${this.said.join('\n')}`)
  }

  async shot(path) {
    const { data } = await this.send('Page.captureScreenshot', { format: 'png' })
    writeFileSync(path, Buffer.from(data, 'base64'))
  }

  mouse(type, x, y, more = {}) {
    return this.send('Input.dispatchMouseEvent', { type, x, y, ...more })
  }

  async click(x, y, { count = 1, modifiers = 0 } = {}) {
    await this.mouse('mouseMoved', x, y)
    for (let clicks = 1; clicks <= count; clicks++) {
      for (const type of ['mousePressed', 'mouseReleased']) await this.mouse(type, x, y, { button: 'left', buttons: type === 'mousePressed' ? 1 : 0, clickCount: clicks, modifiers })
    }
  }

  async key(key, { modifiers = 0, code, text } = {}) {
    const codes = { Enter: 13, Escape: 27, Tab: 9, ArrowDown: 40, ArrowUp: 38, ArrowLeft: 37, ArrowRight: 39, ' ': 32 }
    const windowsVirtualKeyCode = codes[key] ?? key.toUpperCase().charCodeAt(0)
    const typed = text ?? (key === 'Enter' ? '\r' : key.length === 1 && !(modifiers & ~8) ? key : undefined)
    await this.send('Input.dispatchKeyEvent', { type: 'keyDown', key, code, modifiers, windowsVirtualKeyCode, text: typed })
    await this.send('Input.dispatchKeyEvent', { type: 'keyUp', key, code, modifiers, windowsVirtualKeyCode })
  }

  type(text) {
    return this.send('Input.insertText', { text })
  }

  close() {
    return this.browser.send('Target.closeTarget', { targetId: this.target })
  }
}
