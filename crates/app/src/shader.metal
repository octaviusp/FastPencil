// Draws every primitive of a scene in one instanced call. Coverage is computed, never sampled:
// boxes by distance, outlines by the curves that cross a pixel's row and column (after Eric
// Lengyel's Slug), shadows by the Gaussian's integral. Any zoom is exact.
#include <metal_stdlib>
using namespace metal;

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
    uint2 spare;
};

struct Clip {
    float4 bounds;
    float4 inverse;
    float2 offset;
    uint parent;
    uint tested;
    float4 rect;
    float4 radii;
};

struct View {
    float2 scale;     // page units to clip space
    float2 offset;
    float zoom;       // page units to pixels
    float pad;
};

struct Image { texture2d<float> texture; };

enum { BOX, RING, SHAPE, SHADOW, INNER_SHADOW, LIGHT };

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
                           constant View &view [[buffer(2)]]) {
    device const Prim &p = prims[index];
    Varying out;
    float2 across = float2(length(p.matrix.xy), length(p.matrix.zw)) * view.zoom;
    float per = max(across.x, across.y);
    float grow = 1.0 / max(per, 1e-6);
    if (p.kind == RING || p.kind == LIGHT) grow += max(p.params.y, 0.0);
    if (p.kind == SHADOW) grow += p.params.x * 3.0;
    float2 low = p.rect.xy - grow, high = p.rect.zw + grow;
    // The clip around an inner shadow is the box that shows it.
    if (p.kind == INNER_SHADOW) { low = min(low, clips[p.clip].rect.xy); high = max(high, clips[p.clip].rect.zw); }
    float2 local = mix(low, high, float2(corner & 1, corner >> 1));
    float2 page = p.matrix.xy * local.x + p.matrix.zw * local.y + p.offset;
    out.position = float4(page * view.scale + view.offset, 0, 1);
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
    if (max(size.x, size.y) < 0.35 && p.kind != SHADOW) out.position = float4(2, 2, 0, 1);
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

fragment float4 draw_fragment(Fragment in [[stage_in]], device const Prim *prims [[buffer(0)]],
                              device const Clip *clips [[buffer(1)]], constant View &view [[buffer(2)]],
                              device const uint *words [[buffer(3)]], device const Image *images [[buffer(4)]]) {
    device const Prim &p = prims[in.index];
    float2 step = fwidth(in.local);
    float cover = 1, whiter = 0;
    switch (p.kind) {
        case BOX: cover = saturate(0.5 - box_distance(in.local, p.rect, p.radii) * in.per); break;
        case RING: {
            float d = box_distance(in.local, p.rect, p.radii);
            // A line thinner than a pixel fades instead of breaking up.
            float width = (p.params.y - p.params.x) * in.per;
            float middle = (p.params.y + p.params.x) * 0.5;
            cover = saturate(max(width, 1.0) * 0.5 + 0.5 - abs(d - middle) * in.per) * min(width, 1.0);
            break;
        }
        case SHAPE: cover = shape_coverage(in.local, 1.0 / max(step, 1e-9), p.shape, words); break;
        case SHADOW: cover = blurred_box(in.local, p.rect, p.radii, p.params.x); break;
        case INNER_SHADOW: cover = 1.0 - blurred_box(in.local, p.rect, p.radii, p.params.x); break;
        case LIGHT: {
            float2 lit = light(in.local, p.rect, p.radii, p.params, in.per);
            cover = lit.x;
            whiter = lit.y;
            break;
        }
    }
    for (uint at = p.clip; at != ~0u; at = clips[at].parent) {
        device const Clip &clip = clips[at];
        if (!clip.tested) continue;
        float2 local = clip.inverse.xy * in.page.x + clip.inverse.zw * in.page.y + clip.offset;
        cover *= saturate(0.5 - box_distance(local, clip.rect, clip.radii) * view.zoom / max(length(clip.inverse.xy), 1e-6));
    }
    if (cover <= 0.002) discard_fragment();
    float4 color;
    if (p.paint_kind == 0) color = unpack_unorm4x8_to_float(p.paint);
    else if (p.paint_kind == 1) color = gradient(in.local, p.paint, words);
    else color = image(in.local, p.paint, words, images);
    color.rgb = mix(color.rgb, 1.0, whiter);
    float alpha = color.a * cover * p.opacity;
    return float4(color.rgb * alpha, alpha);
}
