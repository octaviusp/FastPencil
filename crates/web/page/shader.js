// @ts-check
// `crates/app/src/shader.metal` and `program.metal` in the GLSL of WebGL 2, function by function:
// a change there is made here too. What Metal has and WebGL has not:
// - buffers are textures of whole texels, read by place;
// - what is on the target already is read from a copy of it, `there_`, taken just before;
// - the hardware clips by no distance: a box shrinks to its clip, and what is turned is tested.
// Every target has its first row on top, as in Metal. Only `flip` draws on the canvas itself.

const HEAD = `#version 300 es
precision highp float;
precision highp int;
precision highp usampler2D;
precision highp sampler2D;
uniform usampler2D prims, clips, words;
uniform sampler2D poses;
uniform int first;
uniform vec2 target;      // its size in pixels
uniform bool flip;        // whether its first row is the lowest
uniform vec2 scale;       // page units to clip space
uniform vec2 offset;
uniform vec2 origin;      // the page's corner, in pixels
uniform float zoom;       // page units to pixels
uniform float fade;       // undoes the opacity of the layer drawn apart
uniform vec4 undo[3];     // undoes its pose
uniform vec4 redo[3];
uniform vec4 region;      // what the texture of a layer covers, on the page as drawn
uniform vec4 below;       // what that of what is behind does, in pixels
uniform float now;
uniform bool turned;      // whether undo does anything

const uint BOX = 0u, RING = 1u, SHAPE = 2u, SHADOW = 3u, INNER_SHADOW = 4u, LIGHT = 5u;
const uint COLOR = 0u, GRADIENT = 1u, IMAGE = 2u, SHADER = 3u, LAYER = 4u, BEHIND = 5u;
const uint FILL = 1u, STROKE = 2u, CAST = 3u, OTHER_SHADOW = 4u, OTHER_FILL = 5u;
const uint NO_CLIP = 0xffffffffu;

uvec4 prim_word(int at, int part) { return texelFetch(prims, ivec2((at & 255) * 6 + part, at >> 8), 0); }
uvec4 clip_word(uint at, int part) { return texelFetch(clips, ivec2((int(at) & 255) * 5 + part, int(at) >> 8), 0); }
vec4 pose_part(uint at, int part) { return texelFetch(poses, ivec2((int(at) & 127) * 11 + part, int(at) >> 7), 0); }
vec3 through(uint pose, int from, vec3 at) { return pose_part(pose, from).xyz * at.x + pose_part(pose, from + 1).xyz * at.y + pose_part(pose, from + 2).xyz * at.z; }
vec3 through(vec4 m[3], vec3 at) { return m[0].xyz * at.x + m[1].xyz * at.y + m[2].xyz * at.z; }
`

/** What the vertices hand to the pixels: a primitive, and what of its pose is one for all of it. */
const HANDED = (/** @type {string} */ way) => `
${way} vec2 local;
${way} vec2 page;
flat ${way} vec4 rect, radii, limits;
flat ${way} vec4 much;    // its two params, pixels per unit of its own space, and its opacity
flat ${way} vec4 pulled;  // of its pose: radius, how much of it, of the fill and of the stroke
flat ${way} uvec4 what;   // paint, kind, shape, clip
flat ${way} uvec3 more;   // the kind of its paint, pose, role
`

