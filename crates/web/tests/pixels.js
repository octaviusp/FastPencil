// Draws a page with the browser's own renderer and says how far each pixel is from a picture of
// it that `fastpencil shot` made. `pixels.mjs` opens this and calls `compare`.
import { Page, start } from '/assets/core.js'
import { Media } from '/assets/media.js'
import { Scene, Stage } from '/assets/stage.js'

const pause = (ms) => new Promise((done) => setTimeout(done, ms))
let stage

async function until(ready, what) {
  for (const from = performance.now(); !ready(); await pause(10)) if (performance.now() - from > 60000) throw new Error(`${what} took too long`)
}

/** The pixels of a picture as they are drawn, their alpha multiplied in. */
async function read(url) {
  const bitmap = await createImageBitmap(await (await fetch(url)).blob(), { premultiplyAlpha: 'premultiply', colorSpaceConversion: 'none' })
  const { width, height } = bitmap
  const sheet = stage.take(width, height)
  stage.see(5, sheet.texture)
  stage.gl.pixelStorei(stage.gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true)
  stage.gl.texSubImage2D(stage.gl.TEXTURE_2D, 0, 0, 0, stage.gl.RGBA, stage.gl.UNSIGNED_BYTE, bitmap)
  stage.gl.pixelStorei(stage.gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false)
  return { width, height, bytes: pixels(sheet) }
}

function pixels(sheet) {
  const { gl } = stage
  const bytes = new Uint8Array(sheet.width * sheet.height * 4)
  gl.bindFramebuffer(gl.FRAMEBUFFER, (stage.bound = sheet.frame))
  gl.readPixels(0, 0, sheet.width, sheet.height, gl.RGBA, gl.UNSIGNED_BYTE, bytes)
  stage.drop(sheet)
  return bytes
}

function picture(bytes, width, height) {
  const canvas = Object.assign(document.createElement('canvas'), { width, height })
  const data = new ImageData(new Uint8ClampedArray(bytes), width, height)
  for (let at = 3; at < data.data.length; at += 4) data.data[at] = 255
  canvas.getContext('2d').putImageData(data, 0, 0)
  return canvas.toDataURL('image/png')
}

/**
 * With `show`, both and their difference as PNG. With `moves`, as it is after so many seconds,
 * and with `hover`, with the pointer over the layer of that name, where a shot has it.
 */
window.compare = async ({ design, page: at, scale, png, show, moves, hover }) => {
  stage ??= new Stage(document.querySelector('canvas'), () => {})
  await start()
  const { manifest } = await (await fetch(`/api/designs/${design}`)).json()
  const blob = (hash) => `/api/designs/${design}/blobs/${hash}`
  const opened = performance.now()
  const page = new Page(await (await fetch(blob(manifest.pages[at].pack))).arrayBuffer())
  const scene = new Scene(stage, page)
  const media = new Media(stage, () => {})
  media.sources = new Map(manifest.media.map(({ name, hash, type }) => [name.split('/')[1], { url: blob(hash), type }]))
  media.emoji(page.emoji)
  page.live()
  const { parent, box, name } = page.head.layers
  const over = box.slice(name.indexOf(hover) * 4)
  const pointer = hover ? { x: over[0] + (over[2] - over[0]) * 0.72, y: over[1] + (over[3] - over[1]) * 0.3 } : null
  const { now } = performance
  for (let frame = 0; frame <= (moves ?? 0) * 60; frame++) {
    performance.now = () => opened + (frame * 1000) / 60
    page.step(pointer, false, [-1e9, -1e9, 1e9, 1e9], false, moves === undefined)
  }
  delete performance.now
  if (performance.now !== now) throw new Error('the clock did not come back')
  scene.pose(page.parts().poses, moves ?? 4)
  const tops = parent.flatMap((parent, at) => (parent < 0 ? [box.slice(at * 4, at * 4 + 4)] : []))
  const [x0, y0] = [0, 1].map((side) => Math.min(...tops.map((box) => box[side])))
  const everywhere = [-1e9, -1e9, 1e9, 1e9]
  media.want(scene, everywhere, 1e9, true)
  await until(() => media.waits === 0, 'pictures')
  const native = await read(png)
  const { width, height } = native
  const zoom = Math.min(scale, 16384 / Math.max(...[2, 3].map((side) => Math.max(...tops.map((box) => box[side])) - [x0, y0][side - 2]), 1))
  const camera = { x: -x0 * zoom, y: -y0 * zoom, zoom }
  let sheet
  const draw = () => {
    if (sheet) stage.drop(sheet)
    sheet = stage.take(width, height)
    stage.draw(scene, { camera, clear: page.head.background, pictures: media.get, to: sheet })
  }
  draw()
  await until(() => !scene.waits, 'programs')
  draw()
  const ours = pixels(sheet)
  let [most, sum, over8, over16] = [0, 0, 0, 0]
  const off = new Uint8Array(show ? ours.length : 0)
  for (let pixel = 0; pixel < ours.length; pixel += 4) {
    let far = 0
    for (let channel = 0; channel < 4; channel++) {
      const away = Math.abs(ours[pixel + channel] - native.bytes[pixel + channel])
      sum += away
      if (away > far) far = away
      if (show && channel < 3) off[pixel + channel] = Math.min(away * 8, 255)
    }
    if (far > most) most = far
    if (far > 8) over8++
    if (far > 16) over16++
  }
  const failed = scene.programs.flatMap((slot) => (slot.made.includes('failed') ? [slot.told.name] : []))
  const error = stage.gl.getError()
  const made = { name: page.head.name, width, height, zoom, mean: sum / ours.length, most, over8: over8 / (ours.length / 4), over16: over16 / (ours.length / 4), failed, missing: [...media.missing], error }
  media.close()
  scene.close()
  page.close()
  if (show) Object.assign(made, { ours: picture(ours, width, height), native: picture(native.bytes, width, height), off: picture(off, width, height) })
  return made
}
window.ready = true
