// @ts-check
// Draws a page as `crates/app/src/stage.rs` does: most of it in a few calls, and apart what one
// call cannot do, which are layers blurred, blended or filtered whole, glass, and programs.

import { CLIP, POSE, PRIM, isOurs } from './core.js'
import { BLUR, COVER, LATTICE, plain, programmed, vertex } from './shader.js'

/**
 * Where the page sits on a target: its corner in pixels, and pixels per unit.
 * @typedef {{ x: number, y: number, zoom: number }} Camera
 * @typedef {{ texture: WebGLTexture, frame: WebGLFramebuffer, width: number, height: number, levels: number, used: number }} Sheet
 * A sheet, and the part of the page or of the target that it covers.
 * @typedef {{ sheet: Sheet, region: number[] }} Made
 * A target, how the page lies on it and, for a layer drawn apart, where its pose begins.
 * @typedef {{ frame: WebGLFramebuffer | null, width: number, height: number, camera: Camera, apart: number, flip: boolean }} Place
 * @typedef {{ program: WebGLProgram, places: Map<string, WebGLUniformLocation | null>, stamp: number }} Linked
 * @typedef {{ size: [number, number], origin: [number, number], hand: [number, number], agent: number[], dense: number, time: number, pale: boolean }} Lattice
 * @typedef {{ texture: WebGLTexture, width: number, height: number, still?: boolean }} Picture
 * @typedef {import('./core.js').Program} Program
 * @typedef {import('./core.js').Cut} Cut
 */

/** The sharpest a blur is worked out: past this many pixels, half as many show the same. */
const FINEST = 6
/** The largest side of a layer drawn apart, in pixels. */
const LARGEST = 4096
/** Sizes go in steps, so that a pan finds the sheets of the last frame. */
const STEP = 64
/** How many frames a sheet waits to be used again. */
const PATIENCE = 90
/** Where each texture is bound. */
const UNIT = { prims: 0, clips: 1, words: 2, poses: 3, picture: 4, layer: 5, under: 6, there: 7 }
const REST = Float32Array.of(1, 0, 0, 0, 0, 1, 0, 1, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0.5, 0.5, 0, 0)

const floats = new Float32Array(1)
const bits = new Uint32Array(floats.buffer)
const float = (/** @type {number} */ word) => ((bits[0] = word), floats[0])
const clamp = (/** @type {number} */ value, /** @type {number} */ low, /** @type {number} */ high) => Math.min(Math.max(value, low), high)
const grown = (/** @type {number[]} */ [x0, y0, x1, y1], /** @type {number} */ by) => [x0 - by, y0 - by, x1 + by, y1 + by]

/** Where a point is after three columns of a pose. */
function placed(/** @type {Float32Array} */ m, /** @type {number} */ from, /** @type {number} */ x, /** @type {number} */ y) {
  const far = Math.max(m[from + 2] * x + m[from + 6] * y + m[from + 10], 1e-6)
  return [(m[from] * x + m[from + 4] * y + m[from + 8]) / far, (m[from + 1] * x + m[from + 5] * y + m[from + 9]) / far]
}

/** The box around another that is turned as a primitive says. */
function around(/** @type {Uint32Array} */ prims, /** @type {number} */ at, /** @type {number[]} */ [x0, y0, x1, y1]) {
  const [a, b, c, d, x, y] = [0, 1, 2, 3, 12, 13].map((word) => float(prims[at + word]))
  const xs = [a * x0 + c * y0, a * x1 + c * y0, a * x0 + c * y1, a * x1 + c * y1].map((value) => value + x)
  const ys = [b * x0 + d * y0, b * x1 + d * y0, b * x0 + d * y1, b * x1 + d * y1].map((value) => value + y)
  return [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)]
}

/** A program on its way to the GPU: both of its pipelines, each made when first asked for. */
class Slot {
  /** @param {Stage} stage @param {Program} told */
  constructor(stage, told) {
    this.stage = stage
    this.told = told
    this.trusted = isOurs(told.source)
    /** @type {(Linked | 'made' | 'failed' | undefined)[]} */
    this.made = []
  }

  /** The pipeline once it is ready. */
  get(/** @type {boolean} */ blends) {
    if (!this.trusted && this.stage.wary || this.stage.waryOfAll) return null
    const at = +blends
    if (!this.made[at]) {
      this.made[at] = 'made'
      this.stage.compile(vertex, programmed(this.told, blends), (linked) => (this.made[at] = linked ?? 'failed'))
    }
    const made = this.made[at]
    return typeof made === 'object' ? made : null
  }

  get waits() {
    return this.made.includes('made')
  }
}