const VERTEX = HEAD + HANDED('out') + `
void main() {
  int at = first + gl_InstanceID;
  vec4 matrix = uintBitsToFloat(prim_word(at, 0));
  rect = uintBitsToFloat(prim_word(at, 1));
  radii = uintBitsToFloat(prim_word(at, 2));
  vec4 placed = uintBitsToFloat(prim_word(at, 3));
  what = prim_word(at, 4);
  uvec4 last = prim_word(at, 5);
  more = last.yzw;
  uint kind = what.y & 0xffu, pose = more.y, role = more.z & 0xffu, act = more.z >> 8;
  vec2 across = vec2(length(matrix.xy), length(matrix.zw)) * zoom;
  float per = max(across.x, across.y);
  float grow = 1.0 / max(per, 1e-6);
  // A pose may make it smaller, and its edge still takes a pixel.
  if (pose != 0u) grow *= 4.0;
  if (kind == RING || kind == LIGHT) grow += max(placed.w, 0.0);
  if (kind == SHADOW) grow += placed.z * 3.0;
  vec2 low = rect.xy - grow, high = rect.zw + grow;
  // The clip around an inner shadow is the box that shows it.
  if (kind == INNER_SHADOW) {
    vec4 shown = uintBitsToFloat(clip_word(what.w, 3));
    low = min(low, shown.xy);
    high = max(high, shown.zw);
  }
  // What was drawn apart is as large as its texture, whose blur goes past its edge.
  if (more.x == LAYER) { low = region.xy; high = low + region.zw; }
  limits = what.w == NO_CLIP ? vec4(-1e9, -1e9, 1e9, 1e9) : uintBitsToFloat(clip_word(what.w, 0));
  if (matrix.y == 0.0 && matrix.z == 0.0 && matrix.x > 0.0 && matrix.w > 0.0) {
    low = max(low, (limits.xy - placed.xy) / matrix.xw);
    high = max(min(high, (limits.zw - placed.xy) / matrix.xw), low);
    // It lies within by now: no pixel of it is left out for how a number was rounded.
    limits = vec4(-2e9, -2e9, 2e9, 2e9);
  }
  local = mix(low, high, vec2(gl_VertexID & 1, gl_VertexID >> 1));
  page = matrix.xy * local.x + matrix.zw * local.y + placed.xy;
  vec3 seen = vec3(page, 1.0);
  float alpha = uintBitsToFloat(last.x);
  pulled = vec4(0.0);
  if (pose != 0u) {
    seen = through(pose, 0, seen);
    alpha *= pose_part(pose, 1).w * fade;
    vec4 shadows = pose_part(pose, 8), paints = pose_part(pose, 9);
    if (role == CAST) alpha *= 1.0 - max(max(shadows.x, shadows.y), max(shadows.z, shadows.w));
    if (role == OTHER_SHADOW) alpha *= shadows[int(act & 3u)];
    if (role == OTHER_FILL) alpha *= paints[int(act & 3u)];
    pulled = vec4(pose_part(pose, 2).w, pose_part(pose, 3).w, pose_part(pose, 4).w, pose_part(pose, 5).w);
  }
  if (turned) seen = through(undo, seen);
  gl_Position = vec4(seen.xy * scale + offset * seen.z, 0.0, seen.z);
  much = vec4(placed.zw, per, alpha);
  // Nothing to see in less than a third of a pixel.
  vec2 size = (rect.zw - rect.xy) * across;
  if (max(size.x, size.y) < 0.35 && kind != SHADOW && pose == 0u) gl_Position = vec4(2.0, 2.0, 0.0, 1.0);
  if (flip) gl_Position.y = -gl_Position.y;
}
`

