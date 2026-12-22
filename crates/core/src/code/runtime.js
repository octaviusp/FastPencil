/** What a canvas shows: the program, its colors, tokens as `var(--name)` too, and its own numbers. */
export interface Look {
  program: string
  colors: string[]
  numbers?: Record<string, number>
  speed?: number
  /** Whether it shows only through the letters of the text around it. */
  letters?: boolean
}

interface Layer {
  canvas: HTMLCanvasElement
  look: Look
  /** Whether it changes by itself. */
  timed: boolean
  numbers: [string, number][]
  size: [number, number]
  mouse: [number, number]
  hover: number
  press: number
  last: number
  over: boolean
  down: boolean
  seen: boolean
  stale: boolean
  /** Read again after the theme or the size changes. */
  colors?: number[][]
  corners?: number[]
  mask?: HTMLCanvasElement
}

interface Program {
  program: WebGLProgram
  places: Map<string, WebGLUniformLocation | null>
}
//---
const VERTEX = `#version 300 es
void main() { gl_Position = vec4(vec2(gl_VertexID & 1, gl_VertexID >> 1) * 4.0 - 1.0, 0.0, 1.0); }`

/** Here `pow` of a number below 0 is black, and in FastPencil what it is in C: this makes it that. */
const HEAD = `#version 300 es
precision highp float;
precision highp int;
uniform vec2 origin_, scale_, size, mouse;
uniform vec4 corners, colors[8], iMouse;
uniform float time, hover, press, iTime, iTimeDelta;
uniform vec3 iResolution;
uniform int count, iFrame;
out vec4 color_;
float pow_(float a, float b) { return b == 0.0 ? 1.0 : a < 0.0 && b == floor(b) ? (mod(b, 2.0) == 0.0 ? 1.0 : -1.0) * pow(-a, b) : pow(a, b); }
vec2 pow_(vec2 a, vec2 b) { return vec2(pow_(a.x, b.x), pow_(a.y, b.y)); }
vec3 pow_(vec3 a, vec3 b) { return vec3(pow_(a.xy, b.xy), pow_(a.z, b.z)); }
vec4 pow_(vec4 a, vec4 b) { return vec4(pow_(a.xy, b.xy), pow_(a.zw, b.zw)); }
#define pow pow_
`

/** Where a pixel is from 0 to 1, right and down, and its color with its opacity in it. */
const PAINT = `
vec2 place_() { return vec2(gl_FragCoord.x, origin_.y - gl_FragCoord.y) * scale_; }
vec4 done_(vec4 made) { made = clamp(mix(made, vec4(0.0), isnan(made)), 0.0, 1.0); return vec4(made.rgb * made.a, made.a); }
void main() { color_ = done_(paint(place_())); }
`

/** Shadertoy counts its pixels from the bottom left, and sees no opacity. */
const TOY = `
vec2 place_() { return vec2(gl_FragCoord.x, origin_.y - gl_FragCoord.y) * scale_; }
void main() { vec4 made = vec4(0.0); vec2 uv = place_(); mainImage(made, vec2(uv.x, 1.0 - uv.y) * size); color_ = vec4(clamp(mix(made.rgb, vec3(0.0), isnan(made.rgb)), 0.0, 1.0), 1.0); }
`

/** A number of a program, with its usual value. */
const NUMBER = /uniform\s+(?:(?:highp|mediump|lowp)\s+)?float\s+(\w+)\s*=\s*([-+.\de]+)f?\s*;/g

/** The second shown to who asks for less motion. */
const STILL = 4

const layers = new Set/*:<Layer>*/()
const LIMIT = 8192
let gl/*: WebGL2RenderingContext | null*/ = null
let linked = new Map/*:<string, Program | null>*/()
let frame = 0
const calm = matchMedia('(prefers-reduced-motion: reduce)')