/** A page on the GPU. */
export class Scene {
  /** @param {Stage} stage @param {import('./core.js').Page} page */
  constructor(stage, page) {
    const { gl } = stage
    const { prims, clips, words } = page.parts()
    this.stage = stage
    this.count = prims.length / PRIM
    this.prims = stage.table(gl.RGBA32UI, 256 * (PRIM / 4), prims)
    this.clips = stage.table(gl.RGBA32UI, 256 * (CLIP / 4), clips)
    this.words = stage.table(gl.RGBA32UI, 1024, words)
    this.poses = stage.table(gl.RGBA32F, 128 * (POSE / 4), REST)
    /** The poses of the last frame, as numbers. */
    this.now = REST
    this.time = 4
    const { cuts, programs, images } = page.head
    this.cuts = cuts
    this.programs = programs.map((told) => stage.learn(told))
    this.images = images
    /** Every primitive that is a picture: its place in the list, which picture, and whether it repeats. @type {{ at: number, image: number, tiled: boolean }[]} */
    this.pictured = []
    /** How large each picture is drawn, in units of the page, and where. */
    this.shown = images.map(() => ({ side: 0, places: /** @type {number[][]} */ ([]) }))
    for (let at = 0, word = 0; at < this.count; at++, word += PRIM) {
      if (prims[word + 21] !== 2) continue
      const head = prims[word + 16]
      const [image, fit, w, h] = [words[head], words[head + 1], float(words[head + 2]), float(words[head + 3])]
      if (!this.shown[image]) continue
      this.pictured.push({ at, image, tiled: fit === 3 })
      const [a, b, c, d] = [0, 1, 2, 3].map((part) => float(prims[word + part]))
      this.shown[image].side = Math.max(this.shown[image].side, w * Math.hypot(a, b), h * Math.hypot(c, d))
      this.shown[image].places.push(around(prims, word, [0, 0, w, h]))
    }
    /** What each primitive that blends covers, and its pose, for a copy of what is under it. @type {Map<number, { box: number[], pose: number }>} */
    this.reach = new Map()
    for (const cut of cuts) {
      for (let at = cut.from; cut.blend && cut.what !== 'layer' && at < Math.min(cut.to, this.count); at++) {
        const word = at * PRIM
        const [kind, clip] = [prims[word + 17] & 255, prims[word + 19]]
        let box = [4, 5, 6, 7].map((part) => float(prims[word + part]))
        const [first, second] = [float(prims[word + 14]), float(prims[word + 15])]
        if (kind === 1 || kind === 5) box = grown(box, Math.max(second, 0))
        if (kind === 3) box = grown(box, first * 3)
        if (kind === 4 && clip * CLIP < clips.length) {
          const shows = [12, 13, 14, 15].map((part) => float(clips[clip * CLIP + part]))
          box = [Math.min(box[0], shows[0]), Math.min(box[1], shows[1]), Math.max(box[2], shows[2]), Math.max(box[3], shows[3])]
        }
        this.reach.set(at, { box: around(prims, word, box), pose: prims[word + 22] })
      }
    }
  }

  /** Takes the poses of a frame. */
  pose(/** @type {Float32Array} */ poses, /** @type {number} */ time) {
    this.now = poses.slice()
    this.time = time
    const { gl } = this.stage
    const wide = 128 * (POSE / 4)
    const rows = Math.ceil(poses.length / 4 / wide)
    if (this.poses.rows < rows) {
      gl.deleteTexture(this.poses.texture)
      this.poses = this.stage.table(gl.RGBA32F, wide, poses)
    } else this.stage.write(this.poses, poses)
  }

  /** Where what a cut draws is made by a program that asks for something, on the page. */
  *asking(/** @type {(program: Program) => boolean} */ asks) {
    for (const cut of this.cuts) {
      const program = cut.program == null ? undefined : this.programs[cut.program]
      if (program && asks(program.told)) yield cut.place
    }
  }

  /** Whether a program that changes by itself shows in a part of the page. */
  runs(/** @type {number[]} */ [x0, y0, x1, y1]) {
    for (const [left, top, right, bottom] of this.asking((program) => program.time)) if (left < x1 && right > x0 && top < y1 && bottom > y0) return true
    return false
  }

  /** Whether one of its programs is still on its way. */
  get waits() {
    return this.programs.some((slot) => slot.waits)
  }

  close() {
    const { gl } = this.stage
    for (const { texture } of [this.prims, this.clips, this.words, this.poses]) gl.deleteTexture(texture)
  }
}

export class Stage {
  /** Every program met, by its text. @type {Map<string, Slot>} */ slots
  /** @type {{ program: WebGLProgram, done: (linked: Linked | null) => void }[]} */ linking
  /** @type {Sheet[]} */ free
  /** @type {number} */ frame
  /** Goes up with every change of the view. @type {number} */ stamp
  /** What the shaders are told of the target. @type {Record<string, any>} */ view
  /** What is drawn on. @type {WebGLFramebuffer | null} */ bound
  /** Shown for a picture until it is there. @type {Picture} */ blank
  /** @type {WebGLSampler} */ smooth
  /** @type {WebGLSampler} */ tiled
  /** The pipelines that are ours. @type {Record<'usual' | 'points' | 'blending' | 'blur', () => Linked | null>} */ ours
  /** The sheet a page is drawn on before the canvas, where something looks at what is under it. @type {Sheet | null} */ whole

  /**
   * @param {HTMLCanvasElement} canvas
   * @param {() => void} wake told when a program is ready
   */
  constructor(canvas, wake) {
    const gl = canvas.getContext('webgl2', { alpha: false, antialias: false, depth: false, stencil: false, powerPreference: 'high-performance' })
    if (!gl) throw new Error('This browser does not draw with WebGL 2: turn on its graphics acceleration, or use another')
    this.canvas = canvas
    this.gl = gl
    this.wake = wake
    /** After the GPU was lost, programs that are not ours are left out, and after that all. */
    this.wary = false
    this.waryOfAll = false
    /** How many frames were drawn. */
    this.frames = 0
    this.begin()
  }

