// The start screen's picture, after `shader.metal`: a pencil over ground made of points.
struct Hero {
    float2 size;      // in points
    float2 mouse;     // from 0 to 1
    float time;
    float hover;
    float scale;      // pixels in a point
    float veil;       // how much of the picture shows
};

constant float HORIZON = 0.42, ANGLE = 2.52, SHIFT = 0.55;
constant float2 TOUCH = float2(-0.45, 2.2), PLACE = float2(0.215, -0.19);
constant float3 LIME = float3(198, 244, 50) / 255, DEEP = float3(26, 61, 255) / 255, BRIGHT = float3(53, 214, 255) / 255;

struct Grain { float4 position [[position]]; float2 from; float3 color [[flat]]; float radius [[flat]]; };

static float high(float2 p, float time) {
    float t = time * 0.12;
    float h = sin(p.x * 1.1 + t) * cos(p.y * 0.9 - t * 0.7) + 0.5 * sin(p.x * 2.3 - p.y * 1.7 + t * 1.3) + 0.25 * sin(p.x * 5.1 + p.y * 3.3);
    // Rings that run out from where the pencil touches.
    float far = length(p - TOUCH);
    return 0.2 * (h + 1.5 * exp(-far * 0.75) * cos(far * 5 - time * 1.6));
}

// Each point is worked out once, for its quad, and not for every pixel that could hold it.
vertex Grain land_vertex(uint corner [[vertex_id]], uint index [[instance_id]], constant Hero &hero [[buffer(0)]], constant uint &across [[buffer(1)]]) {
    float row = float(index / across), wide = hero.size.x / hero.size.y;
    float z = 0.75 + row * 0.055 + row * row * 0.0009, near = 1 / z;
    float x = (float(index % across) - float(across / 2) + 0.5) * 0.045;
    float h = high(float2(x, z * 1.6), hero.time);
    float2 at = float2(x / z / wide + 0.5, (0.52 - h) / z - 0.02 + HORIZON);
    Grain out;
    out.radius = 0.55 + 1.25 * near;
    out.from = (float2(corner & 1, corner >> 1) * 2 - 1) * (out.radius + 1);
    float strong = saturate(1.9 * near - 0.1);
    float lit = saturate(strong * (0.42 + 2.2 * max(h + 0.05, 0.0)));
    out.color = mix(BONE * lit, LIME, strong * smoothstep(0.2, 0.3, h));
    float2 place = at + out.from / hero.size;
    out.position = at.x < -0.01 || at.x > 1.01 ? float4(2, 2, 0, 1) : float4(place.x * 2 - 1, 1 - place.y * 2, 0, 1);
    return out;
}

fragment float4 land_fragment(Grain in [[stage_in]], constant Hero &hero [[buffer(0)]]) {
    return float4(in.color * below(0.5 / hero.scale, length(in.from) - in.radius), 1);
}

struct Spot { float4 position [[position]]; float2 at; };

// The box the pencil can be in, along its own axis.
vertex Spot pencil_vertex(uint corner [[vertex_id]], constant Hero &hero [[buffer(0)]]) {
    float unit = hero.size.y / 3.3;
    float2 along = float2(cos(ANGLE), sin(ANGLE)), across = float2(-along.y, along.x);
    float2 at = hero.size * (0.5 + PLACE) + along * (corner & 1 ? 2.95 : -3.15) * unit + across * (corner >> 1 ? 0.56 : -0.56) * unit;
    return { float4(at.x / hero.size.x * 2 - 1, 1 - at.y / hero.size.y * 2, 0, 1), at };
}

static float2x2 turn(float a) { return float2x2(float2(cos(a), -sin(a)), float2(sin(a), cos(a))); }
static float lacquer(float3 p) { float2 q = abs(p.yz); return max(q.x * 0.866025 + q.y * 0.5, q.y) - 0.42; }
static float cone(float3 p) { return (length(p.yz) - (2.75 - p.x) * 0.30) * 0.957; }

static float solid(float3 p) {
    float round = length(p.yz);
    float body = max(max(lacquer(p), cone(p)), -p.x - 2.1);
    float ring = max(round - 0.445 + 0.018 * smoothstep(-0.4, 0.4, sin(p.x * 48)), max(p.x + 2.05, -p.x - 2.55));
    float rubber = max(round - 0.40, max(p.x + 2.5, -p.x - 3.0));
    return min(body, min(ring, rubber));
}

struct Stand { float2x2 lean, yaw, roll; };

static float3 stand(float3 p, thread const Stand &how) {
    p.xy = how.lean * p.xy;
    p.xz = how.yaw * p.xz;
    p.yz = how.roll * p.yz;
    return p;
}