const PIXELS = HEAD + HANDED('in') + `
uniform sampler2D picture, layer, under, there;
uniform vec4 place;       // where the copy of the target was taken
out vec4 made_;

uvec4 texel(uint at) { return texelFetch(words, ivec2(int(at & 1023u), int(at >> 10)), 0); }
uint word(uint at) { return texel(at >> 2)[int(at & 3u)]; }
float number(uint at) { return uintBitsToFloat(word(at)); }
vec2 pair(uint at) { return vec2(number(at), number(at + 1u)); }
vec4 tint(uint color) { return vec4(uvec4(color, color >> 8, color >> 16, color >> 24) & 0xffu) / 255.0; }
vec4 four(uint at) { return vec4(number(at), number(at + 1u), number(at + 2u), number(at + 3u)); }

float box_distance(vec2 at, vec4 rect, vec4 radii) {
  vec2 center = (rect.xy + rect.zw) * 0.5, from = at - center;
  float radius = from.x < 0.0 ? (from.y < 0.0 ? radii.x : radii.w) : (from.y < 0.0 ? radii.y : radii.z);
  vec2 q = abs(from) - (rect.zw - rect.xy) * 0.5 + radius;
  return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - radius;
}

// Which of a curve's two crossings with a ray count, by the signs of its three points.
uint crossings(float a, float b, float c) {
  uint shift = (a < 0.0 ? 1u : 0u) | (b < 0.0 ? 2u : 0u) | (c < 0.0 ? 4u : 0u);
  return (0x2E74u >> shift) & 0x0101u;
}

// Where a curve crosses the ray along x, in the curve's own units.
vec2 solve(vec2 p1, vec2 p2, vec2 p3) {
  vec2 a = p1 - p2 * 2.0 + p3, b = p1 - p2;
  float t1, t2;
  if (abs(a.y) < 1e-5 * (abs(b.y) + 1e-6) + 1e-9) {
    t1 = t2 = p1.y * 0.5 / b.y;
  } else {
    float root = sqrt(max(b.y * b.y - a.y * p1.y, 0.0));
    t1 = (b.y - root) / a.y;
    t2 = (b.y + root) / a.y;
  }
  return vec2((a.x * t1 - b.x * 2.0) * t1 + p1.x, (a.x * t2 - b.x * 2.0) * t2 + p1.x);
}

// Six words that lie in two texels, or three.
void curve(uint at, out vec2 p1, out vec2 p2, out vec2 p3) {
  uint from = at >> 2;
  vec4 a = uintBitsToFloat(texel(from)), b = uintBitsToFloat(texel(from + 1u));
  switch (at & 3u) {
    case 0u: p1 = a.xy; p2 = a.zw; p3 = b.xy; break;
    case 1u: p1 = a.yz; p2 = vec2(a.w, b.x); p3 = b.yz; break;
    case 2u: p1 = a.zw; p2 = b.xy; p3 = b.zw; break;
    default: p1 = vec2(a.w, b.x); p2 = b.yz; p3 = vec2(b.w, uintBitsToFloat(texel(from + 2u).x));
  }
}

float shape_coverage(vec2 at, vec2 per, uint head) {
  uint rule = word(head), bands = rule & 0xffffu;
  vec2 corner = pair(head + 1u), by = pair(head + 3u);
  uvec2 band = uvec2(clamp((at - corner) * by, 0.0, float(bands - 1u)));
  vec2 cover = vec2(0.0), weight = vec2(0.0);
  for (int axis = 0; axis < 2; axis++) {
    uint entry = head + 5u + (uint(axis) * bands + (axis == 0 ? band.y : band.x)) * 2u;
    // No outline has so many: a damaged one must not hold the GPU.
    uint from = word(entry), count = min(word(entry + 1u), 65536u);
    uvec4 list = uvec4(0u);
    for (uint i = 0u; i < count; i++) {
      uint next = from + i;
      if (i == 0u || (next & 3u) == 0u) list = texel(next >> 2);
      vec2 p1, p2, p3;
      curve(list[int(next & 3u)], p1, p2, p3);
      p1 -= at; p2 -= at; p3 -= at;
      if (axis == 1) { p1 = p1.yx; p2 = p2.yx; p3 = p3.yx; }
      if (max(max(p1.x, p2.x), p3.x) * per[axis] < -0.5) break;
      uint code = crossings(p1.y, p2.y, p3.y);
      if (code == 0u) continue;
      vec2 r = solve(p1, p2, p3) * per[axis];
      if ((code & 1u) != 0u) {
        cover[axis] += clamp(r.x + 0.5, 0.0, 1.0);
        weight[axis] = max(weight[axis], clamp(1.0 - abs(r.x) * 2.0, 0.0, 1.0));
      }
      if (code > 1u) {
        cover[axis] -= clamp(r.y + 0.5, 0.0, 1.0);
        weight[axis] = max(weight[axis], clamp(1.0 - abs(r.y) * 2.0, 0.0, 1.0));
      }
    }
  }
  cover = (rule >> 16) != 0u ? 1.0 - abs(1.0 - fract(abs(cover) * 0.5) * 2.0) : abs(cover);
  float mixed = (cover.x * weight.x + cover.y * weight.y) / max(weight.x + weight.y, 1.0 / 65536.0);
  return clamp(max(mixed, min(cover.x, cover.y)), 0.0, 1.0);
}

// How far around a box a point near its edge is, clockwise from the top left, in units.
float around(vec2 at, vec4 rect) {
  vec2 size = rect.zw - rect.xy, before = clamp(at - rect.xy, vec2(0.0), size), after = size - before;
  float near = min(min(before.x, before.y), min(after.x, after.y));
  if (near == before.y) return before.x;
  if (near == after.x) return size.x + before.y;
  if (near == after.y) return size.x + size.y + after.x;
  return size.x * 2.0 + size.y + after.y;
}

// Two lights opposite each other: a bright head, a tail that fades, and a soft shine. The first
// value is how much shows, the second how white it is.
vec2 light(vec2 at, vec4 rect, vec4 radii, vec2 params, float per) {
  vec2 size = rect.zw - rect.xy;
  float whole = (size.x + size.y) * 2.0;
  float behind = fract((params.x - around(at, rect) / whole) * 2.0);
  float tail = pow(clamp(1.0 - behind / 0.62, 0.0, 1.0), 2.2);
  // The head's round front, a few units ahead of it.
  float ahead = (1.0 - behind) * whole * 0.5 / params.y;
  tail = max(tail, exp(-ahead * ahead * 6.0));
  float d = abs(box_distance(at, rect, radii));
  float line = clamp(1.25 * 0.5 * per + 0.5 - d * per, 0.0, 1.0);
  float shine = exp(-(d * d) / (params.y * params.y) * 7.0) * 0.34;
  return vec2(max(line, shine) * tail, line * pow(tail, 5.0) * 0.8);
}

vec2 erf2(vec2 x) {
  vec2 s = sign(x), a = abs(x);
  x = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
  x *= x;
  return s - s / (x * x);
}

// A Gaussian blur of a rounded box, exact along x and sampled along y (after Evan Wallace).
float blurred_box(vec2 at, vec4 rect, vec4 radii, float sigma) {
  vec2 half_size = (rect.zw - rect.xy) * 0.5, from = at - (rect.xy + rect.zw) * 0.5;
  if (min(half_size.x, half_size.y) <= 0.0) return 0.0;
  float radius = from.x < 0.0 ? (from.y < 0.0 ? radii.x : radii.w) : (from.y < 0.0 ? radii.y : radii.z);
  float low = from.y - half_size.y, high = from.y + half_size.y;
  float start = clamp(-3.0 * sigma, low, high), end = clamp(3.0 * sigma, low, high);
  float by = (end - start) / 6.0, y = start + by * 0.5, value = 0.0;
  for (int i = 0; i < 6; i++) {
    float delta = min(half_size.y - radius - abs(from.y - y), 0.0);
    float curved = half_size.x - radius + sqrt(max(0.0, radius * radius - delta * delta));
    vec2 integral = 0.5 + 0.5 * erf2((from.x + vec2(-curved, curved)) * (sqrt(0.5) / sigma));
    value += (integral.y - integral.x) * exp(-(y * y) / (2.0 * sigma * sigma)) / (sqrt(2.0 * 3.14159265358979) * sigma) * by;
    y += by;
  }
  return clamp(value, 0.0, 1.0);
}

vec4 gradient(vec2 at, uint head) {
  uint kind = word(head) & 0xffu, count = min(word(head) >> 8, 4096u);
  vec2 unit = at / pair(head + 1u);
  vec2 g = pair(head + 3u) * unit.x + pair(head + 5u) * unit.y + pair(head + 7u);
  vec2 round_ = g * 2.0 - 1.0;
  float t = g.x;
  if (kind == 1u) t = length(round_);
  if (kind == 2u) t = fract(atan(round_.y, round_.x) / (2.0 * 3.14159265358979) + 1.0);
  if (kind == 3u) t = abs(round_.x) + abs(round_.y);
  uint stops = head + 9u;
  float before = number(stops);
  vec4 color = tint(word(stops + 1u));
  for (uint i = 1u; i < count; i++) {
    float next = number(stops + i * 2u);
    color = mix(color, tint(word(stops + i * 2u + 1u)), clamp((t - before) / max(next - before, 1e-6), 0.0, 1.0));
    before = next;
  }
  return color;
}

vec4 image(vec2 at, uint head) {
  uint fit = word(head + 1u);
  vec2 box = pair(head + 2u), size = vec2(textureSize(picture, 0));
  vec2 uv = at / box;
  if (fit == 2u) {
    uv = pair(head + 4u) * uv.x + pair(head + 6u) * uv.y + pair(head + 8u);
  } else if (fit == 3u) {
    // Its sampler goes round and round.
    return texture(picture, at / size);
  } else {
    vec2 ratio = box / size;
    vec2 shown = size * (fit == 0u ? max(ratio.x, ratio.y) : min(ratio.x, ratio.y));
    uv = (at - (box - shown) * 0.5) / shown;
  }
  vec4 color = texture(picture, uv);
  if (fit == 1u && (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0))))) return vec4(0.0);
  // Decoded images carry their alpha multiplied in.
  return vec4(color.rgb / max(color.a, 1e-4), color.a);
}

// What is past the edge of a layer drawn apart is nothing, half way into its last texels.
vec4 clear_edge(sampler2D from, vec2 uv) {
  vec2 size = vec2(textureSize(from, 0)), in_ = clamp(uv * size + 0.5, 0.0, 1.0) * clamp((1.0 - uv) * size + 0.5, 0.0, 1.0);
  return textureLod(from, uv, 0.0) * in_.x * in_.y;
}

// How two colors blend, as CSS defines it: the first is what is there, the second goes on it.
float luminosity(vec3 c) { return dot(c, vec3(0.3, 0.59, 0.11)); }

vec3 lit(vec3 c, float to) {
  c += to - luminosity(c);
  float low = min(c.r, min(c.g, c.b)), high = max(c.r, max(c.g, c.b));
  if (low < 0.0) c = to + (c - to) * to / max(to - low, 1e-6);
  if (high > 1.0) c = to + (c - to) * (1.0 - to) / max(high - to, 1e-6);
  return c;
}

float saturation(vec3 c) { return max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b)); }

vec3 saturated(vec3 c, float to) {
  float low = min(c.r, min(c.g, c.b));
  return (c - low) * to / max(saturation(c), 1e-6);
}

vec3 blended(uint mode, vec3 a, vec3 b) {
  switch (mode) {
    case 1u: return a * b;
    case 2u: return a + b - a * b;
    case 3u: return mix(1.0 - 2.0 * (1.0 - a) * (1.0 - b), 2.0 * a * b, lessThanEqual(a, vec3(0.5)));
    case 4u: return min(a, b);
    case 5u: return max(a, b);
    case 6u: return mix(min(vec3(1.0), a / max(1.0 - b, 1e-6)), vec3(0.0), lessThanEqual(a, vec3(0.0)));
    case 7u: return mix(1.0 - min(vec3(1.0), (1.0 - a) / max(b, 1e-6)), vec3(1.0), greaterThanEqual(a, vec3(1.0)));
    case 8u: return mix(1.0 - 2.0 * (1.0 - a) * (1.0 - b), 2.0 * a * b, lessThanEqual(b, vec3(0.5)));
    case 9u: {
      vec3 d = mix(sqrt(a), ((16.0 * a - 12.0) * a + 4.0) * a, lessThanEqual(a, vec3(0.25)));
      return mix(a + (2.0 * b - 1.0) * (d - a), a - (1.0 - 2.0 * b) * a * (1.0 - a), lessThanEqual(b, vec3(0.5)));
    }
    case 10u: return abs(a - b);
    case 11u: return a + b - 2.0 * a * b;
    case 12u: return lit(saturated(b, saturation(a)), luminosity(a));
    case 13u: return lit(saturated(a, saturation(b)), luminosity(a));
    case 14u: return lit(b, luminosity(a));
    case 15u: return lit(a, luminosity(b));
    default: return b;
  }
}

// Both with their alpha multiplied in.
vec4 blend(uint mode, vec4 a, vec4 b) {
  if (mode == 16u) return min(a + b, 1.0);
  vec3 mixed = blended(mode, a.rgb / max(a.a, 1e-4), b.rgb / max(b.a, 1e-4));
  return vec4(b.rgb * (1.0 - a.a) + mixed * b.a * a.a + a.rgb * (1.0 - b.a), b.a + a.a * (1.0 - b.a));
}

vec2 pixel() { return vec2(gl_FragCoord.x, flip ? target.y - gl_FragCoord.y : gl_FragCoord.y); }

// How far a value goes from a pixel to the next, each side.
vec2 spread(vec2 v) { vec2 x = dFdx(v), y = dFdy(v); return vec2(length(vec2(x.x, y.x)), length(vec2(x.y, y.y))); }

// The color of the pixel, its alpha apart: by what the paint is, or by a program.
vec4 shade();

void main() {
  uint kind = what.y & 0xffu, pose = more.y, role = more.z & 0xffu;
  vec2 by = fwidth(local), turn = spread(local), steps = spread(page);
  if (any(lessThan(page, limits.xy)) || any(greaterThan(page, limits.zw))) discard;
  float per = much.z;
  vec4 corners_ = radii;
  if (pose != 0u) {
    per = 1.0 / max(max(turn.x, turn.y), 1e-6);
    if (role != 0u) {
      vec2 size = rect.zw - rect.xy;
      corners_ = mix(corners_, vec4(min(pulled.x, min(size.x, size.y) * 0.5)), pulled.y);
    }
  }
  float cover = 1.0, whiter = 0.0;
  if (kind == BOX) cover = clamp(0.5 - box_distance(local, rect, corners_) * per, 0.0, 1.0);
  else if (kind == RING) {
    float d = box_distance(local, rect, corners_);
    // A line thinner than a pixel fades instead of breaking up.
    float width = (much.y - much.x) * per;
    float middle = (much.y + much.x) * 0.5;
    cover = clamp(max(width, 1.0) * 0.5 + 0.5 - abs(d - middle) * per, 0.0, 1.0) * min(width, 1.0);
  }
  else if (kind == SHAPE) cover = shape_coverage(local, 1.0 / max(by, 1e-9), what.z);
  else if (kind == SHADOW) cover = blurred_box(local, rect, corners_, much.x);
  else if (kind == INNER_SHADOW) cover = 1.0 - blurred_box(local, rect, corners_, much.x);
  else if (kind == LIGHT) {
    vec2 lit = light(local, rect, corners_, much.xy, per);
    cover = lit.x;
    whiter = lit.y;
  }
  float let_ = 1.0;   // how much its clips let through
  uint at = what.w;
  for (int turn_ = 0; at != NO_CLIP && turn_ < 256; turn_++) {
    uvec4 told = clip_word(at, 2);
    if ((told.w & 1u) != 0u) {
      uint on = told.w >> 2;
      vec2 seen_at = page;
      float zoomed = pose != 0u ? 1.0 / max(steps.x, 1e-6) : zoom;
      if (on != pose) {
        // It stands on another pose: from the pixel, back to the page as that one drew it.
        vec3 seen = vec3((pixel() - origin) / zoom, 1.0);
        if (turned) seen = through(redo, seen);
        vec3 back_x = pose_part(on, 3).xyz, back_y = pose_part(on, 4).xyz, back_z = pose_part(on, 5).xyz;
        vec3 there_ = back_x * seen.x + back_y * seen.y + back_z * seen.z;
        seen_at = there_.xy / there_.z;
        // How far it goes in a pixel, worked out: within a loop no neighbor can be asked.
        vec3 dx = vec3(1.0 / zoom, 0.0, 0.0), dy = vec3(0.0, 1.0 / zoom, 0.0);
        if (turned) { dx = through(redo, dx); dy = through(redo, dy); }
        dx = back_x * dx.x + back_y * dx.y + back_z * dx.z;
        dy = back_x * dy.x + back_y * dy.y + back_z * dy.z;
        zoomed = 1.0 / max(length(vec2(dx.x - seen_at.x * dx.z, dy.x - seen_at.x * dy.z) / there_.z), 1e-6);
      }
      vec4 round_ = uintBitsToFloat(clip_word(at, 4)), inverse_ = uintBitsToFloat(clip_word(at, 1));
      if ((told.w & 2u) != 0u) round_ = mix(round_, vec4(pose_part(on, 2).w), pose_part(on, 3).w);
      vec2 inside = inverse_.xy * seen_at.x + inverse_.zw * seen_at.y + uintBitsToFloat(told.xy);
      let_ *= clamp(0.5 - box_distance(inside, uintBitsToFloat(clip_word(at, 3)), round_) * zoomed / max(length(inverse_.xy), 1e-6), 0.0, 1.0);
    }
    at = told.z;
  }
  cover *= let_;
#ifndef PROGRAM
  if (more.x == LAYER) cover = let_;
#endif
  float alpha = much.w;
  if (cover * alpha <= 0.002) discard;
  vec4 color = shade();
  if (role == FILL) color = mix(color, pose_part(pose, 6), pulled.z);
  if (role == STROKE) color = mix(color, pose_part(pose, 7), pulled.w);
  color.rgb = mix(color.rgb, vec3(1.0), whiter);
  alpha *= color.a * cover;
  made_ = vec4(color.rgb * alpha, alpha);
#ifdef BLENDS
  made_ = blend(what.y >> 8, texelFetch(there, ivec2(pixel() - place.xy), 0), made_);
#endif
}
`