  /** Makes what every page needs. Also after the GPU was lost: all that was on it is gone. */
  begin() {
    const { gl } = this
    this.slots = new Map()
    this.linking = []
    this.free = []
    this.frame = 0
    this.stamp = 0
    this.bound = null
    this.view = {}
    this.parallel = gl.getExtension('KHR_parallel_shader_compile')
    const sharp = gl.getExtension('EXT_texture_filter_anisotropic')
    this.largest = gl.getParameter(gl.MAX_TEXTURE_SIZE)
    const sampler = (/** @type {number} */ wrap, anisotropic = false) => {
      const made = /** @type {WebGLSampler} */ (gl.createSampler())
      gl.samplerParameteri(made, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR)
      gl.samplerParameteri(made, gl.TEXTURE_MAG_FILTER, gl.LINEAR)
      gl.samplerParameteri(made, gl.TEXTURE_WRAP_S, wrap)
      gl.samplerParameteri(made, gl.TEXTURE_WRAP_T, wrap)
      if (sharp && anisotropic) gl.samplerParameterf(made, sharp.TEXTURE_MAX_ANISOTROPY_EXT, 4)
      return made
    }
    this.smooth = sampler(gl.CLAMP_TO_EDGE, true)
    this.tiled = sampler(gl.REPEAT)
    const edge = sampler(gl.CLAMP_TO_EDGE)
    for (const unit of [UNIT.layer, UNIT.under, UNIT.there]) gl.bindSampler(unit, edge)
    gl.bindVertexArray(gl.createVertexArray())
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4)
    this.blank = this.picture(1, 1, false)
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, Uint8Array.of(58, 58, 60, 255))
    // All at once: the browser makes them side by side.
    this.ours = {
      usual: this.first(vertex, plain(false)),
      points: this.first(LATTICE[0], LATTICE[1]),
      blending: this.first(vertex, plain(true)),
      blur: this.first(COVER, BLUR),
    }
    this.whole = null
  }

  // PIPELINES

  link(/** @type {string} */ vertex, /** @type {string} */ fragment) {
    const { gl } = this
    const program = /** @type {WebGLProgram} */ (gl.createProgram())
    for (const [type, text] of /** @type {const} */ ([[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]])) {
      const shader = /** @type {WebGLShader} */ (gl.createShader(type))
      gl.shaderSource(shader, text)
      gl.compileShader(shader)
      gl.attachShader(program, shader)
      gl.deleteShader(shader)
    }
    gl.linkProgram(program)
    return program
  }

  /** @returns {Linked | null} */
  linked(/** @type {WebGLProgram} */ program) {
    const { gl } = this
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      const said = (gl.getAttachedShaders(program) ?? []).map((shader) => gl.getShaderInfoLog(shader)).join('') || gl.getProgramInfoLog(program)
      if (!gl.isContextLost()) console.warn('A shader does not compile here, so its colors are drawn at a slant:\n' + said)
      gl.deleteProgram(program)
      return null
    }
    const linked = { program, places: new Map(), stamp: -1 }
    gl.useProgram(program)
    for (const [name, unit] of Object.entries(UNIT)) gl.uniform1i(this.at(linked, `fp_${name}`), unit)
    return linked
  }

  /** One of ours, waited for when it is first used. */
  first(/** @type {string} */ vertex, /** @type {string} */ fragment) {
    const program = this.link(vertex, fragment)
    /** @type {Linked | null | undefined} */
    let made
    return () => (made ??= this.linked(program))
  }

  /** Makes a pipeline while the page goes on. */
  compile(/** @type {string} */ vertex, /** @type {string} */ fragment, /** @type {(linked: Linked | null) => void} */ done) {
    this.linking.push({ program: this.link(vertex, fragment), done })
    if (this.linking.length === 1) this.look()
  }

  /** Looks now and then at those under way. */
  look() {
    const { gl, parallel, linking } = this
    setTimeout(() => {
      if (linking !== this.linking || gl.isContextLost()) return
      const ready = linking.filter(({ program }) => !parallel || gl.getProgramParameter(program, parallel.COMPLETION_STATUS_KHR))
      this.linking = linking.filter((one) => !ready.includes(one))
      for (const { program, done } of ready) done(this.linked(program))
      if (ready.length) this.wake()
      if (this.linking.length) this.look()
    }, 8)
  }

  /** A program of a page: the same one is made once. */
  learn(/** @type {Program} */ told) {
    const key = [told.toy, told.numbers, told.source].join('\n')
    const slot = this.slots.get(key) ?? new Slot(this, told)
    this.slots.set(key, slot)
    return slot
  }

  at(/** @type {Linked} */ linked, /** @type {string} */ name) {
    const known = linked.places.get(name)
    if (known !== undefined) return known
    const place = this.gl.getUniformLocation(linked.program, name)
    linked.places.set(name, place)
    return place
  }

  /** Takes a pipeline, and tells it of the view if that is not as it was. */
  use(/** @type {Linked} */ linked) {
    const { gl, view } = this
    gl.useProgram(linked.program)
    if (linked.stamp === this.stamp) return
    linked.stamp = this.stamp
    const at = (/** @type {string} */ name) => this.at(linked, `fp_${name}`)
    for (const name of ['target', 'scale', 'offset', 'origin']) gl.uniform2fv(at(name), view[name])
    for (const name of ['region', 'below', 'place']) gl.uniform4fv(at(name), view[name])
    for (const name of ['zoom', 'fade', 'now']) gl.uniform1f(at(name), view[name])
    for (const name of ['undo', 'redo']) gl.uniform4fv(at(name), view[name])
    for (const name of ['flip', 'turned']) gl.uniform1i(at(name), +view[name])
  }

  /** Changes something of the view. */
  tell(/** @type {Record<string, any>} */ news) {
    Object.assign(this.view, news)
    this.stamp++
  }

  // TEXTURES

  /** Words as a texture, `wide` texels in a row. */
  table(/** @type {number} */ format, /** @type {number} */ wide, /** @type {Uint32Array | Float32Array} */ data) {
    const { gl } = this
    const rows = Math.max(Math.ceil(data.length / 4 / wide), 1)
    if (rows > this.largest) throw new Error('This page is too large for the graphics of this device')
    const table = { texture: /** @type {WebGLTexture} */ (gl.createTexture()), wide, rows }
    gl.activeTexture(gl.TEXTURE0)
    gl.bindTexture(gl.TEXTURE_2D, table.texture)
    gl.texStorage2D(gl.TEXTURE_2D, 1, format, wide, rows)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST)
    this.write(table, data)
    return table
  }

  write(/** @type {{ texture: WebGLTexture, wide: number }} */ { texture, wide }, /** @type {Uint32Array | Float32Array} */ data) {
    const { gl } = this
    const [format, type] = data instanceof Float32Array ? [gl.RGBA, gl.FLOAT] : [gl.RGBA_INTEGER, gl.UNSIGNED_INT]
    const whole = Math.floor(data.length / 4 / wide)
    const rest = data.subarray(whole * wide * 4)
    gl.activeTexture(gl.TEXTURE0)
    gl.bindTexture(gl.TEXTURE_2D, texture)
    // Straight from the memory of Rust, but for the last row, which may end within a texel.
    if (whole) gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, wide, whole, format, type, data)
    if (rest.length) {
      const texels = Math.ceil(rest.length / 4)
      const padded = data instanceof Float32Array ? new Float32Array(texels * 4) : new Uint32Array(texels * 4)
      padded.set(rest)
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, whole, texels, 1, format, type, padded)
    }
  }

  /** An empty texture for a picture, left bound; with `small`, room for its smaller copies. */
  picture(/** @type {number} */ width, /** @type {number} */ height, /** @type {boolean} */ small) {
    const { gl } = this
    const texture = /** @type {WebGLTexture} */ (gl.createTexture())
    gl.activeTexture(gl.TEXTURE0 + UNIT.picture)
    gl.bindTexture(gl.TEXTURE_2D, texture)
    gl.texStorage2D(gl.TEXTURE_2D, small ? Math.floor(Math.log2(Math.max(width, height))) + 1 : 1, gl.RGBA8, width, height)
    return { texture, width, height }
  }

  /** @param {ImageBitmap | HTMLVideoElement} image */
  paint(/** @type {Picture} */ { texture }, image, /** @type {boolean} */ small) {
    const { gl } = this
    gl.activeTexture(gl.TEXTURE0 + UNIT.picture)
    gl.bindTexture(gl.TEXTURE_2D, texture)
    // Only here: with it on, Chrome never comes back from an upload of plain numbers.
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true)
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, image)
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false)
    if (small) gl.generateMipmap(gl.TEXTURE_2D)
  }

  /** A sheet to draw on, of the last frames or new. @returns {Sheet} */
  take(/** @type {number} */ width, /** @type {number} */ height, small = false) {
    const { gl } = this
    const levels = small ? Math.floor(Math.log2(Math.max(width, height))) + 1 : 1
    const known = this.free.findIndex((sheet) => sheet.width === width && sheet.height === height && sheet.levels === levels)
    if (known >= 0) return this.free.splice(known, 1)[0]
    const texture = /** @type {WebGLTexture} */ (gl.createTexture())
    const frame = /** @type {WebGLFramebuffer} */ (gl.createFramebuffer())
    gl.activeTexture(gl.TEXTURE0 + UNIT.there)
    gl.bindTexture(gl.TEXTURE_2D, texture)
    gl.texStorage2D(gl.TEXTURE_2D, levels, gl.RGBA8, width, height)
    gl.bindFramebuffer(gl.FRAMEBUFFER, frame)
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texture, 0)
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.bound)
    gl.bindTexture(gl.TEXTURE_2D, this.blank.texture)
    return { texture, frame, width, height, levels, used: 0 }
  }

  give(/** @type {Sheet | undefined | null} */ sheet) {
    if (sheet) this.free.push(Object.assign(sheet, { used: this.frame }))
  }

  drop(/** @type {Sheet} */ sheet) {
    if (this.bound === sheet.frame) this.gl.bindFramebuffer(this.gl.FRAMEBUFFER, (this.bound = null))
    this.gl.deleteTexture(sheet.texture)
    this.gl.deleteFramebuffer(sheet.frame)
  }

  see(/** @type {number} */ unit, /** @type {WebGLTexture} */ texture) {
    const { gl } = this
    gl.activeTexture(gl.TEXTURE0 + unit)
    gl.bindTexture(gl.TEXTURE_2D, texture)
  }

  // A FRAME

  /**
   * Clears the canvas, or a sheet, and draws a page on it.
   * @param {Scene | null} scene
   * @param {{ camera: Camera, clear: number[], pictures: (name: string) => Picture | undefined, lattice?: Lattice, to?: Sheet, spans?: [number, number][] }} how
   */
  draw(scene, { camera, clear, pictures, lattice, to, spans }) {
    const { gl } = this
    this.frame++
    this.frames++
    this.free = this.free.filter((sheet) => sheet.used + PATIENCE > this.frame || void this.drop(sheet))
    const [width, height] = to ? [to.width, to.height] : [gl.drawingBufferWidth, gl.drawingBufferHeight]
    const show = scene && new Show(this, scene, pictures, lattice)
    const looks = show?.looks({ frame: null, width, height, camera, apart: -1, flip: true })
    if (this.whole && (this.whole.width !== width || this.whole.height !== height || !looks)) {
      this.give(this.whole)
      this.whole = null
    }
    const sheet = to ?? (looks ? (this.whole ??= this.take(width, height)) : null)
    /** @type {Place} */
    const place = { frame: sheet?.frame ?? null, width, height, camera, apart: -1, flip: !sheet }
    if (show) show.draw(place, spans ?? [[0, show.scene.count]], clear)
    else {
      this.pass(place, clear)
      if (lattice) this.dots(lattice, place)
    }
    if (sheet && !to) {
      gl.bindFramebuffer(gl.READ_FRAMEBUFFER, sheet.frame)
      gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, null)
      gl.blitFramebuffer(0, 0, width, height, 0, height, width, 0, gl.COLOR_BUFFER_BIT, gl.NEAREST)
    }
  }

  /** Begins to draw on a target, cleared or over what is there. */
  pass(/** @type {{ frame: WebGLFramebuffer | null, width: number, height: number }} */ { frame, width, height }, /** @type {number[] | null} */ clear) {
    const { gl } = this
    // None of what is drawn on may be looked at.
    for (const unit of [UNIT.layer, UNIT.under, UNIT.there]) this.see(unit, this.blank.texture)
    gl.bindFramebuffer(gl.FRAMEBUFFER, (this.bound = frame))
    gl.viewport(0, 0, width, height)
    if (!clear) return
    gl.clearColor(clear[0], clear[1], clear[2], clear[3])
    gl.clear(gl.COLOR_BUFFER_BIT)
  }

  /** Colors that carry their alpha, one over the other. */
  over(/** @type {boolean} */ on) {
    const { gl } = this
    if (!on) return gl.disable(gl.BLEND)
    gl.enable(gl.BLEND)
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA)
  }

  /** The points behind the page. */
  dots(/** @type {Lattice} */ { size, origin, hand, agent, dense, time, pale }, /** @type {Place} */ place) {
    const { gl } = this
    const linked = this.ours.points()
    if (!linked) return
    this.over(true)
    gl.useProgram(linked.program)
    gl.uniform2f(this.at(linked, 'size'), size[0], size[1])
    gl.uniform2f(this.at(linked, 'origin'), origin[0], origin[1])
    gl.uniform2f(this.at(linked, 'hand'), hand[0], hand[1])
    gl.uniform4fv(this.at(linked, 'agent'), agent)
    gl.uniform1f(this.at(linked, 'dense'), dense)
    gl.uniform1f(this.at(linked, 'time'), time)
    gl.uniform1i(this.at(linked, 'flip'), +place.flip)
    gl.uniform1i(this.at(linked, 'pale'), +pale)
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, (Math.ceil(size[0] / 24) + 1) * (Math.ceil(size[1] / 24) + 1))
  }
}

