// The programs and the runtime are what `fastpencil export --to html` writes for the design of this page.
// Only `fit` was added by hand: it lays the pencil in whatever room a narrow screen has left.
/** Functions that the programs share. */
const glsl = {
  hash: `float hash(vec2 p) { vec3 q = fract(vec3(p.xyx) * 0.1031); q += dot(q, q.yzx + 33.33); return fract((q.x + q.y) * q.z); }`,
  noise: `float noise(vec2 p) { vec2 i = floor(p); vec2 f = fract(p); vec2 u = f * f * (3.0 - 2.0 * f); return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y); }`,
  rot: `mat2 rot(float a) { return mat2(cos(a), -sin(a), sin(a), cos(a)); }`,
}

const icon = `// Icons of 7 by 7 cells, by number. colors: ink
uniform float kind = 0.0;
int art(int k, int low) {
  if (k == 0) return low == 0 ? 17109313 : 561470; // home
  if (k == 1) return low == 0 ? 132158 : 132096; // plus
  if (k == 2) return low == 0 ? 118563396 : 917761; // search
  if (k == 3) return low == 0 ? 65019648 : 2031616; // pages
  if (k == 4) return low == 0 ? 17110357 : 690696; // component
  if (k == 5) return low == 0 ? 68034367 : 1023008; // play
  if (k == 6) return low == 0 ? 16910947 : 328712; // mark
  if (k == 7) return low == 0 ? 267413699 : 1306623; // image
  if (k == 8) return low == 0 ? 332097 : 559616; // code
  if (k == 9) return low == 0 ? 261173201 : 1853599; // copy
  if (k == 10) return low == 0 ? 17241352 : 1204479; // export
  if (k == 11) return low == 0 ? 62 : 0; // minus
  if (k == 12) return low == 0 ? 267535368 : 132124; // text
  if (k == 13) return low == 0 ? 236183745 : 1073407; // folder
  if (k == 14) return low == 0 ? 16708 : 657408; // check
  if (k == 15) return low == 0 ? 135805048 : 2046024; // cursor
  if (k == 16) return low == 0 ? 208683008 : 8419; // frame
  if (k == 17) return low == 0 ? 59285697 : 1069340; // ellipse
  if (k == 18) return low == 0 ? 246149 : 149536; // open
  return 0;
}
vec4 paint(vec2 uv) {
  ivec2 c = ivec2(floor(clamp(uv, 0.0, 0.9999) * 7.0));
  int bits = art(int(kind), c.y < 4 ? 0 : 1);
  int at = c.y < 4 ? 27 - c.y * 7 - c.x : 20 - (c.y - 4) * 7 - c.x;
  return vec4(colors[0].rgb, float((bits >> at) & 1));
}
`

const land = `// Ground made of points: rows in perspective, lifted by slow waves, higher under the pointer.
// colors: ground, bone, signal
uniform float horizon = 0.34;
uniform float lift = 1.0;
uniform float calm = 1.0;
uniform float tx = 0.0;
uniform float tz = 2.6;
float high(vec2 p) {
  float t = time * 0.12 * calm;
  float h = sin(p.x * 1.1 + t) * cos(p.y * 0.9 - t * 0.7) + 0.5 * sin(p.x * 2.3 - p.y * 1.7 + t * 1.3) + 0.25 * sin(p.x * 5.1 + p.y * 3.3);
  // Rings that run out from where the pencil touches.
  float far = length(p - vec2(tx, tz));
  h += 1.5 * exp(-far * 0.75) * cos(far * 5.0 - time * 1.6 * calm);
  return h * 0.2 * lift;
}
vec4 paint(vec2 uv) {
  float wide = size.x / size.y;
  vec2 q = vec2((uv.x - 0.5) * wide, uv.y - horizon);
  float lit = 0.0; float hot = 0.0;
  for (int i = 0; i < 64; i++) {
    float z = 0.75 + float(i) * 0.055 + float(i * i) * 0.0009;
    float step = 0.045;
    float wx = (floor(q.x * z / step) + 0.5) * step;
    float h = high(vec2(wx, z * 1.6));
    vec2 at = vec2(wx / z, (0.52 - h) / z - 0.02);
    float d = length((q - at) * size.y);
    float near = 1.0 / z;
    float dot_ = smoothstep(0.55, -0.55, d - (0.55 + 1.25 * near)) * clamp(1.9 * near - 0.1, 0.0, 1.0);
    lit = max(lit, dot_ * (0.42 + 2.2 * max(h + 0.05, 0.0)));
    hot = max(hot, dot_ * smoothstep(0.2, 0.3, h));
  }
  vec3 c = mix(colors[0].rgb, colors[1].rgb, clamp(lit, 0.0, 1.0));
  return vec4(mix(c, colors[2].rgb, clamp(hot, 0.0, 1.0)), 1.0);
}
`

