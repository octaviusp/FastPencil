// Draws every primitive of a scene in one instanced call. Coverage is computed, never sampled:
// boxes by distance, outlines by the curves that cross a pixel's row and column (after Eric
// Lengyel's Slug), shadows by the Gaussian's integral. Any zoom is exact.
#include <metal_stdlib>
using namespace metal;

// Whether it sees what is on the target already, to blend with it in its own way.
constant bool FETCH [[function_constant(0)]];
// Whether it draws the interface, whose signals no design has.
constant bool SIGNALS [[function_constant(1)]];

struct Prim {
    float4 matrix;
    float4 rect;
    float4 radii;
    float2 offset;
    float2 params;
    uint paint;
    uint kind;
    uint shape;
    uint clip;
    float opacity;
    uint paint_kind;
    uint pose;
    uint role;
};

struct Clip {
    float4 bounds;
    float4 inverse;
    float2 offset;
    uint parent;
    uint tested;      // 1 to test it, 2 when its pose may round it; the rest is its pose
    float4 rect;
    float4 radii;
};

// Where a layer that moves is now: the page as drawn goes to the page as seen, and back.
struct Pose {
    float4 to[3];     // columns; then blur, opacity, radius
    float4 back[3];   // columns; then how much of the radius, the fill and the stroke
    float4 fill;
    float4 stroke;
    float4 shadows;
    float4 paints;
    float4 pointer;
};

struct View {
    float2 scale;     // page units to clip space
    float2 offset;
    float2 origin;    // the page's corner, in pixels
    float zoom;       // page units to pixels
    float fade;       // undoes the opacity of the layer drawn apart
    float4 undo[3];   // undoes its pose
    float4 redo[3];
    float4 region;    // what the texture of a layer covers, on the page as drawn
    float4 under;     // what that of what is behind does, in pixels
    float time;
    float turned;     // whether undo does anything
    float2 pad;
};

struct Image { texture2d<float> texture; };

enum { BOX, RING, SHAPE, SHADOW, INNER_SHADOW, LIGHT };
enum { COLOR, GRADIENT, IMAGE, SHADER, LAYER, BEHIND };
enum { NONE, FILL, STROKE, CAST, OTHER_SHADOW, OTHER_FILL };

static float3 through(constant float4 *m, float3 at) { return m[0].xyz * at.x + m[1].xyz * at.y + m[2].xyz * at.z; }
static float3 through(device const float4 *m, float3 at) { return m[0].xyz * at.x + m[1].xyz * at.y + m[2].xyz * at.z; }

struct Varying {
    float4 position [[position]];
    float bounds [[clip_distance]] [4];
    float2 local;
    float2 page;
    float per [[flat]];   // pixels per unit of the primitive's own space
    uint index [[flat]];
};

struct Fragment {
    float4 position [[position]];
    float2 local;
    float2 page;
    float per [[flat]];
    uint index [[flat]];
};

vertex Varying draw_vertex(uint corner [[vertex_id]], uint index [[instance_id]],
                           device const Prim *prims [[buffer(0)]], device const Clip *clips [[buffer(1)]],
                           constant View &view [[buffer(2)]], device const Pose *poses [[buffer(5)]]) {
    device const Prim &p = prims[index];
    uint kind = p.kind & 0xff;
    Varying out;
    float2 across = float2(length(p.matrix.xy), length(p.matrix.zw)) * view.zoom;
    float per = max(across.x, across.y);
    float grow = 1.0 / max(per, 1e-6);
    // A pose may make it smaller, and its edge still takes a pixel.
    if (p.pose) grow *= 4.0;
    if (kind == RING || kind == LIGHT) grow += max(p.params.y, 0.0);
    if (kind == SHADOW) grow += p.params.x * 3.0;
    float2 low = p.rect.xy - grow, high = p.rect.zw + grow;
    // The clip around an inner shadow is the box that shows it.
    if (kind == INNER_SHADOW) { low = min(low, clips[p.clip].rect.xy); high = max(high, clips[p.clip].rect.zw); }
    // What was drawn apart is as large as its texture, whose blur goes past its edge.
    if (p.paint_kind == LAYER) { low = view.region.xy; high = low + view.region.zw; }
    float2 local = mix(low, high, float2(corner & 1, corner >> 1));
    float2 page = p.matrix.xy * local.x + p.matrix.zw * local.y + p.offset;
    float3 at = float3(page, 1);
    if (p.pose) at = through(poses[p.pose].to, at);
    if (view.turned > 0) at = through(view.undo, at);
    out.position = float4(at.xy * view.scale + view.offset * at.z, 0, at.z);
    float4 bounds = p.clip == ~0u ? float4(-1e9, -1e9, 1e9, 1e9) : clips[p.clip].bounds;
    out.bounds[0] = page.x - bounds.x;
    out.bounds[1] = page.y - bounds.y;
    out.bounds[2] = bounds.z - page.x;
    out.bounds[3] = bounds.w - page.y;
    out.local = local;
    out.page = page;
    out.per = per;
    out.index = index;
    // Nothing to see in less than a third of a pixel.
    float2 size = (p.rect.zw - p.rect.xy) * across;
    if (max(size.x, size.y) < 0.35 && kind != SHADOW && !p.pose) out.position = float4(2, 2, 0, 1);
    return out;
}