/** One page on its way to a target. */
class Show {
  /** @param {Stage} stage @param {Scene} scene @param {(name: string) => Picture | undefined} pictures @param {Lattice} [lattice] */
  constructor(stage, scene, pictures, lattice) {
    this.stage = stage
    this.scene = scene
    this.poses = scene.now
    this.pictures = scene.images.map((name) => pictures(name)?.texture ?? stage.blank.texture)
    this.lattice = lattice
  }

  /** Whether some of what shows has to see what is on the target. */
  looks(/** @type {Place} */ place) {
    return this.scene.cuts.some((cut) => (cut.what === 'layer' ? this.isApart(cut) && (cut.program != null || cut.apart) : true) && this.shows(place, cut))
  }

  /** The box of the page's `rect` on a target, in pixels, wherever it lies. */
  box(/** @type {Place} */ place, /** @type {number[]} */ [x0, y0, x1, y1], /** @type {number} */ pose) {
    const { camera, apart } = place
    const box = [Infinity, Infinity, -Infinity, -Infinity]
    for (let corner = 0; corner < 4; corner++) {
      let at = [corner & 1 ? x1 : x0, corner & 2 ? y1 : y0]
      if (pose) at = placed(this.poses, pose * POSE, at[0], at[1])
      if (apart >= 0) at = placed(this.poses, apart + 12, at[0], at[1])
      const [x, y] = [at[0] * camera.zoom + camera.x, at[1] * camera.zoom + camera.y]
      box[0] = Math.min(box[0], x)
      box[1] = Math.min(box[1], y)
      box[2] = Math.max(box[2], x)
      box[3] = Math.max(box[3], y)
    }
    return box
  }