const pencil = `${glsl.hash}
${glsl.noise}
${glsl.rot}
// A pencil under studio light, read by four machines: cells, dots, contour lines, and the solid thing.
// colors: ground, bone, signal, deep, bright
uniform float zoom = 1.0;
uniform float shift = 0.0;
uniform float angle = 0.6;
uniform float px = 0.0;
uniform float py = 0.0;
uniform float grain = 1.0;
float hexa(vec2 q, float r) { q = abs(q); return max(q.x * 0.866025 + q.y * 0.5, q.y) - r; }
float lacquer(vec3 p) { return hexa(p.yz, 0.40) - 0.02; }
float point(vec3 p) { return (length(p.yz) - (2.75 - p.x) * 0.30) * 0.957; }
float band(vec3 p) { return length(p.yz) - 0.445 + 0.018 * smoothstep(-0.4, 0.4, sin(p.x * 48.0)); }
float solid(vec3 p) {
  float body = max(max(lacquer(p), point(p)), -p.x - 2.1);
  float ring = max(band(p), max(p.x + 2.05, -p.x - 2.55));
  float rubber = max(length(p.yz) - 0.40, max(p.x + 2.5, -p.x - 3.0));
  return min(body, min(ring, rubber));
}
vec3 pose(vec3 p) {
  p.xy = rot(angle) * p.xy;
  p.xz = rot(0.32 + 0.35 * (mouse.x - 0.5) * hover + 0.06 * sin(time * 0.31)) * p.xz;
  p.yz = rot(time * 0.16) * p.yz;
  return p;
}
// x: light, y: how deep, z: what it is made of. Below 0 light there is nothing.
vec3 look(vec2 q) {
  float far = 0.0; float d = 1.0;
  vec3 eye = vec3(q, -4.0);
  for (int i = 0; i < 48; i++) {
    d = solid(pose(eye + vec3(0.0, 0.0, far)));
    if (d < 0.002 || far > 8.0) break;
    far += d * 0.9;
  }
  if (d > 0.02) return vec3(-1.0, 0.0, 0.0);
  vec3 p = eye + vec3(0.0, 0.0, far);
  vec2 e = vec2(0.004, 0.0);
  vec3 n = normalize(vec3(solid(pose(p + e.xyy)), solid(pose(p + e.yxy)), solid(pose(p + e.yyx))) - solid(pose(p)));
  float sweep = 0.5 * sin(time * 0.23);
  vec3 r = reflect(vec3(0.0, 0.0, 1.0), n);
  float key = max(dot(n, normalize(vec3(-0.5 + sweep, -0.8, -0.45))), 0.0);
  float box = smoothstep(0.10, 0.0, abs(r.y + 0.62 + 0.3 * sweep)) * 0.9 + smoothstep(0.30, 0.0, abs(r.x - 0.45)) * 0.35;
  float rim = pow(1.0 - abs(n.z), 3.0);
  vec3 o = pose(p);
  float travel = pow(0.5 + 0.5 * sin(o.x * 1.25 - time * 0.55 + n.y * 2.2), 5.0);
  float bevel = smoothstep(0.045, 0.0, abs(length(o.yz) - 0.462));
  float made = o.x < -2.5 ? 3.0 : o.x < -2.05 ? 2.0 : lacquer(o) > point(o) ? 0.0 : o.x > 2.28 ? 2.0 : 1.0;
  float light = 0.03 + 0.62 * key * key + box * (made == 1.0 ? 0.15 : 0.7) + rim * 0.45 + (made == 0.0 ? travel * 0.62 + bevel * 0.35 : travel * 0.12) + (made == 1.0 ? 0.16 : 0.0);
  return vec3(clamp(light, 0.0, 1.0), far - 4.0, made);
}
vec4 paint(vec2 uv) {
  vec2 at = uv * size;
  float unit = size.y / (3.3 / zoom);
  vec2 mid = size * 0.5 + vec2(px, py) * size;
  // Which machine reads this place: the thing itself at the tip, the crudest at the tail.
  vec2 block = floor(at / (24.0 * grain));
  float along = dot((block * 24.0 * grain + 12.0 * grain - mid) / unit, vec2(cos(angle), sin(angle)));
  float tick = floor(time * 1.5);
  float loose = (noise(block * 0.33 + time * 0.12) - 0.5) * 1.5 + (hash(block + tick) > 0.985 ? 1.2 : 0.0);
  float read = along + loose + shift;
  vec3 ground = colors[0].rgb;
  vec3 color = ground;
  float there = 0.0;
  if (read > 0.05) {
    vec3 v = look((at - mid) / unit);
    if (v.x >= 0.0) {
      there = 1.0;
      float l = v.x;
      vec3 lac = mix(mix(ground, colors[3].rgb, smoothstep(0.02, 0.42, l)), mix(colors[4].rgb, vec3(1.0), smoothstep(0.75, 1.0, l)), smoothstep(0.38, 0.85, l));
      vec3 wood = colors[1].rgb * (0.42 + 0.85 * l);
      vec3 steel = vec3(0.08 + 0.9 * l * l);
      color = v.z == 0.0 ? lac : v.z == 1.0 ? wood : steel;
    }
  } else if (read > -0.75) {
    // Contour lines that the surface pushes aside.
    vec3 v = look((at - mid) / unit);
    if (v.x >= 0.0) {
      there = 1.0;
      float bend = at.x + v.y * unit * 0.16 + v.x * 9.0 * grain;
      float thick = 0.16 + 0.62 * v.x;
      float d = abs(fract(bend / (6.0 * grain)) - 0.5) * 2.0;
      color = mix(ground, colors[1].rgb, smoothstep(thick + 0.22, thick - 0.22, d));
    }
  } else if (read > -1.6) {
    vec2 cell = (floor(at / (6.0 * grain)) + 0.5) * 6.0 * grain;
    vec3 v = look((cell - mid) / unit);
    if (v.x >= 0.0) {
      there = 1.0;
      color = mix(ground, colors[1].rgb, smoothstep(0.6, -0.6, length(at - cell) - grain * (0.7 + 2.6 * sqrt(v.x))));
    }
  } else {
    vec2 cell = (floor(at / (12.0 * grain)) + 0.5) * 12.0 * grain;
    vec3 v = look((cell - mid) / unit);
    float gone = smoothstep(-1.6, -3.4, read);
    if (v.x >= 0.0 && hash(floor(at / (12.0 * grain)) + tick * 0.01) > 0.12 + gone * 0.7) {
      there = 1.0;
      color = v.x + 0.25 * (hash(cell) - 0.5) > 0.2 ? colors[2].rgb : colors[1].rgb * 0.16;
    }
  }
  return vec4(color, there);
}
`