static float box_distance(float2 at, float4 rect, float4 radii) {
    float2 center = (rect.xy + rect.zw) * 0.5, from = at - center;
    float radius = from.x < 0 ? (from.y < 0 ? radii.x : radii.w) : (from.y < 0 ? radii.y : radii.z);
    float2 q = abs(from) - (rect.zw - rect.xy) * 0.5 + radius;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - radius;
}

// Which of a curve's two crossings with a ray count, by the signs of its three points.
static uint crossings(float a, float b, float c) {
    uint shift = (a < 0 ? 1u : 0u) | (b < 0 ? 2u : 0u) | (c < 0 ? 4u : 0u);
    return (0x2E74u >> shift) & 0x0101u;
}

// Where a curve crosses the ray along `x`, in the curve's own units.
static float2 solve(float2 p1, float2 p2, float2 p3) {
    float2 a = p1 - p2 * 2.0 + p3, b = p1 - p2;
    float t1, t2;
    if (abs(a.y) < 1e-5 * (abs(b.y) + 1e-6) + 1e-9) {
        t1 = t2 = p1.y * 0.5 / b.y;
    } else {
        float root = sqrt(max(b.y * b.y - a.y * p1.y, 0.0));
        t1 = (b.y - root) / a.y;
        t2 = (b.y + root) / a.y;
    }
    return float2((a.x * t1 - b.x * 2.0) * t1 + p1.x, (a.x * t2 - b.x * 2.0) * t2 + p1.x);
}

static float shape_coverage(float2 at, float2 per, uint head, device const uint *words) {
    uint bands = words[head] & 0xffff;
    bool even_odd = words[head] >> 16;
    float2 corner = float2(as_type<float>(words[head + 1]), as_type<float>(words[head + 2]));
    float2 scale = float2(as_type<float>(words[head + 3]), as_type<float>(words[head + 4]));
    uint2 band = uint2(clamp((at - corner) * scale, 0.0, float(bands - 1)));
    float2 cover = 0, weight = 0;
    for (uint axis = 0; axis < 2; axis++) {
        uint entry = head + 5 + (axis * bands + (axis == 0 ? band.y : band.x)) * 2;
        uint first = words[entry], count = words[entry + 1];
        for (uint i = 0; i < count; i++) {
            uint c = words[first + i];
            float2 p1 = float2(as_type<float>(words[c]), as_type<float>(words[c + 1])) - at;
            float2 p2 = float2(as_type<float>(words[c + 2]), as_type<float>(words[c + 3])) - at;
            float2 p3 = float2(as_type<float>(words[c + 4]), as_type<float>(words[c + 5])) - at;
            if (axis == 1) { p1 = p1.yx; p2 = p2.yx; p3 = p3.yx; }
            if (max(max(p1.x, p2.x), p3.x) * per[axis] < -0.5) break;
            uint code = crossings(p1.y, p2.y, p3.y);
            if (code == 0) continue;
            float2 r = solve(p1, p2, p3) * per[axis];
            if (code & 1) {
                cover[axis] += saturate(r.x + 0.5);
                weight[axis] = max(weight[axis], saturate(1.0 - abs(r.x) * 2.0));
            }
            if (code > 1) {
                cover[axis] -= saturate(r.y + 0.5);
                weight[axis] = max(weight[axis], saturate(1.0 - abs(r.y) * 2.0));
            }
        }
    }
    if (even_odd) {
        cover = 1.0 - abs(1.0 - fract(abs(cover) * 0.5) * 2.0);
    } else {
        cover = abs(cover);
    }
    float mixed = (cover.x * weight.x + cover.y * weight.y) / max(weight.x + weight.y, 1.0 / 65536.0);
    return saturate(max(mixed, min(cover.x, cover.y)));
}