  /** The same, as far as it lies on the target; null if less than a pixel does. */
  pixels(/** @type {Place} */ place, /** @type {number[]} */ rect, /** @type {number} */ pose) {
    const [x0, y0, x1, y1] = this.box(place, rect, pose)
    const [left, right] = [clamp(x0, 0, place.width), clamp(x1, 0, place.width)]
    const [top, bottom] = [clamp(y0, 0, place.height), clamp(y1, 0, place.height)]
    return right - left >= 1 && bottom - top >= 1 ? [left, top, right, bottom] : null
  }

  /** Whether some of a cut may be on the target. */
  shows(/** @type {Place} */ place, /** @type {Cut} */ cut) {
    const [x0, y0, x1, y1] = this.box(place, cut.what === 'layer' ? grown(cut.place, this.blurOf(cut) * 3) : cut.place, cut.what === 'layer' ? cut.on ?? 0 : cut.pose)
    // What blends one by one may cast further than its box: `reach` says how far.
    const more = cut.what === 'blend' ? Infinity : 2
    return x1 > -more && y1 > -more && x0 < place.width + more && y0 < place.height + more
  }

  /** The blur a layer has now, in units of the page. */
  blurOf(/** @type {Cut} */ cut) {
    return cut.own ? this.poses[(cut.on ?? 0) * POSE + 3] || 0 : cut.blur ?? 0
  }