const sign = `// The mark of an agent: its marks on its color. 0 dots, 1 lines, 2 cells, 3 rings. colors: the agent, ink
uniform float kind = 0.0;
uniform float busy = 1.0;
vec4 paint(vec2 uv) {
  vec2 q = uv * 4.0;
  float t = time * busy;
  float on = 0.0;
  if (kind < 0.5) {
    vec2 c = floor(q);
    on = smoothstep(0.06, -0.06, length(fract(q) - 0.5) - (0.2 + 0.2 * sin(t * 3.0 - c.x - c.y) * 0.5 + 0.08));
  } else if (kind < 1.5) {
    on = smoothstep(0.1, -0.1, abs(fract(q.x + 0.22 * sin(uv.y * 6.0 + t * 2.4)) - 0.5) - 0.22);
  } else if (kind < 2.5) {
    vec2 c = floor(q);
    on = mod(c.x + c.y + floor(t * 1.6), 2.0);
  } else {
    on = smoothstep(0.1, -0.1, abs(fract(length(uv - 0.5) * 4.4 - t * 0.8) - 0.5) - 0.22);
  }
  return vec4(mix(colors[0].rgb, colors[1].rgb, on), 1.0);
}
`

const wordmark = `${glsl.hash}
${glsl.noise}
// FASTPENCIL in 4 by 5 cells a letter. A slow front reads it again in lines; the pointer breaks it into cells.
// colors: ink, signal
int letter(int i) {
  if (i == 0) return 1019528;
  if (i == 1) return 1023897;
  if (i == 2) return 1019679;
  if (i == 3) return 1009254;
  if (i == 4) return 1023880;
  if (i == 5) return 1019535;
  if (i == 6) return 647097;
  if (i == 7) return 1017999;
  if (i == 8) return 419430;
  if (i == 9) return 559247;
  return 0;
}
vec4 paint(vec2 uv) {
  float col = uv.x * 47.0;
  int i = int(floor(col / 5.0));
  int x = int(floor(mod(col, 5.0)));
  // The I is two cells wide.
  if (col >= 40.0) { i = col < 43.0 ? 8 : 9; x = int(floor(col < 43.0 ? min(col - 39.0, 4.0) : col - 43.0)); }
  int y = int(floor(min(uv.y, 0.9999) * 5.0));
  if (x > 3) return vec4(0.0);
  int on = (letter(i) >> ((4 - y) * 4 + 3 - x)) & 1;
  if (on == 0) return vec4(0.0);
  float front = fract(time * 0.07) * 1.8 - 0.4;
  float near = smoothstep(0.16, 0.0, abs(uv.x + 0.06 * (noise(vec2(uv.y * 9.0, time)) - 0.5) - front));
  near = max(near, hover * smoothstep(0.22, 0.0, abs(uv.x - mouse.x)));
  float line = step(near * 0.62, fract(uv.y * size.y / 4.0));
  vec3 c = mix(colors[0].rgb, colors[1].rgb, step(0.5, near));
  return vec4(c, line);
}
`