/** The one WebGL context of the page: browsers allow only a few. */
function context()/*: WebGL2RenderingContext | null*/ {
  if (gl) return gl
  const canvas = document.createElement('canvas')
  gl = canvas.getContext('webgl2', { antialias: false, depth: false })
  canvas.addEventListener('webglcontextlost', (event) => event.preventDefault())
  canvas.addEventListener('webglcontextrestored', () => {
    linked = new Map()
    for (const layer of layers) layer.stale = true
    wake()
  })
  return gl
}

function link(gl/*: WebGL2RenderingContext*/, source/*: string*/)/*: Program | null*/ {
  const known = linked.get(source)
  if (known !== undefined) return known
  const program = gl.createProgram()/*!*/
  const parts/*: [number, string][]*/ = [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, HEAD + source.replace(NUMBER, 'uniform float $1;') + (/\bmainImage\b/.test(source) ? TOY : PAINT)]]
  for (const [type, text] of parts) {
    const shader = gl.createShader(type)/*!*/
    gl.shaderSource(shader, text)
    gl.compileShader(shader)
    gl.attachShader(program, shader)
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS) && !gl.isContextLost()) console.warn(gl.getShaderInfoLog(shader))
  }
  gl.linkProgram(program)
  const made = gl.getProgramParameter(program, gl.LINK_STATUS) ? { program, places: new Map() } : null
  linked.set(source, made)
  return made
}

/** A color of CSS, a token too, as four numbers from 0 to 1. */
function rgba(canvas/*: HTMLCanvasElement*/, color/*: string*/)/*: number[]*/ {
  const token = /^var\((--[^)]+)\)$/.exec(color)
  const pen = canvas.getContext('2d')/*!*/
  pen.fillStyle = token ? getComputedStyle(canvas).getPropertyValue(token[1]).trim() : color
  const read = String(pen.fillStyle)
  if (read[0] === '#') return [1, 3, 5].map((at) => parseInt(read.slice(at, at + 2), 16) / 255).concat(1)
  return (read.match(/[\d.]+/g) ?? []).map((part, at) => (at < 3 ? Number(part) / 255 : Number(part)))
}

/** Runs the program of a layer over its own part of the shared canvas, `top` pixels down. */
function run(gl/*: WebGL2RenderingContext*/, layer/*: Layer*/, top/*: number*/, now/*: number*/) {
  const { canvas, look, mouse } = layer
  const linked = link(gl, look.program)
  if (!linked) return
  const { program, places } = linked
  const at = (name/*: string*/) => {
    if (!places.has(name)) places.set(name, gl.getUniformLocation(program, name))
    return places.get(name) ?? null
  }
  const [w, h] = layer.size
  const time = now * (look.speed ?? 1)
  layer.colors ??= look.colors.map((color) => rgba(canvas, color))
  layer.corners ??= ['TopLeft', 'TopRight', 'BottomRight', 'BottomLeft'].map((corner) => {
    const radius = getComputedStyle(canvas)[`border${corner}Radius`/*as 'borderRadius'*/]
    return Math.min(parseFloat(radius) * (radius.includes('%') ? w / 100 : 1), w / 2, h / 2)
  })
  gl.viewport(0, gl.canvas.height - top - canvas.height, canvas.width, canvas.height)
  gl.useProgram(program)
  gl.uniform2f(at('origin_'), 0, gl.canvas.height - top)
  gl.uniform2f(at('scale_'), 1 / canvas.width, 1 / canvas.height)
  gl.uniform2f(at('size'), w, h)
  gl.uniform4fv(at('corners'), layer.corners)
  gl.uniform1f(at('time'), time)
  gl.uniform2f(at('mouse'), mouse[0], mouse[1])
  gl.uniform1f(at('hover'), layer.hover)
  gl.uniform1f(at('press'), layer.press)
  gl.uniform1i(at('count'), layer.colors.length)
  gl.uniform4fv(at('colors'), layer.colors.flat())
  gl.uniform3f(at('iResolution'), w, h, 1)
  gl.uniform1f(at('iTime'), time)
  gl.uniform1i(at('iFrame'), Math.floor(time * 60))
  gl.uniform1f(at('iTimeDelta'), 1 / 60)
  gl.uniform4f(at('iMouse'), mouse[0] * w, (1 - mouse[1]) * h, 0, 0)
  for (const [name, value] of layer.numbers) gl.uniform1f(at(name), value)
  gl.drawArrays(gl.TRIANGLES, 0, 3)
}