  isApart(/** @type {Cut} */ cut) {
    return !cut.onlyBlur || this.blurOf(cut) > 0.01
  }

  isFlat(/** @type {number} */ from) {
    return REST.every((value, at) => at > 11 || at % 4 === 3 || this.poses[from + at] === value)
  }

  /** Tells the shaders how the page lies on a target. */
  tell(/** @type {Place} */ { width, height, camera, apart, flip }) {
    const [x, y, zoom] = [camera.x, camera.y, camera.zoom]
    const turned = apart >= 0 && !this.isFlat(apart)
    const still = REST.subarray(0, 12)
    this.stage.tell({
      target: [width, height],
      flip,
      // On a sheet the first row is on top: clip space goes down there.
      scale: [(zoom * 2) / width, (zoom * 2) / height],
      offset: [(x * 2) / width - 1, (y * 2) / height - 1],
      origin: [x, y],
      zoom,
      fade: apart >= 0 ? 1 / Math.max(this.poses[apart + 7], 1e-3) : 1,
      undo: turned ? this.poses.subarray(apart + 12, apart + 24) : still,
      redo: turned ? this.poses.subarray(apart, apart + 12) : still,
      turned,
      region: [0, 0, 1, 1],
      below: [0, 0, 1, 1],
      place: [0, 0, 0, 0],
      now: this.scene.time,
    })
  }

  /** Binds the page again after another target was drawn on. */
  bind() {
    const { stage, scene } = this
    stage.see(UNIT.prims, scene.prims.texture)
    stage.see(UNIT.clips, scene.clips.texture)
    stage.see(UNIT.words, scene.words.texture)
    stage.see(UNIT.poses, scene.poses.texture)
    stage.over(true)
  }

  /** @param {Place} place @param {[number, number][]} spans @param {number[]} clear */
  draw(place, spans, clear) {
    const { stage, scene } = this
    const { cuts } = scene
    // Layers come first, each on a sheet of its own.
    /** @type {Map<number, Made | null>} */
    const layers = new Map()
    for (let at = 0; at < cuts.length; ) {
      const cut = cuts[at++]
      if (cut.what !== 'layer' || !spans.some(([from, to]) => from <= cut.from && cut.to <= to) || !this.isApart(cut)) continue
      layers.set(at - 1, this.apart(place, at - 1))
      while (at < cuts.length && cuts[at].from < cut.to) at++
    }
    stage.pass(place, clear)
    if (this.lattice && place.apart < 0) stage.dots(this.lattice, place)
    this.bind()
    this.tell(place)
    for (const [start, end] of spans) {
      let from = start
      let at = cuts.findIndex((cut) => cut.from >= start)
      while (at >= 0 && at < cuts.length && cuts[at].from < end) {
        const cut = cuts[at]
        this.plain(from, cut.from)
        at++
        from = cut.to
        if (cut.what === 'layer') {
          const made = layers.get(at - 1)
          if (made === undefined) {
            // Without a blur there is nothing to it but what it holds.
            from = cut.from + 1
            continue
          }
          for (const glass of this.glass(at - 1)) this.look(place, glass)
          while (at < cuts.length && cuts[at].from < cut.to) at++
          if (made) this.put(place, cut, made)
        } else if (cut.what === 'blend') this.with(place, null, true, cut.from, cut.to)
        else this.look(place, at - 1)
      }
      this.plain(from, end)
    }
    for (const made of layers.values()) stage.give(made?.sheet)
  }

  /** Puts a layer drawn apart on the target. */
  put(/** @type {Place} */ place, /** @type {Cut} */ cut, /** @type {Made} */ { sheet, region }) {
    const { stage, scene } = this
    const program = cut.program == null ? null : scene.programs[cut.program]
    const under = program?.told.behind ? this.under(place, cut.place, cut.on ?? 0, 0) : null
    stage.tell({ region })
    stage.see(UNIT.layer, sheet.texture)
    scene.reach.set(cut.from, { box: [region[0], region[1], region[0] + region[2], region[1] + region[3]], pose: cut.pose })
    this.with(place, program, !!cut.apart, cut.from, cut.from + 1)
    stage.see(UNIT.layer, stage.blank.texture)
    stage.give(under?.sheet)
  }

  /** Draws a program, or what is behind a layer, out of focus. */
  look(/** @type {Place} */ place, /** @type {number} */ at) {
    const { stage, scene } = this
    const cut = scene.cuts[at]
    if (!this.shows(place, cut)) return
    if (cut.what === 'program') {
      const program = scene.programs[cut.program ?? 0]
      const under = program?.told.behind ? this.under(place, cut.place, cut.pose, 0) : null
      this.with(place, program ?? null, cut.blend, cut.from, cut.to)
      stage.give(under?.sheet)
    } else if (cut.what === 'behind') {
      const under = this.under(place, cut.place, cut.pose, cut.blur ?? 0)
      if (under) this.plain(cut.from, cut.to)
      stage.give(under?.sheet)
    }
  }