const race = `${glsl.hash}
// A bar that fills in the time the work really took: ms, over and over, every 2.6 seconds. What is not done yet
// shows the marks of whoever does it. colors: the one who runs, the track
uniform float ms = 100.0;
uniform float kind = 0.0;
vec4 paint(vec2 uv) {
  vec2 at = uv * size;
  float t = mod(time, 2.6) - 0.35;
  float gone = clamp(t * 1000.0 / ms, 0.0, 1.0);
  vec2 block = floor(at / 8.0);
  float ragged = (hash(vec2(block.y, floor(time * 12.0))) - 0.5) * 32.0;
  float front = gone >= 1.0 ? size.x + 1.0 : gone * size.x + (gone > 0.0 ? ragged : -40.0);
  if (block.x * 8.0 + 4.0 < front) return vec4(colors[0].rgb, 1.0);
  float on = 0.0;
  if (kind < 0.5) on = smoothstep(0.5, -0.5, length(at - (floor(at / 6.0) + 0.5) * 6.0) - 1.1);
  else on = smoothstep(0.2, -0.2, abs(fract((at.x + 3.0 * sin(at.y * 0.12 + time * 2.0)) / 6.0) - 0.5) * 2.0 - 0.25);
  return vec4(mix(colors[1].rgb, colors[0].rgb * 0.55, on), 1.0);
}
`