// How far around a box a point near its edge is, clockwise from the top left, in units.
static float around(float2 at, float4 rect) {
    float2 size = rect.zw - rect.xy, in = clamp(at - rect.xy, 0.0, size), out = size - in;
    float near = min(min(in.x, in.y), min(out.x, out.y));
    if (near == in.y) return in.x;
    if (near == out.x) return size.x + in.y;
    if (near == out.y) return size.x + size.y + out.x;
    return size.x * 2.0 + size.y + out.y;
}

// Two lights opposite each other: a bright head, a tail that fades, and a soft shine. The first
// value is how much shows, the second how white it is.
static float2 light(float2 at, float4 rect, float4 radii, float2 params, float per) {
    float2 size = rect.zw - rect.xy;
    float length = (size.x + size.y) * 2.0;
    float behind = fract((params.x - around(at, rect) / length) * 2.0);
    float tail = pow(saturate(1.0 - behind / 0.62), 2.2);
    // The head's round front, a few units ahead of it.
    float ahead = (1.0 - behind) * length * 0.5 / params.y;
    tail = max(tail, exp(-ahead * ahead * 6.0));
    float d = abs(box_distance(at, rect, radii));
    float line = saturate(1.25 * 0.5 * per + 0.5 - d * per);
    float shine = exp(-(d * d) / (params.y * params.y) * 7.0) * 0.34;
    return float2(max(line, shine) * tail, line * pow(tail, 5.0) * 0.8);
}

static float2 erf2(float2 x) {
    float2 s = sign(x), a = abs(x);
    x = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    x *= x;
    return s - s / (x * x);
}

// A Gaussian blur of a rounded box, exact along x and sampled along y (after Evan Wallace).
static float blurred_box(float2 at, float4 rect, float4 radii, float sigma) {
    float2 half_size = (rect.zw - rect.xy) * 0.5, from = at - (rect.xy + rect.zw) * 0.5;
    if (min(half_size.x, half_size.y) <= 0) return 0;
    float radius = from.x < 0 ? (from.y < 0 ? radii.x : radii.w) : (from.y < 0 ? radii.y : radii.z);
    float low = from.y - half_size.y, high = from.y + half_size.y;
    float start = clamp(-3.0 * sigma, low, high), end = clamp(3.0 * sigma, low, high);
    float step = (end - start) / 6.0, y = start + step * 0.5, value = 0;
    for (int i = 0; i < 6; i++) {
        float delta = min(half_size.y - radius - abs(from.y - y), 0.0);
        float curved = half_size.x - radius + sqrt(max(0.0, radius * radius - delta * delta));
        float2 integral = 0.5 + 0.5 * erf2((from.x + float2(-curved, curved)) * (sqrt(0.5) / sigma));
        value += (integral.y - integral.x) * exp(-(y * y) / (2.0 * sigma * sigma)) / (sqrt(2.0 * M_PI_F) * sigma) * step;
        y += step;
    }
    return saturate(value);
}

static float4 gradient(float2 at, uint head, device const uint *words) {
    uint kind = words[head] & 0xff, count = words[head] >> 8;
    device const float *f = (device const float *)(words + head + 1);
    float2 unit = at / float2(f[0], f[1]);
    float2 g = float2(f[2] * unit.x + f[4] * unit.y + f[6], f[3] * unit.x + f[5] * unit.y + f[7]);
    float2 round = g * 2.0 - 1.0;
    float t = g.x;
    if (kind == 1) t = length(round);
    if (kind == 2) t = fract(atan2(round.y, round.x) / (2.0 * M_PI_F) + 1.0);
    if (kind == 3) t = abs(round.x) + abs(round.y);
    device const uint *stops = words + head + 9;
    float before = as_type<float>(stops[0]);
    float4 color = unpack_unorm4x8_to_float(stops[1]);
    for (uint i = 1; i < count; i++) {
        float next = as_type<float>(stops[i * 2]);
        color = mix(color, unpack_unorm4x8_to_float(stops[i * 2 + 1]), saturate((t - before) / max(next - before, 1e-6)));
        before = next;
    }
    return color;
}