/** The color of a pixel, for all that is no program. */
const PLAIN = `
vec4 shade() {
  uint kind = more.x, paint_ = what.x;
  if (kind == COLOR) return tint(paint_);
  if (kind == GRADIENT) return gradient(local, paint_);
  if (kind == IMAGE) return image(local, paint_);
  if (kind == LAYER) {
    vec4 color = clear_edge(layer, (page - region.xy) / region.zw);
    return vec4(color.rgb / max(color.a, 1e-4), color.a);
  }
  if (kind == BEHIND) {
    vec4 color = texture(under, (pixel() - below.xy) / below.zw);
    return vec4(color.rgb / max(color.a, 1e-4), color.a);
  }
  // One whose program is not ready, or did not compile: its colors, at a slant.
  vec2 uv = pair(paint_ + 9u) * local.x + pair(paint_ + 11u) * local.y + pair(paint_ + 13u);
  float along = clamp((uv.x + uv.y) * 0.5, 0.0, 1.0) * float(max(word(paint_ + 1u), 1u) - 1u);
  uint from = uint(along);
  return mix(tint(word(paint_ + 21u + from)), tint(word(paint_ + 21u + min(from + 1u, 7u))), fract(along));
}
`

/** How a program sees its layer without it, and what is under that. */
const SIGHT = `
vec2 column[3];
vec3 pixels[3];
vec4 seen_layer(vec2 uv) {
  vec2 at = column[0] * uv.x + column[1] * uv.y + column[2];
  vec4 color = clear_edge(layer, (at - region.xy) / region.zw);
  return vec4(color.rgb / max(color.a, 1e-4), color.a);
}
vec4 seen_under(vec2 uv, float blur) {
  vec2 at_ = column[0] * uv.x + column[1] * uv.y + column[2];
  vec3 at = pixels[0] * at_.x + pixels[1] * at_.y + pixels[2];
  vec2 on = (at.xy / at.z - below.xy) / below.zw;
  float far = blur * zoom;
  if (far < 0.5) return vec4(textureLod(under, on, 0.0).rgb, 1.0);
  vec4 sum = vec4(0.0);
  float lod = max(log2(far) - 1.0, 0.0);
  for (int i = 0; i < 24; i++) {
    float r = sqrt((float(i) + 0.5) / 24.0) * 2.0, a = float(i) * 2.39996;
    sum += vec4(textureLod(under, on + vec2(cos(a), sin(a)) * r * far / below.zw, lod).rgb, 1.0) * exp(-r * r * 0.5);
  }
  return vec4(sum.rgb / sum.a, 1.0);
}
`

