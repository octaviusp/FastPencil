// Every page of every design in a folder, as the browser draws it and as `fastpencil shot` does:
//   node pixels.mjs <folder of examples/pack.rs> <folder of the .fig files> [pattern of names] [scales]
// MOVES=2 is what moves after two seconds, HOVER=name with the pointer over that layer.
// It needs `serve.py <folder> 8787` running, and leaves pictures of what differs in <folder>/off.
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { Browser } from './browser.mjs'

const [folder, figs, part = '', scales = '1,2'] = process.argv.slice(2)
const root = process.env.SERVER ?? 'http://127.0.0.1:8787'
const { MOVES, HOVER } = process.env
const cli = process.env.FASTPENCIL ?? new URL('../../../target/release/fastpencil', import.meta.url).pathname
const browser = await Browser.open({ gpu: process.env.GPU })
const tab = await browser.tab(`${root}/test/file/pixels.html`, {})
let wrong = 0
try {
  await tab.until('window.ready')
  await tab.run(`fetch('/api/login', { method: 'POST', body: '{"key":"edit"}' }).then(() => 1)`)
  const { designs } = await tab.run(`fetch('/api/designs').then((answer) => answer.json())`)
  mkdirSync(join(folder, 'off'), { recursive: true })
  for (const { id, name } of designs.sort((a, b) => a.name.localeCompare(b.name))) {
    if (!new RegExp(part).test(name)) continue
    const { manifest } = await tab.run(`fetch('/api/designs/${id}').then((answer) => answer.json())`)
    for (const [at, page] of manifest.pages.entries()) {
      if (!page.layers) continue
      for (const scale of scales.split(',')) {
        const png = `${name}-${at}@${scale}${MOVES ? `-${MOVES}s` : ''}${HOVER ? `-${HOVER}` : ''}.png`
        const moment = [...(MOVES ? ['--at', `${MOVES}s`] : []), ...(HOVER ? ['--hover', HOVER] : [])]
        if (!existsSync(join(folder, png))) execFileSync(cli, ['shot', page.id, '-f', join(figs, `${name}.fig`), '--scale', scale, '-o', join(folder, png), ...moment])
        const asked = { design: id, page: at, scale: Number(scale), png: `/test/file/${encodeURIComponent(png)}`, show: !!process.env.SHOW, moves: MOVES && Number(MOVES), hover: HOVER }
        const made = await tab.run(`compare(${JSON.stringify(asked)})`).catch((error) => error.message.split('\n')[0])
        if (typeof made === 'string') {
          console.log(`${name}/${page.name} @${scale}`.padEnd(46), made)
          wrong++
          continue
        }
        for (const kind of ['ours', 'native', 'off']) if (made[kind]) writeFileSync(join(folder, 'off', `${name}-${at}@${scale}-${kind}.png`), Buffer.from(made[kind].split(',')[1], 'base64'))
        const share = (value) => `${(value * 100).toFixed(4)}%`.padStart(9)
        if (made.over16 > 0.001) wrong++
        console.log(`${name}/${page.name} @${scale}`.padEnd(46), `${made.width}x${made.height}`.padEnd(12), `mean ${made.mean.toFixed(4)}  most ${String(made.most).padStart(3)}  >8 ${share(made.over8)}  >16 ${share(made.over16)}`, made.failed.length ? `FAILED ${made.failed}` : '', made.missing.length ? `MISSING ${made.missing}` : '', made.error ? `GL ${made.error}` : '')
      }
    }
  }
} finally {
  if (tab.said.length) console.log([...new Set(tab.said)].slice(0, 12).join('\n').slice(0, 6000))
  await browser.close()
}
console.log(wrong ? `${wrong} are off` : 'all alike')