static float4 image(float2 at, uint head, device const uint *words, device const Image *images) {
    constexpr sampler smooth(filter::linear, mip_filter::linear, address::clamp_to_edge, max_anisotropy(4));
    constexpr sampler tiled(filter::linear, mip_filter::linear, address::repeat);
    device const float *f = (device const float *)(words + head + 2);
    texture2d<float> texture = images[words[head]].texture;
    uint fit = words[head + 1];
    float2 box = float2(f[0], f[1]), size = float2(texture.get_width(), texture.get_height());
    float2 uv = at / box;
    if (fit == 2) {
        uv = float2(f[2] * uv.x + f[4] * uv.y + f[6], f[3] * uv.x + f[5] * uv.y + f[7]);
    } else if (fit == 3) {
        return texture.sample(tiled, at / size);
    } else {
        float2 ratio = box / size;
        float2 shown = size * (fit == 0 ? max(ratio.x, ratio.y) : min(ratio.x, ratio.y));
        uv = (at - (box - shown) * 0.5) / shown;
        if (fit == 1 && (any(uv < 0) || any(uv > 1))) return 0;
    }
    float4 color = texture.sample(smooth, uv);
    // Decoded images carry their alpha multiplied in.
    return float4(color.rgb / max(color.a, 1e-4), color.a);
}

// How two colors blend, as CSS defines it: `under` is what is there, `over` what goes on it.
static float luminosity(float3 c) { return dot(c, float3(0.3, 0.59, 0.11)); }

static float3 lit(float3 c, float to) {
    c += to - luminosity(c);
    float low = min(c.r, min(c.g, c.b)), high = max(c.r, max(c.g, c.b));
    if (low < 0) c = to + (c - to) * to / max(to - low, 1e-6);
    if (high > 1) c = to + (c - to) * (1 - to) / max(high - to, 1e-6);
    return c;
}

static float saturation(float3 c) { return max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b)); }

static float3 saturated(float3 c, float to) {
    float low = min(c.r, min(c.g, c.b));
    return (c - low) * to / max(saturation(c), 1e-6);
}

static float3 blended(uint mode, float3 under, float3 over) {
    switch (mode) {
        case 1: return under * over;
        case 2: return under + over - under * over;
        case 3: return select(1 - 2 * (1 - under) * (1 - over), 2 * under * over, under <= 0.5);
        case 4: return min(under, over);
        case 5: return max(under, over);
        case 6: return select(min(1.0, under / max(1 - over, 1e-6)), float3(0), under <= 0);
        case 7: return select(1 - min(1.0, (1 - under) / max(over, 1e-6)), float3(1), under >= 1);
        case 8: return select(1 - 2 * (1 - under) * (1 - over), 2 * under * over, over <= 0.5);
        case 9: {
            float3 d = select(sqrt(under), ((16 * under - 12) * under + 4) * under, under <= 0.25);
            return select(under + (2 * over - 1) * (d - under), under - (1 - 2 * over) * under * (1 - under), over <= 0.5);
        }
        case 10: return abs(under - over);
        case 11: return under + over - 2 * under * over;
        case 12: return lit(saturated(over, saturation(under)), luminosity(under));
        case 13: return lit(saturated(under, saturation(over)), luminosity(under));
        case 14: return lit(over, luminosity(under));
        case 15: return lit(under, luminosity(over));
        default: return over;
    }
}

// Both with their alpha multiplied in.
static float4 blend(uint mode, float4 under, float4 over) {
    if (mode == 16) return min(under + over, 1.0);
    float3 mixed = blended(mode, under.rgb / max(under.a, 1e-4), over.rgb / max(over.a, 1e-4));
    return float4(over.rgb * (1 - under.a) + mixed * over.a * under.a + under.rgb * (1 - over.a), over.a + under.a * (1 - over.a));
}

constexpr sampler clear_edge(filter::linear, mip_filter::linear, address::clamp_to_zero);
constexpr sampler near_edge(filter::linear, mip_filter::linear, address::clamp_to_edge);

// PROGRAM

#ifndef PROGRAM
// The interface's signals, computed where they show. An agent has marks of its own, by number:
// 0 dots, 1 lines, 2 cells, 3 rings. All sizes are points; `edge` is half a pixel in them.
enum { MARKS = 16, SIGN, HATCH, SEED, WORDMARK, TRAIL };
constant float3 DARK = float3(6, 7, 7) / 255, BONE = float3(233, 236, 228) / 255;