/** What a program is told, by the names it has for it: set for each pixel before it runs. */
const TOLD = `
vec2 size, mouse;
vec4 corners, iMouse, colors[8];
float time, hover, press, iTime, iTimeDelta;
vec3 iResolution;
int count, iFrame;
`

const RUN = `
void load(uint told);
vec4 run(vec2 uv);

vec4 shade() {
  uint told = what.x, pose = more.y;
  size = pair(told + 3u);
  corners = four(told + 5u);
  if ((more.z & 0xffu) != 0u && pose != 0u) corners = mix(corners, vec4(pulled.x), pulled.y);
  time = now * number(told + 2u);
  vec4 pointer = pose_part(pose, 10);
  mouse = pointer.xy;
  hover = pointer.z;
  press = pointer.w;
  count = int(word(told + 1u));
  for (uint i = 0u; i < 8u; i++) colors[i] = tint(word(told + 21u + i));
  iResolution = vec3(size, 1.0);
  iTime = time;
  iFrame = int(time * 60.0);
  iTimeDelta = 1.0 / 60.0;
  iMouse = vec4(mouse.x * size.x, (1.0 - mouse.y) * size.y, 0.0, 0.0);
  for (int i = 0; i < 3; i++) {
    column[i] = pair(told + 15u + uint(i) * 2u);
    // The way from its page to the pixels of the target, all in one.
    vec3 at = vec3(i == 0, i == 1, i == 2);
    if (pose != 0u) at = through(pose, 0, at);
    if (turned) at = through(undo, at);
    pixels[i] = vec3(at.xy * zoom + origin * at.z, at.z);
  }
  load(told);
  vec4 color = run(pair(told + 9u) * local.x + pair(told + 11u) * local.y + pair(told + 13u));
  return clamp(mix(color, vec4(0.0), isnan(color)), 0.0, 1.0);
}
`