/** Draws layers one under another on the shared canvas, then each on its own. */
function draw(gl/*: WebGL2RenderingContext*/, batch/*: Layer[]*/, now/*: number*/) {
  const shared = gl.canvas/*as HTMLCanvasElement*/
  const width = Math.max(...batch.map(({ canvas }) => canvas.width))
  const height = batch.reduce((sum, { canvas }) => sum + canvas.height, 0)
  if (shared.width < width) shared.width = width
  if (shared.height < height) shared.height = height
  let top = 0
  for (const layer of batch) {
    run(gl, layer, top, now)
    top += layer.canvas.height
  }
  top = 0
  for (const layer of batch) {
    const { canvas } = layer
    const { width, height } = canvas
    const pen = canvas.getContext('2d')/*!*/
    pen.globalCompositeOperation = 'copy'
    pen.drawImage(shared, 0, top, width, height, 0, 0, width, height)
    if (layer.look.letters) {
      layer.mask ??= letters(canvas)
      pen.globalCompositeOperation = 'destination-in'
      pen.drawImage(layer.mask, 0, 0)
    }
    top += height
  }
}

/** The letters of the text around a canvas, where the browser set each line. */
function letters(canvas/*: HTMLCanvasElement*/)/*: HTMLCanvasElement*/ {
  const text = canvas.parentElement/*!*/
  const box = canvas.getBoundingClientRect()
  const mask = document.createElement('canvas')
  mask.width = canvas.width
  mask.height = canvas.height
  const ink = mask.getContext('2d')/*!*/
  ink.scale(canvas.width / (box.width || 1), canvas.height / (box.height || 1))
  const range = document.createRange()
  const nodes = document.createTreeWalker(text, NodeFilter.SHOW_TEXT)
  while (nodes.nextNode()) {
    const node = nodes.currentNode/*as Text*/
    const style = getComputedStyle(node.parentElement/*!*/)
    ink.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`
    ink.letterSpacing = style.letterSpacing === 'normal' ? '0px' : style.letterSpacing
    const rise = ink.measureText('x').fontBoundingBoxAscent
    let from = 0
    let start/*: DOMRect | undefined*/
    const write = (to/*: number*/) => start && ink.fillText(node.data.slice(from, to), start.left - box.left, start.top - box.top + rise)
    for (let at = 0; at < node.length; at++) {
      range.setStart(node, at)
      range.setEnd(node, at + 1)
      const letter = range.getBoundingClientRect()
      if (!letter.width || (start && Math.abs(letter.top - start.top) < 1)) continue
      write(at)
      from = at
      start = letter
    }
    write(node.length)
  }
  return mask
}

function tick(now/*: number*/) {
  frame = 0
  const gl = context()
  if (!gl || gl.isContextLost() || document.hidden) return
  const still = calm.matches
  let batch/*: Layer[]*/ = []
  let height = 0
  let again = false
  for (const layer of layers) {
    if (!layer.seen || !layer.canvas.width || !layer.canvas.height) continue
    const nears = approach(layer, now, still)
    const moves = !still && layer.timed
    again ||= moves || nears
    if (!moves && !nears && !layer.stale) continue
    layer.stale = false
    if (batch.length && height + layer.canvas.height > LIMIT) {
      draw(gl, batch, still ? STILL : now / 1000)
      batch = []
      height = 0
    }
    batch.push(layer)
    height += layer.canvas.height
  }
  if (batch.length) draw(gl, batch, still ? STILL : now / 1000)
  if (again) wake()
}

/** Goes on towards hovered or pressed, or back; false once it is there. */
function approach(layer/*: Layer*/, now/*: number*/, still/*: boolean*/) {
  const by = still ? 1 : Math.min(1, Math.min(now - layer.last, 32) / 80)
  layer.last = now
  const near = (from/*: number*/, to/*: number*/) => (Math.abs(to - from) < 0.004 ? to : from + (to - from) * by)
  const [hover, press] = [near(layer.hover, layer.over ? 1 : 0), near(layer.press, layer.down ? 1 : 0)]
  const nears = hover !== layer.hover || press !== layer.press
  layer.hover = hover
  layer.press = press
  return nears
}

function wake() {
  if (!frame) frame = requestAnimationFrame(tick)
}

/** Tokens have other colors in another theme, and corners may be others too. */
function restyle() {
  for (const layer of layers) {
    layer.colors = layer.corners = layer.mask = undefined
    layer.stale = true
  }
  wake()
}

const watched = new WeakMap/*:<Element, Layer>*/()
let sight/*: IntersectionObserver | undefined*/
let sizes/*: ResizeObserver | undefined*/

function watch() {
  if (sight) return
  sight = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      const layer = watched.get(target)
      if (layer) layer.seen = isIntersecting
    }
    wake()
  })
  sizes = new ResizeObserver((entries) => {
    for (const { target } of entries) {
      const layer = watched.get(target)
      if (!layer) continue
      const [w, h] = [layer.canvas.clientWidth, layer.canvas.clientHeight]
      const dense = Math.min(devicePixelRatio, 2)
      layer.size = [w, h]
      layer.canvas.width = Math.min(Math.round(w * dense), LIMIT)
      layer.canvas.height = Math.min(Math.round(h * dense), LIMIT)
      layer.corners = layer.mask = undefined
      layer.stale = true
    }
    wake()
  })
  document.addEventListener('visibilitychange', wake)
  document.fonts.ready.then(restyle)
  calm.addEventListener('change', restyle)
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change', restyle)
  new MutationObserver(restyle).observe(document.documentElement, { attributes: true, subtree: true, attributeFilter: ['data-theme'] })
}

/** Paints a canvas for as long as it is there; the function returned lets go of it. */
function paint(canvas/*: HTMLCanvasElement*/, look/*: Look*/) {
  const host = canvas.parentElement/*!*/
  const layer/*: Layer*/ = {
    canvas,
    look,
    numbers: Array.from(look.program.matchAll(NUMBER), ([, name, usual]) => [name, look.numbers?.[name] ?? parseFloat(usual)]),
    timed: /\b(time|iTime|iFrame|iTimeDelta)\b/.test(look.program),
    size: [1, 1],
    mouse: [0.5, 0.5],
    hover: 0,
    press: 0,
    last: 0,
    over: false,
    down: false,
    seen: false,
    stale: true,
  }
  const point = (event/*: PointerEvent*/) => {
    const box = canvas.getBoundingClientRect()
    layer.over = event.type !== 'pointerleave'
    layer.down = layer.over && event.buttons > 0
    if (layer.over) layer.mouse = [(event.clientX - box.left) / box.width, (event.clientY - box.top) / box.height]
    layer.stale = true
    wake()
  }
  const events = ['pointermove', 'pointerdown', 'pointerup', 'pointerleave']/*as const*/
  if (/\b(mouse|iMouse|hover|press)\b/.test(look.program)) for (const event of events) host.addEventListener(event, point)
  watch()
  layers.add(layer)
  watched.set(canvas, layer)
  sight/*?*/.observe(canvas)
  sizes/*?*/.observe(canvas)
  return () => {
    layers.delete(layer)
    sight/*?*/.unobserve(canvas)
    sizes/*?*/.unobserve(canvas)
    for (const event of events) host.removeEventListener(event, point)
  }
}