  /** Whether what a cut draws is made of what lies under it. */
  seesBehind(/** @type {Cut} */ cut) {
    return cut.what === 'behind' || (cut.what === 'program' && !!this.scene.programs[cut.program ?? 0]?.told.behind)
  }

  /**
   * The glass a layer apart is itself made of. On its own sheet nothing is behind it, so it goes
   * on the target first, and the rest of the layer over it.
   */
  glass(/** @type {number} */ at) {
    const { cuts } = this.scene
    const layer = cuts[at]
    const own = []
    for (let next = at + 1; next < cuts.length && cuts[next].from < layer.to && this.seesBehind(cuts[next]) && cuts[next].pose === layer.on; next++) own.push(next)
    return own
  }

  /** Draws a layer on a sheet of its own, as large as what shows of it. @returns {Made | null} */
  apart(/** @type {Place} */ place, /** @type {number} */ at) {
    const { stage, scene, poses } = this
    const cut = scene.cuts[at]
    const on = (cut.on ?? 0) * POSE
    if (on >= poses.length || (cut.own && poses[on + 7] <= 0.002)) return null
    const blur = this.blurOf(cut)
    const whole = grown(cut.place, blur * 3)
    const seen = this.pixels(place, whole, cut.on ?? 0)
    if (!seen) return null
    const { camera } = place
    const flat = place.apart >= 0 ? REST.every((_, part) => part > 11 || poses[place.apart + part] === poses[on + part]) : !cut.on || this.isFlat(on)
    // As sharp as it is seen, and with a wide blur far less.
    const large = Math.max(Math.hypot(poses[on], poses[on + 1]), Math.hypot(poses[on + 4], poses[on + 5]))
    let zoom = camera.zoom * (flat ? 1 : clamp(large, 0.25, 3))
    while (blur * zoom > FINEST) zoom /= 2
    let around = whole
    if (flat && cut.program == null) {
      // Only what is on the target, with what its blur takes from around it.
      const [x0, y0] = [0, 1].map((side) => (seen[side] - (side ? camera.y : camera.x)) / camera.zoom - blur * 3)
      const [x1, y1] = [2, 3].map((side) => (seen[side] - (side === 3 ? camera.y : camera.x)) / camera.zoom + blur * 3)
      around = [Math.max(x0, whole[0]), Math.max(y0, whole[1]), Math.min(x1, whole[2]), Math.min(y1, whole[3])]
    }
    zoom = Math.min(zoom, LARGEST / Math.max(around[2] - around[0], around[3] - around[1], 1e-3))
    // On the grid of the target's own pixels, so nothing is resampled at rest.
    const [ox, oy] = flat ? [camera.x, camera.y] : [0, 0]
    const [left, top] = [Math.floor(around[0] * zoom + ox) - ox, Math.floor(around[1] * zoom + oy) - oy]
    const side = (/** @type {number} */ low, /** @type {number} */ high) => Math.max(Math.ceil((high - low + 1) / STEP), 1) * STEP
    const [width, height] = [side(left, around[2] * zoom), side(top, around[3] * zoom)]
    const region = [left / zoom, top / zoom, width / zoom, height / zoom]
    const sheet = stage.take(width, height)
    /** @type {[number, number][]} */
    const inside = []
    let from = cut.from + 1
    for (const glass of this.glass(at)) {
      inside.push([from, scene.cuts[glass].from])
      from = scene.cuts[glass].to
    }
    inside.push([from, cut.to])
    this.draw({ frame: sheet.frame, width, height, camera: { x: -left, y: -top, zoom }, apart: on, flip: false }, inside, [0, 0, 0, 0])
    if (blur * zoom <= 0.05) return { sheet, region }
    const [across, down] = [stage.take(width, height), stage.take(width, height)]
    this.smear(sheet, across, [1 / width, 0], blur * zoom, 0, true)
    this.smear(across, down, [0, 1 / height], blur * zoom, 0, true)
    stage.give(sheet)
    stage.give(across)
    return { sheet: down, region }
  }

  /** @param {Sheet} from @param {Sheet} to @param {[number, number]} along */
  smear(from, to, along, /** @type {number} */ deviation, /** @type {number} */ level, /** @type {boolean} */ open) {
    const { stage } = this
    const { gl } = stage
    const linked = stage.ours.blur()
    if (!linked) return
    stage.pass(to, null)
    stage.over(false)
    gl.useProgram(linked.program)
    stage.see(UNIT.layer, from.texture)
    gl.uniform1i(stage.at(linked, 'from'), UNIT.layer)
    gl.uniform2f(stage.at(linked, 'along'), along[0], along[1])
    gl.uniform1f(stage.at(linked, 'deviation'), deviation)
    gl.uniform1f(stage.at(linked, 'level'), level)
    gl.uniform1i(stage.at(linked, 'open'), +open)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
  }

  /** What is on the target now in a part of it, as a sheet that is bound. */
  copy(/** @type {number} */ unit, /** @type {Sheet} */ sheet, /** @type {number} */ x, /** @type {number} */ y, /** @type {number} */ width, /** @type {number} */ height) {
    const { gl } = this.stage
    this.stage.see(unit, sheet.texture)
    gl.copyTexSubImage2D(gl.TEXTURE_2D, 0, 0, 0, x, y, width, height)
  }