/** Here `pow` of a number below 0 is nothing, and in FastPencil what it is in C: this makes it that. */
const POW = `
float pow_(float a, float b) { return b == 0.0 ? 1.0 : a < 0.0 && b == floor(b) ? (mod(b, 2.0) == 0.0 ? 1.0 : -1.0) * pow(-a, b) : pow(a, b); }
vec2 pow_(vec2 a, vec2 b) { return vec2(pow_(a.x, b.x), pow_(a.y, b.y)); }
vec3 pow_(vec3 a, vec3 b) { return vec3(pow_(a.xy, b.xy), pow_(a.z, b.z)); }
vec4 pow_(vec4 a, vec4 b) { return vec4(pow_(a.xy, b.xy), pow_(a.zw, b.zw)); }
#define pow pow_
`

/** The names of the shader's own things, which a program may want for its own. */
const NAMES = new Set()
for (const text of [VERTEX, PIXELS, SIGHT, PLAIN, RUN]) {
  for (const [, name] of text.matchAll(/^(?:float|uint|bool|void|u?vec[234]) (\w+)[([]/gm)) NAMES.add(name)
  for (const [, names] of text.matchAll(/^(?:uniform|const|flat in|flat out|in|out) \w+ ([^;]+);/gm)) for (const name of names.split(',')) NAMES.add(name.trim().split(/\W/)[0])
}
NAMES.delete('main')
const NAMED = new RegExp(`\\b(${[...NAMES].join('|')})\\b`, 'g')

/** All of ours is called `fp_…`, in every shader: then none of it is in the way of a program. */
const owned = (/** @type {string} */ text) => text.replace(NAMED, 'fp_$1')

const defined = (/** @type {string} */ text, /** @type {string[]} */ names) => text.replace('\n', `\n${names.map((name) => `#define ${name}\n`).join('')}`)

/** A number a program declares, whose value it is told. */
const NUMBER = /\buniform\s+(?:(?:highp|mediump|lowp)\s+)?float\s+\w+\s*(?:=[^;]*)?;/g

export const vertex = owned(VERTEX)

export const plain = (/** @type {boolean} */ blends) => defined(owned(PIXELS + PLAIN), blends ? ['BLENDS'] : [])

/**
 * A program as a whole shader. It comes after all that is ours, so that what it defines changes
 * nothing there.
 * @param {{ source: string, numbers: string[], toy: boolean }} program
 * @param {boolean} blends
 */
export function programmed({ source, numbers, toy }, blends) {
  const theirs = source.replace(/^[ \t]*#[ \t]*(version|extension)\b[^\n]*/gm, '').replace(/\bprecision\s+\w+\s+\w+\s*;/g, '').replace(NUMBER, '')
  return defined(owned(PIXELS + SIGHT) + TOLD + owned(RUN), blends ? ['PROGRAM', 'BLENDS'] : ['PROGRAM']) + `
vec4 content(vec2 uv) { return fp_seen_layer(uv); }
vec4 behind(vec2 uv, float blur) { return fp_seen_under(uv, blur); }
vec4 behind(vec2 uv) { return fp_seen_under(uv, 0.0); }
${numbers.map((name) => `float ${name};`).join('\n')}
void fp_load(uint fp_told) {
${numbers.map((name, at) => `  ${name} = fp_number(fp_told + ${29 + at}u);`).join('\n')}
}
vec2 fp_flipped(vec2 at) { return vec2(at.x, 1.0 - at.y) * size; }
${POW}
#line 1
${theirs}
vec4 fp_run(vec2 fp_uv) {
  vec4 fp_color;
  ${toy ? 'mainImage(fp_color, fp_flipped(fp_uv)); fp_color.a = 1.0;' : 'fp_color = paint(fp_uv);'}
  return fp_color;
}
`
}

/** Three corners that cover all there is; `uv` has its first row on top. */
export const COVER = `#version 300 es
out highp vec2 uv;
void main() {
  uv = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}
`

/** A texture gone over with a Gaussian along one axis, two texels at a time. */
export const BLUR = `#version 300 es
precision highp float;
uniform highp sampler2D from;
uniform vec2 along;
uniform float deviation, level;
uniform bool open;        // whether past its edge there is nothing
in vec2 uv;
out vec4 made;
vec4 take(vec2 at) {
  vec4 color = textureLod(from, at, level);
  if (!open) return color;
  vec2 size = vec2(textureSize(from, 0)), edge = clamp(at * size + 0.5, 0.0, 1.0) * clamp((1.0 - at) * size + 0.5, 0.0, 1.0);
  return color * edge.x * edge.y;
}
void main() {
  float s = max(deviation, 0.01);
  int reach = min(int(ceil(s * 3.0)), 24);
  vec4 sum = take(uv);
  float whole = 1.0;
  for (int i = 1; i <= reach; i += 2) {
    float a = exp(-float(i * i) / (2.0 * s * s)), b = exp(-float((i + 1) * (i + 1)) / (2.0 * s * s));
    vec2 by = along * (float(i) + b / max(a + b, 1e-9));
    sum += (take(uv + by) + take(uv - by)) * (a + b);
    whole += 2.0 * (a + b);
  }
  made = sum / whole;
}
`

/** The canvas: points at rest, 24 apart. A ring spreads through them from where a hand has just worked. */
export const LATTICE = [`#version 300 es
precision highp float;
uniform vec2 size, origin, hand;
uniform vec4 agent;
uniform float dense, time;
uniform bool pale, flip;
out vec2 from;
flat out vec4 color;
flat out float radius;
void main() {
  int across = int(ceil(size.x / 24.0)) + 1;
  vec2 at = (vec2(gl_InstanceID % across, gl_InstanceID / across) - 0.5) * 24.0 + origin;
  float far = length(at - hand);
  float wave = agent.a * smoothstep(90.0, 0.0, abs(far - time * 900.0)) * smoothstep(900.0, 60.0, far);
  radius = 0.75 + 1.7 * wave;
  from = (vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.0 - 1.0) * (radius + 1.0);
  color = vec4(mix(pale ? vec3(6, 7, 7) / 255.0 : vec3(233, 236, 228) / 255.0, agent.rgb, wave), 1.0) * (0.17 + 0.75 * wave);
  vec2 place = (at + from) / size;
  gl_Position = vec4(place.x * 2.0 - 1.0, (place.y * 2.0 - 1.0) * (flip ? -1.0 : 1.0), 0.0, 1.0);
}
`, `#version 300 es
precision highp float;
uniform float dense;
in vec2 from;
flat in vec4 color;
flat in float radius;
out vec4 made;
void main() { made = color * smoothstep(0.5 / dense, -0.5 / dense, length(from) - radius); }
`]