const sow = `// Seeds sown at the middle by the golden angle. Each new one pushes the rest out, and they swell as they go.
// colors: seed. Clear around the seeds. The middle may lie outside the layer, which then cuts the disc.
uniform float middle_x = 478.0;
uniform float middle_y = 58.0;
uniform float reach = 350.0;
uniform float seeds = 420.0;
uniform float pace = 1.5;
const float P = 0.72;
vec4 paint(vec2 uv) {
  vec2 q = uv * size - vec2(middle_x, middle_y);
  float r = length(q);
  if (r > reach) return vec4(0.0);
  float c = reach / pow(seeds, P);
  float sown = seeds + time * pace;
  float newest = floor(sown);
  float young = sown - newest;
  float here = pow(r / c, 1.0 / P);
  float span = 1.1 * sqrt(2.0 * here / P) + 3.0;
  float first = max(floor(here - span), 0.0);
  float on = 0.0;
  for (int i = 0; i < 90; i++) {
    float j = first + float(i);
    float age = j + young;
    if (age > here + span || age > seeds) break;
    float a = fract((newest - j) * 0.38196601) * 6.2831853;
    float far = c * pow(age, P);
    float room = sqrt(2.0 * far * P * far / max(age, 0.01));
    float bead = room * mix(0.42, 0.74, age / seeds) * smoothstep(0.0, 3.0, age) * smoothstep(seeds, seeds * 0.97, age);
    bead = min(bead, reach - far);
    float d = length(q - vec2(cos(a), sin(a)) * far) - bead;
    on = max(on, smoothstep(0.6, -0.6, d) * step(0.3, bead));
  }
  return vec4(colors[0].rgb, on);
}
`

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

const layers = new Set()
const LIMIT = 8192
let gl = null
let linked = new Map()
let frame = 0
const calm = matchMedia('(prefers-reduced-motion: reduce)')

