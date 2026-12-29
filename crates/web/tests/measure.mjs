// How fast the page is and what it weighs, against `serve.py`:  node measure.mjs [times]
import { Browser, pause } from './browser.mjs'

const root = process.env.SERVER ?? 'http://127.0.0.1:8787'
const times = Number(process.argv[2] ?? 10)
const browser = await Browser.open({ gpu: process.env.GPU })
const { designs } = await (await fetch(`${root}/api/designs`, { headers: { Cookie: 'fp_session=edit' } })).json()
const spread = (values, unit) => {
  const sorted = [...values].sort((a, b) => a - b)
  const at = (part) => sorted[Math.min(Math.floor(sorted.length * part), sorted.length - 1)].toFixed(1)
  return `median ${at(0.5)} ${unit}, 95% ${at(0.95)}, worst ${at(1)} (${sorted.length})`
}
// A drawing counts once the GPU is done with it, not when it was asked for.
const watch = `window.watching = true; (function look() {
  const { view } = window
  const done = () => { const { gl } = view.stage; gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4)); return performance.now() }
  if (view?.posed && !window.drawn) window.drawn = done()
  else if (window.drawn && !view.scene.waits && !view.media.waits) { view.draw(performance.now()); return void (window.whole = done()) }
  requestAnimationFrame(look)
})()`
const open = async (name, how = {}) => {
  const tab = await browser.tab(null, { context: await browser.context(), ...how })
  await tab.go(`${root}/health`)
  await tab.run(`fetch('/api/login', { method: 'POST', body: '{"key":"edit"}' }).then(() => 1)`)
  await tab.send('Page.addScriptToEvaluateOnNewDocument', { source: watch })
  Object.assign(tab, { bytes: 0, asked: [] })
  await tab.go(`${root}/d/${designs.find((design) => design.name === name).id}`)
  await tab.until('window.whole')
  return tab
}

const [drawn, whole] = [[], []]
for (let at = 0; at < times; at++) {
  const tab = await open('landing')
  drawn.push(await tab.run('drawn'))
  whole.push(await tab.run('whole'))
  if (!at) {
    await pause(300)
    const sizes = await tab.run(`performance.getEntriesByType('resource').concat(performance.getEntriesByType('navigation')).map((one) => [new URL(one.name).pathname, one.encodedBodySize])`)
    const ours = sizes.filter(([path]) => !path.startsWith('/api/') && !path.endsWith('.woff2'))
    const sum = (some) => (some.reduce((all, [, size]) => all + size, 0) / 1000).toFixed(1)
    console.log(`our code: ${sum(ours)} KB gzipped: ${ours.map(([path, size]) => `${path.split('/').pop() || 'index'} ${(size / 1000).toFixed(1)}`).join(', ')}`)
    console.log(`the font: ${sum(sizes.filter(([path]) => path.endsWith('.woff2')))} KB, the design: ${sum(sizes.filter(([path]) => path.startsWith('/api/')))} KB`)
  }
  await tab.close()
}
console.log(`landing, from the address to its first drawing, nothing kept: ${spread(drawn, 'ms')}`)
console.log(`landing, until its programs run as well: ${spread(whole, 'ms')}`)

for (const [name, page] of [['landing'], ['great-wave', 'Recorrido · Escritorio'], ['fx', 'Glass'], ['big']]) {
  const tab = await open(name, { width: 2560, height: 1440 })
  if (page) await tab.run(`view.show(view.manifest.pages.find((page) => page.name === ${JSON.stringify(page)}).id)`)
  await tab.until(`!view.scene.waits && !view.media.waits`)
  await pause(500)
  const [between, work, gpu] = await tab.run(`(async () => {
    const [between, work, gpu] = [[], [], []]
    const draw = view.draw.bind(view)
    view.draw = (now) => { const from = performance.now(); draw(now); work.push(performance.now() - from) }
    let last = 0
    for (let at = 0; at < 240; at++) {
      view.pan(Math.sin(at / 9) * 14, Math.cos(at / 9) * 14)
      const now = await new Promise(requestAnimationFrame)
      if (last) between.push(now - last)
      last = now
    }
    const { gl } = view.stage, one = new Uint8Array(4)
    for (let at = 0; at < 60; at++) {
      view.pan(3, 0)
      gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, one)
      const from = performance.now()
      draw(from)
      gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, one)
      gpu.push(performance.now() - from)
    }
    return [between, work, gpu]
  })()`)
  console.log(`${name}${page ? ` / ${page}` : ''} at 2560x1440, panned: a frame every ${spread(between, 'ms')}`)
  console.log(`  our work ${spread(work, 'ms')}; with the GPU's, waited for: ${spread(gpu, 'ms')}`)
  await tab.close()
}
await browser.close()