  /**
   * Takes what is on the target by now under a part of it, blurred by a deviation or, with none,
   * sharp and in every smaller size. Null if none of it shows.
   * @returns {Made | null}
   */
  under(/** @type {Place} */ place, /** @type {number[]} */ rect, /** @type {number} */ pose, /** @type {number} */ deviation) {
    const { stage } = this
    const { gl } = stage
    const { zoom } = place.camera
    const far = deviation * zoom
    const seen = this.pixels(place, rect, pose)
    if (!seen) return null
    // Room for what a blur, or glass, takes from around it.
    const more = deviation > 0 ? far * 3 : 96 * zoom
    const low = (/** @type {number} */ value) => Math.max(Math.floor((value - more) / STEP) * STEP, 0)
    const high = (/** @type {number} */ value, /** @type {number} */ limit) => Math.min(Math.ceil((value + more) / STEP) * STEP, limit)
    const [x, y] = [low(seen[0]), low(seen[1])]
    const [width, height] = [high(seen[2], place.width) - x, high(seen[3], place.height) - y]
    if (width < 1 || height < 1) return null
    const region = [x, y, width, height]
    let sheet = stage.take(width, height, true)
    this.copy(UNIT.under, sheet, x, y, width, height)
    if (sheet.levels > 1) gl.generateMipmap(gl.TEXTURE_2D)
    if (deviation > 0) {
      let [level, by] = [0, 1]
      while (far / by > FINEST && level < sheet.levels - 1) [level, by] = [level + 1, by * 2]
      const [w, h] = [Math.ceil(width / by), Math.ceil(height / by)]
      const [across, down] = [stage.take(w, h), stage.take(w, h)]
      this.smear(sheet, across, [1 / w, 0], far / by, level, false)
      this.smear(across, down, [0, 1 / h], far / by, 0, false)
      stage.give(sheet)
      stage.give(across)
      sheet = down
      // Back to the target, with what was seen on it.
      stage.pass(place, null)
      stage.over(true)
    }
    stage.tell({ below: region })
    stage.see(UNIT.under, sheet.texture)
    return { sheet, region }
  }

  /** Draws primitives as they come, one call for as many as show the same picture. */
  plain(/** @type {number} */ from, /** @type {number} */ to) {
    const usual = this.stage.ours.usual()
    if (usual) this.run(usual, from, to)
  }

  run(/** @type {Linked} */ linked, /** @type {number} */ from, /** @type {number} */ to) {
    const { stage, scene } = this
    const { gl } = stage
    to = Math.min(to, scene.count)
    if (from >= to) return
    stage.use(linked)
    const first = stage.at(linked, 'fp_first')
    const go = (/** @type {number} */ end) => {
      gl.uniform1i(first, from)
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, end - from)
      from = end
    }
    const { pictured } = scene
    let [low, high] = [0, pictured.length]
    while (low < high) {
      const middle = (low + high) >> 1
      if (pictured[middle].at < from) low = middle + 1
      else high = middle
    }
    /** @type {{ at: number, image: number, tiled: boolean } | null} */
    let last = null
    for (; low < pictured.length && pictured[low].at < to; low++) {
      const next = pictured[low]
      if (last && last.image === next.image && last.tiled === next.tiled) continue
      if (last) go(next.at)
      stage.see(UNIT.picture, this.pictures[next.image])
      gl.bindSampler(UNIT.picture, next.tiled ? stage.tiled : stage.smooth)
      last = next
    }
    go(to)
  }

  /** Draws with a program, or with what blends, which has to see what is there. */
  with(/** @type {Place} */ place, /** @type {Slot | null} */ program, /** @type {boolean} */ blends, /** @type {number} */ from, /** @type {number} */ to) {
    const { stage, scene } = this
    const linked = program?.get(blends) ?? (blends ? stage.ours.blending() : stage.ours.usual())
    if (!linked) return
    if (!blends) return this.run(linked, from, to)
    stage.over(false)
    // Those that do not touch go together: one sees nothing of the other.
    /** @type {number[][]} */
    let boxes = []
    let start = from
    const flush = (/** @type {number} */ end) => {
      if (boxes.length) {
        const [x0, y0] = [0, 1].map((side) => Math.min(...boxes.map((box) => box[side])))
        const [x1, y1] = [2, 3].map((side) => Math.max(...boxes.map((box) => box[side])))
        const room = (/** @type {number} */ side) => Math.ceil(side / (STEP * 4)) * STEP * 4
        const sheet = stage.take(room(x1 - x0), room(y1 - y0))
        this.copy(UNIT.there, sheet, x0, y0, x1 - x0, y1 - y0)
        stage.tell({ place: [x0, y0, 0, 0] })
        this.run(linked, start, end)
        stage.see(UNIT.there, stage.blank.texture)
        stage.give(sheet)
      }
      boxes = []
      start = end
    }
    for (let at = from; at < Math.min(to, scene.count); at++) {
      const { box: reach, pose } = scene.reach.get(at) ?? { box: [-1e9, -1e9, 1e9, 1e9], pose: 0 }
      const seen = this.pixels(place, grown(reach, 4 / place.camera.zoom), pose)
      if (!seen) {
        flush(at)
        start = at + 1
        continue
      }
      const box = [Math.floor(seen[0]), Math.floor(seen[1]), Math.ceil(seen[2]), Math.ceil(seen[3])]
      if (boxes.some((other) => box[0] < other[2] && box[2] > other[0] && box[1] < other[3] && box[3] > other[1])) flush(at)
      boxes.push(box)
    }
    flush(to)
    stage.over(true)
  }
}