/** The one WebGL context of the page: browsers allow only a few. */
function context() {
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

function link(gl, source) {
  const known = linked.get(source)
  if (known !== undefined) return known
  const program = gl.createProgram()
  const parts = [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, HEAD + source.replace(NUMBER, 'uniform float $1;') + (/\bmainImage\b/.test(source) ? TOY : PAINT)]]
  for (const [type, text] of parts) {
    const shader = gl.createShader(type)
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
function rgba(canvas, color) {
  const token = /^var\((--[^)]+)\)$/.exec(color)
  const pen = canvas.getContext('2d')
  pen.fillStyle = token ? getComputedStyle(canvas).getPropertyValue(token[1]).trim() : color
  const read = String(pen.fillStyle)
  if (read[0] === '#') return [1, 3, 5].map((at) => parseInt(read.slice(at, at + 2), 16) / 255).concat(1)
  return (read.match(/[\d.]+/g) ?? []).map((part, at) => (at < 3 ? Number(part) / 255 : Number(part)))
}

/** Runs the program of a layer over its own part of the shared canvas, `top` pixels down. */
function run(gl, layer, top, now) {
  const { canvas, look, mouse } = layer
  const linked = link(gl, look.program)
  if (!linked) return
  const { program, places } = linked
  const at = (name) => {
    if (!places.has(name)) places.set(name, gl.getUniformLocation(program, name))
    return places.get(name) ?? null
  }
  const [w, h] = layer.size
  const time = now * (look.speed ?? 1)
  layer.colors ??= look.colors.map((color) => rgba(canvas, color))
  layer.corners ??= ['TopLeft', 'TopRight', 'BottomRight', 'BottomLeft'].map((corner) => {
    const radius = getComputedStyle(canvas)[`border${corner}Radius`]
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
function draw(gl, batch, now) {
  const shared = gl.canvas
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
    const pen = canvas.getContext('2d')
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
function letters(canvas) {
  const text = canvas.parentElement
  const box = canvas.getBoundingClientRect()
  const mask = document.createElement('canvas')
  mask.width = canvas.width
  mask.height = canvas.height
  const ink = mask.getContext('2d')
  ink.scale(canvas.width / (box.width || 1), canvas.height / (box.height || 1))
  const range = document.createRange()
  const nodes = document.createTreeWalker(text, NodeFilter.SHOW_TEXT)
  while (nodes.nextNode()) {
    const node = nodes.currentNode
    const style = getComputedStyle(node.parentElement)
    ink.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`
    ink.letterSpacing = style.letterSpacing === 'normal' ? '0px' : style.letterSpacing
    const rise = ink.measureText('x').fontBoundingBoxAscent
    let from = 0
    let start
    const write = (to) => start && ink.fillText(node.data.slice(from, to), start.left - box.left, start.top - box.top + rise)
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

function tick(now) {
  frame = 0
  const gl = context()
  if (!gl || gl.isContextLost() || document.hidden) return
  const still = calm.matches
  let batch = []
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
function approach(layer, now, still) {
  const by = still ? 1 : Math.min(1, Math.min(now - layer.last, 32) / 80)
  layer.last = now
  const near = (from, to) => (Math.abs(to - from) < 0.004 ? to : from + (to - from) * by)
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

const watched = new WeakMap()
let sight
let sizes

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
      const dense = Math.min(devicePixelRatio, Number(layer.canvas.dataset.dense ?? 2))
      layer.size = [w, h]
      if (layer.look.fit) layer.numbers = numbers(layer.look, layer.look.fit(layer.canvas, layer.size))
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

/** What a program's numbers are here: those given now, those of the design, or the usual. */
function numbers(look, now = {}) {
  return Array.from(look.program.matchAll(NUMBER), ([, name, usual]) => [name, now[name] ?? look.numbers?.[name] ?? parseFloat(usual)])
}

/** The numbers that lay the whole pencil from corner to corner of its box, for where the style asks with `--fit`. */
function fit(canvas, [w, h]) {
  if (!Number(getComputedStyle(canvas).getPropertyValue('--fit'))) return {}
  // In units of the program: from the tip to the middle, from end to end, and how thick.
  const [tip, long, thick] = [2.62, 5.3, 0.94]
  const lean = Math.min(Math.max(Math.atan2(h, w), 0.3), 0.72)
  const [across, down] = [Math.cos(lean), Math.sin(lean)]
  const unit = Math.min((h - 8) / (long * down + thick * across / 2), (w * 1.06) / (long * across))
  const left = Math.max((w * 1.04 - long * across * unit) / 2, w * 0.05)
  const low = (h + long * down * unit) / 2
  return {
    zoom: (3.3 * unit) / h,
    angle: Math.PI - lean,
    grain: Math.min(Math.max(unit / 200, 0.5), 1),
    px: (left + tip * across * unit) / w - 0.5,
    py: (Math.min(low, h - 4) - tip * down * unit) / h - 0.5,
  }
}

/** Paints a canvas for as long as it is there; the function returned lets go of it. */
function paint(canvas, look) {
  const host = canvas.parentElement
  const layer = {
    canvas,
    look,
    numbers: numbers(look),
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
  const point = (event) => {
    const box = canvas.getBoundingClientRect()
    layer.over = event.type !== 'pointerleave'
    layer.down = layer.over && event.buttons > 0
    if (layer.over) layer.mouse = [(event.clientX - box.left) / box.width, (event.clientY - box.top) / box.height]
    layer.stale = true
    wake()
  }
  const events = ['pointermove', 'pointerdown', 'pointerup', 'pointerleave']
  if (/\b(mouse|iMouse|hover|press)\b/.test(look.program)) for (const event of events) host.addEventListener(event, point)
  watch()
  layers.add(layer)
  watched.set(canvas, layer)
  sight.observe(canvas)
  sizes.observe(canvas)
  return () => {
    layers.delete(layer)
    sight.unobserve(canvas)
    sizes.unobserve(canvas)
    for (const event of events) host.removeEventListener(event, point)
  }
}

const programs = { icon, land, pencil, sign, wordmark, race, sow }
for (const canvas of document.querySelectorAll('canvas[data-shader]')) {
  const look = JSON.parse(canvas.dataset.shader)
  paint(canvas, { ...look, program: programs[look.program], fit: look.program === 'pencil' && fit })
}

for (const button of document.querySelectorAll('[data-copy]')) {
  button.addEventListener('click', async () => {
    let said = 'Copied'
    try {
      await navigator.clipboard.writeText(button.dataset.copy)
    } catch {
      getSelection().selectAllChildren(button.previousElementSibling)
      said = 'Press ⌘C'
    }
    button.textContent = said
    setTimeout(() => { button.textContent = 'Copy' }, 1600)
  })
}

// The film plays when it is seen, with no sound until it is asked for.
const film = document.querySelector('video')
if (!calm.matches) {
  new IntersectionObserver(([{ isIntersecting }]) => {
    if (isIntersecting) film.play().catch(() => {})
    else film.pause()
  }, { threshold: 0.35 }).observe(film)
}