// Its light, how deep it is and what it is made of. Below 0 light there is nothing.
static float3 look(float2 q, thread const Stand &how, float time) {
    float far = 2.2, d = 1;
    float3 eye = float3(q, -4);
    for (int i = 0; i < 48; i++) {
        d = solid(stand(eye + float3(0, 0, far), how));
        if (d < 0.002 || far > 8) break;
        far += d * 0.9;
    }
    if (d > 0.02) return float3(-1, 0, 0);
    float3 p = eye + float3(0, 0, far);
    float2 e = float2(0.004, 0);
    float3 n = normalize(float3(solid(stand(p + e.xyy, how)), solid(stand(p + e.yxy, how)), solid(stand(p + e.yyx, how))) - d);
    float sweep = 0.5 * sin(time * 0.23);
    float3 r = reflect(float3(0, 0, 1), n);
    float key = max(dot(n, normalize(float3(-0.5 + sweep, -0.8, -0.45))), 0.0);
    float box = smoothstep(0.10, 0.0, abs(r.y + 0.62 + 0.3 * sweep)) * 0.9 + smoothstep(0.30, 0.0, abs(r.x - 0.45)) * 0.35;
    float rim = pow(1 - abs(n.z), 3.0);
    float3 o = stand(p, how);
    float travel = pow(0.5 + 0.5 * sin(o.x * 1.25 - time * 0.55 + n.y * 2.2), 5.0);
    float bevel = smoothstep(0.045, 0.0, abs(length(o.yz) - 0.462));
    float made = o.x < -2.5 ? 3 : o.x < -2.05 ? 2 : lacquer(o) > cone(o) ? 0 : o.x > 2.28 ? 2 : 1;
    float shine = made == 0 ? travel * 0.62 + bevel * 0.35 : travel * 0.12;
    float lit = 0.03 + 0.62 * key * key + box * (made == 1 ? 0.15 : 0.7) + rim * 0.45 + shine + (made == 1 ? 0.16 : 0);
    return float3(saturate(lit), far - 4, made);
}

static float3 material(float3 seen) {
    float l = seen.x;
    if (seen.z == 1) return BONE * (0.42 + 0.85 * l);
    if (seen.z > 1) return 0.08 + 0.9 * l * l;
    return mix(mix(DARK, DEEP, smoothstep(0.02, 0.42, l)), mix(BRIGHT, float3(1), smoothstep(0.75, 1.0, l)), smoothstep(0.38, 0.85, l));
}

// Four machines read it: the thing itself at the tip, then lines, dots and cells to the tail.
fragment float4 pencil_fragment(Spot in [[stage_in]], constant Hero &hero [[buffer(0)]]) {
    float time = hero.time, unit = hero.size.y / 3.3, edge = 0.5 / hero.scale;
    float2 at = in.at, mid = hero.size * (0.5 + PLACE), block = floor(at / 24);
    float along = dot((block * 24 + 12 - mid) / unit, float2(cos(ANGLE), sin(ANGLE)));
    float tick = floor(time * 1.5);
    float loose = (noise(block * 0.33 + time * 0.12) - 0.5) * 1.5 + (hash(block + tick) > 0.985 ? 1.2 : 0);
    float read = along + loose + SHIFT;
    Stand how = { turn(ANGLE), turn(0.32 + 0.35 * (hero.mouse.x - 0.5) * hero.hover + 0.06 * sin(time * 0.31)), turn(time * 0.16) };
    float step = read > -0.75 ? 0 : read > -1.6 ? 6 : 12;
    float2 cell = step > 0 ? (floor(at / step) + 0.5) * step : at;
    float3 seen = look((cell - mid) / unit, how, time);
    if (seen.x < 0) discard_fragment();
    if (read > 0.05) return float4(material(seen), 1);
    if (step == 0) {
        // Contour lines that the surface pushes aside.
        float bend = at.x + seen.y * unit * 0.16 + seen.x * 9, thick = 0.16 + 0.62 * seen.x;
        float d = abs(fract(bend / 6) - 0.5) * 2;
        return float4(mix(DARK, BONE, smoothstep(thick + 0.44 * edge, thick - 0.44 * edge, d)), 1);
    }
    if (step == 6) return float4(mix(DARK, BONE, below(1.2 * edge, length(at - cell) - 0.7 - 2.6 * sqrt(seen.x))), 1);
    float gone = smoothstep(-1.6, -3.4, read);
    if (hash(floor(at / 12) + tick * 0.01) <= 0.12 + gone * 0.7) discard_fragment();
    return float4(seen.x + 0.25 * (hash(cell) - 0.5) > 0.2 ? LIME : BONE * 0.16, 1);
}

fragment float4 show_fragment(Pass in [[stage_in]], constant Hero &hero [[buffer(0)]], texture2d<float> picture [[texture(0)]]) {
    return float4(mix(DARK, picture.read(uint2(in.position.xy)).rgb, hero.veil), 1);
}