static float hash(float2 p) {
    float3 q = fract(float3(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

static float noise(float2 p) {
    float2 i = floor(p), f = fract(p), u = f * f * (3 - 2 * f);
    return mix(mix(hash(i), hash(i + float2(1, 0)), u.x), mix(hash(i + float2(0, 1)), hash(i + 1), u.x), u.y);
}

static float below(float edge, float d) { return smoothstep(edge, -edge, d); }

// What a layer is before it is there: its agent's marks, as dense as what is under them is light,
// and a front of 8 point cells that uncovers it. `radii`: kind, whether it runs, the least density
// and how much of what is under them they hide. `params`: how far the front is, and whether it
// goes straight down. At 0 there is no front yet, and at 1 nothing is left to cover.
static float4 marks(float2 at, float2 size, float4 radii, float2 params, float3 agent, float3 there, float time, float edge) {
    uint kind = uint(radii.x);
    float run = time * radii.y, done = params.x;
    if (done >= 1) return 0;
    float2 block = floor(at / 8), mid = (block * 8 + 4) / size;
    float ragged = noise(block * 0.16 + float2(radii.x * 17, run * 0.25)) - 0.5;
    float t = params.y > 0 ? done - mid.y + ragged * 0.08 : done * 1.24 - 0.12 - dot(mid, float2(0.16, 0.84)) + ragged * 0.36 * smoothstep(0.0, 0.12, done);
    float line = clamp(4 / size.y, 0.01, 0.1);
    if (done > 0 && t > line) return 0;
    if (done > 0 && t > -line) return float4(agent, 1);
    float bright = max(luminosity(there), radii.z);
    float left = done > 0 ? mix(0.42, 1.0, smoothstep(-0.7, 0.0, t)) : 0.5;
    float on = 0;
    if (kind == 0) {
        float2 cell = (floor(at / 6) + 0.5) * 6;
        on = below(edge, length(at - cell) - left * (0.35 + 2.3 * bright));
    } else if (kind == 1) {
        float bend = at.x + 7 * sin(at.y * 0.021 + run * 0.8) + 5 * bright;
        on = below(edge / 3, abs(fract(bend / 6) - 0.5) * 2 - left * (0.10 + 0.55 * bright));
    } else if (kind == 2) {
        float2 cell = floor(at / 9);
        on = step(hash(cell + floor(run * 2 + hash(cell) * 7)), left * (0.06 + 0.62 * bright));
    } else {
        float far = length(at - size * float2(0.5, 1));
        on = below(edge / 4, abs(fract((far - run * 9) / 8) - 0.5) * 2 - left * (0.08 + 0.5 * bright));
    }
    return float4(mix(DARK, agent * (done > 0 ? mix(0.5, 1.0, left) : 0.62), on), max(on, radii.w));
}

// An agent's sign: how much ink there is on its color. `radii`: kind, whether it runs.
static float sign_ink(float2 uv, float4 radii, float time, float edge) {
    uint kind = uint(radii.x);
    float2 q = uv * 4, cell = floor(q);
    float t = time * radii.y;
    edge *= 4;
    if (kind == 0) return below(edge, length(fract(q) - 0.5) - 0.28 - 0.1 * sin(t * 3 - cell.x - cell.y));
    if (kind == 1) return below(edge, abs(fract(q.x + 0.22 * sin(uv.y * 6 + t * 2.4)) - 0.5) - 0.22);
    if (kind == 2) return fmod(cell.x + cell.y + floor(t * 1.6), 2.0);
    return below(edge, abs(fract(length(uv - 0.5) * 4.4 - t * 0.8) - 0.5) - 0.22);
}

// Points set by the golden angle. `radii`: the gap, how far it has grown, whether it runs.
static float4 seed(float2 q, float2 size, float4 radii, float3 agent, float time, float edge) {
    float gap = radii.x, most = min(size.x, size.y) * 0.5 - gap, r = length(q) / gap;
    float2 ink = 0;
    float inner = max(r - 1.3, 0.0), first = floor(inner * inner), t = time * radii.z;
    if (r * gap > most + gap) return 0;
    for (uint i = 0; i < 150; i++) {
        float k = first + float(i), ring = sqrt(k + 0.5);
        if (ring > r + 1.3 || ring * gap > most * radii.y) break;
        float a = k * 2.3999632 + t * 0.05;
        float wave = 0.5 + 0.5 * sin(ring * 0.9 - t * 1.1 + 2 * sin(a * 3));
        float bead = 0.36 * gap * (0.35 + 0.95 * wave) * smoothstep(0.0, 1.5, radii.y * most / gap - ring + 0.6);
        float on = below(edge, length(q - float2(cos(a), sin(a)) * ring * gap) - bead);
        ink = max(ink, on * float2(0.35 + 0.65 * wave, smoothstep(0.86, 1.0, wave)));
    }
    return float4(mix(BONE, agent, ink.y), ink.x);
}

// FASTPENCIL in cells, 4 by 5 a letter. A slow front reads it again in lines.
static float4 wordmark(float2 uv, float2 size, float3 signal, float time) {
    constexpr int LETTERS[10] = {1019528, 1023897, 1019679, 1009254, 1023880, 1019535, 647097, 1017999, 419430, 559247};
    float column = clamp(uv.x, 0.0, 0.9999) * 47;
    int letter = int(column / 5), x = int(fmod(column, 5.0));
    // The I is two cells wide.
    if (column >= 40) { letter = column < 43 ? 8 : 9; x = int(column < 43 ? column - 39 : column - 43); }
    int y = int(clamp(uv.y, 0.0, 0.9999) * 5);
    if (x > 3 || !(LETTERS[letter] >> ((4 - y) * 4 + 3 - x) & 1)) return 0;
    float front = fract(time * 0.07) * 1.8 - 0.4;
    float near = smoothstep(0.16, 0.0, abs(uv.x + 0.06 * (noise(float2(uv.y * 9, time)) - 0.5) - front));
    return float4(near >= 0.5 ? signal : BONE, step(near * 0.62, fract(uv.y * size.y / 4)));
}

static float4 signal(uint kind, device const Prim &p, float2 local, float3 paint, float3 there, float time, float edge) {
    float2 size = p.rect.zw - p.rect.xy, at = local - p.rect.xy;
    switch (kind) {
        case MARKS: return marks(at, size, p.radii, p.params, paint, there, time, edge);
        case SIGN: return float4(paint, sign_ink(at / size, p.radii, time, edge / size.x));
        case HATCH: return float4(paint, 0.5 * below(edge / 9 + 0.05, abs(fract((at.x + at.y - time * p.params.x * 7) / 9) - 0.5) * 2 - 0.27));
        case SEED: return seed(at - size * 0.5, size, p.radii, paint, time, edge);
        // Around the box `radii.y` inside its own, whose corners are `radii.x`.
        case TRAIL: {
            float2 lit = light(local, p.rect + float4(1, 1, -1, -1) * p.radii.y, float4(p.radii.x), float2(fract(time * 0.22), p.radii.y), 0.5 / edge);
            return float4(mix(paint, 1.0, lit.y), lit.x);
        }
        default: return wordmark(at / size, size, paint, time);
    }
}
#endif

fragment float4 draw_fragment(Fragment in [[stage_in]], device const Prim *prims [[buffer(0)]],
                              device const Clip *clips [[buffer(1)]], constant View &view [[buffer(2)]],
                              device const uint *words [[buffer(3)]], device const Image *images [[buffer(4)]],
                              device const Pose *poses [[buffer(5)]],
                              texture2d<float> layer [[texture(0)]], texture2d<float> under [[texture(1)]],
                              float4 there [[color(0), function_constant(FETCH)]]) {
    device const Prim &p = prims[in.index];
    device const Pose &pose = poses[p.pose];
    uint kind = p.kind & 0xff, role = p.role & 0xff;
    float2 step = fwidth(in.local);
    float per = in.per;
    float4 radii = p.radii;
    if (p.pose) {
        float2 across = float2(length(float2(dfdx(in.local.x), dfdy(in.local.x))), length(float2(dfdx(in.local.y), dfdy(in.local.y))));
        per = 1.0 / max(max(across.x, across.y), 1e-6);
        if (role) {
            float2 size = p.rect.zw - p.rect.xy;
            radii = mix(radii, min(pose.to[2].w, min(size.x, size.y) * 0.5), pose.back[0].w);
        }
    }
    float cover = 1, whiter = 0;
    switch (kind) {
        case BOX: cover = saturate(0.5 - box_distance(in.local, p.rect, radii) * per); break;
        case RING: {
            float d = box_distance(in.local, p.rect, radii);
            // A line thinner than a pixel fades instead of breaking up.
            float width = (p.params.y - p.params.x) * per;
            float middle = (p.params.y + p.params.x) * 0.5;
            cover = saturate(max(width, 1.0) * 0.5 + 0.5 - abs(d - middle) * per) * min(width, 1.0);
            break;
        }
        case SHAPE: cover = shape_coverage(in.local, 1.0 / max(step, 1e-9), p.shape, words); break;
        case SHADOW: cover = blurred_box(in.local, p.rect, radii, p.params.x); break;
        case INNER_SHADOW: cover = 1.0 - blurred_box(in.local, p.rect, radii, p.params.x); break;
        case LIGHT: {
            float2 lit = light(in.local, p.rect, radii, p.params, per);
            cover = lit.x;
            whiter = lit.y;
            break;
        }
#ifndef PROGRAM
        default: if (SIGNALS) cover = saturate(0.5 - box_distance(in.local, p.rect, 0) * per);
#endif
    }
    float around = 1;   // how much its clips let through
    for (uint at = p.clip; at != ~0u; at = clips[at].parent) {
        device const Clip &clip = clips[at];
        if (!(clip.tested & 1)) continue;
        uint on = clip.tested >> 2;
        float2 page = in.page;
        float zoom = p.pose ? 1.0 / max(length(float2(dfdx(page.x), dfdy(page.x))), 1e-6) : view.zoom;
        if (on != p.pose) {
            // It stands on another pose: from the pixel, back to the page as that one drew it.
            float3 seen = float3((in.position.xy - view.origin) / view.zoom, 1);
            if (view.turned > 0) seen = through(view.redo, seen);
            seen = through(poses[on].back, seen);
            page = seen.xy / seen.z;
            zoom = 1.0 / max(length(float2(dfdx(page.x), dfdy(page.x))), 1e-6);
        }
        float4 corners = clip.radii;
        if (clip.tested & 2) corners = mix(corners, poses[on].to[2].w, poses[on].back[0].w);
        float2 local = clip.inverse.xy * page.x + clip.inverse.zw * page.y + clip.offset;
        around *= saturate(0.5 - box_distance(local, clip.rect, corners) * zoom / max(length(clip.inverse.xy), 1e-6));
    }
    cover *= around;
#ifndef PROGRAM
    if (p.paint_kind == LAYER) cover = around;
#endif
    float alpha = p.opacity;
    if (p.pose) {
        alpha *= pose.to[1].w * view.fade;
        uint act = p.role >> 8;
        if (role == CAST) alpha *= 1.0 - max(max(pose.shadows.x, pose.shadows.y), max(pose.shadows.z, pose.shadows.w));
        if (role == OTHER_SHADOW) alpha *= pose.shadows[act];
        if (role == OTHER_FILL) alpha *= pose.paints[act];
    }
    if (cover * alpha <= 0.002) discard_fragment();
    float4 color;
#ifdef PROGRAM
    device const uint *told = words + p.paint;
    device const float *f = (device const float *)(told + 2);
    Program program;
    program.size = float2(f[1], f[2]);
    program.corners = role && p.pose ? mix(float4(f[3], f[4], f[5], f[6]), pose.to[2].w, pose.back[0].w) : float4(f[3], f[4], f[5], f[6]);
    program.time = view.time * f[0];
    program.mouse = pose.pointer.xy;
    program.hover = pose.pointer.z;
    program.press = pose.pointer.w;
    program.count = int(told[1]);
    for (uint i = 0; i < 8; i++) program.colors[i] = unpack_unorm4x8_to_float(told[21 + i]);
    program.iResolution = float3(program.size, 1);
    program.iTime = program.time;
    program.iFrame = int(program.time * 60.0);
    program.iTimeDelta = 1.0 / 60.0;
    program.iMouse = float4(program.mouse.x * program.size.x, (1.0 - program.mouse.y) * program.size.y, 0, 0);
    program.seen_ = layer;
    program.under_ = under;
    program.region_ = view.region;
    program.below_ = view.under;
    program.column_[0] = float2(f[13], f[14]);
    program.column_[1] = float2(f[15], f[16]);
    program.column_[2] = float2(f[17], f[18]);
    // The way from its page to the pixels of the target, all in one.
    for (uint i = 0; i < 3; i++) {
        float3 at = i == 0 ? float3(1, 0, 0) : i == 1 ? float3(0, 1, 0) : float3(0, 0, 1);
        if (p.pose) at = through(pose.to, at);
        if (view.turned > 0) at = through(view.undo, at);
        program.pixels_[i] = float3(at.xy * view.zoom + view.origin * at.z, at.z);
    }
    program.zoom_ = view.zoom;
    program.load(told);
    color = program.shade(float2(f[7] * in.local.x + f[9] * in.local.y + f[11], f[8] * in.local.x + f[10] * in.local.y + f[12]));
    color = saturate(select(color, float4(0), isnan(color)));
#else
    if (p.paint_kind == COLOR) color = unpack_unorm4x8_to_float(p.paint);
    else if (p.paint_kind == GRADIENT) color = gradient(in.local, p.paint, words);
    else if (p.paint_kind == IMAGE) color = image(in.local, p.paint, words, images);
    else if (p.paint_kind == LAYER) {
        color = layer.sample(clear_edge, (in.page - view.region.xy) / view.region.zw);
        color.rgb /= max(color.a, 1e-4);
    } else if (p.paint_kind == BEHIND) {
        color = under.sample(near_edge, (in.position.xy - view.under.xy) / view.under.zw);
        color.rgb /= max(color.a, 1e-4);
    }
    // One whose program is not ready, or did not compile: its colors, at a slant.
    else {
        device const float *f = (device const float *)(words + p.paint + 2);
        float2 uv = float2(f[7] * in.local.x + f[9] * in.local.y + f[11], f[8] * in.local.x + f[10] * in.local.y + f[12]);
        float along = saturate((uv.x + uv.y) * 0.5) * float(max(words[p.paint + 1], 1u) - 1);
        uint first = uint(along);
        color = mix(unpack_unorm4x8_to_float(words[p.paint + 21 + first]), unpack_unorm4x8_to_float(words[p.paint + 21 + min(first + 1, 7u)]), fract(along));
    }
    if (SIGNALS && kind >= MARKS) {
        float4 made = signal(kind, p, in.local, color.rgb, FETCH ? there.rgb : float3(0), view.time, 0.5 / per);
        color = float4(made.rgb, color.a * made.a);
    }
#endif
    if (role == FILL) color = mix(color, pose.fill, pose.back[1].w);
    if (role == STROKE) color = mix(color, pose.stroke, pose.back[2].w);
    color.rgb = mix(color.rgb, 1.0, whiter);
    alpha *= color.a * cover;
    float4 made = float4(color.rgb * alpha, alpha);
    if (FETCH) made = blend(p.kind >> 8, there, made);
    return made;
}

#ifndef PROGRAM
// A texture gone over with a Gaussian along one axis, two texels at a time.
struct Pass { float4 position [[position]]; float2 uv; };
struct Smear { float2 step; float deviation; float level; };

vertex Pass blur_vertex(uint corner [[vertex_id]]) {
    float2 at = float2((corner << 1) & 2, corner & 2);
    return { float4(at * 2 - 1, 0, 1), float2(at.x, 1 - at.y) };
}

fragment float4 blur_fragment(Pass in [[stage_in]], constant Smear &smear [[buffer(0)]], constant bool &open [[buffer(1)]], texture2d<float> from [[texture(0)]]) {
    float s = max(smear.deviation, 0.01);
    int reach = min(int(ceil(s * 3.0)), 24);
    auto take = [&](float2 uv) { return open ? from.sample(clear_edge, uv, level(smear.level)) : from.sample(near_edge, uv, level(smear.level)); };
    float4 sum = take(in.uv);
    float whole = 1;
    for (int i = 1; i <= reach; i += 2) {
        float a = exp(-float(i * i) / (2 * s * s)), b = exp(-float((i + 1) * (i + 1)) / (2 * s * s));
        float2 by = smear.step * (float(i) + b / max(a + b, 1e-9));
        sum += (take(in.uv + by) + take(in.uv - by)) * (a + b);
        whole += 2 * (a + b);
    }
    return sum / whole;
}

// The canvas: points at rest, 24 apart, each a quad of its own so that what is between them costs
// nothing. A ring spreads through them from where a hand has just worked.
struct Lattice { float2 size; float2 origin; float2 hand; float2 across; float4 agent; float scale; float time; float light; };
struct Point { float4 position [[position]]; float2 from; float4 color [[flat]]; float radius [[flat]]; };

vertex Point lattice_vertex(uint corner [[vertex_id]], uint index [[instance_id]], constant Lattice &field [[buffer(0)]]) {
    uint across = uint(field.across.x);
    float2 at = (float2(index % across, index / across) - 0.5) * 24 + field.origin;
    float far = length(at - field.hand);
    float wave = field.agent.a * smoothstep(90.0, 0.0, abs(far - fract(field.time * 0.16) * 900)) * smoothstep(900.0, 60.0, far);
    Point out;
    out.radius = 0.75 + 1.7 * wave;
    out.from = (float2(corner & 1, corner >> 1) * 2 - 1) * (out.radius + 1);
    out.color = float4(mix(field.light > 0 ? DARK : BONE, field.agent.rgb, wave), 1) * (0.17 + 0.75 * wave);
    float2 place = (at + out.from) / field.size;
    out.position = float4(place.x * 2 - 1, 1 - place.y * 2, 0, 1);
    return out;
}

fragment float4 lattice_fragment(Point in [[stage_in]], constant Lattice &field [[buffer(0)]]) {
    return in.color * below(0.5 / field.scale, length(in.from) - in.radius);
}
#endif
