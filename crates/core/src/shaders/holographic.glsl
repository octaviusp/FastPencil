// Iridescent foil, softly creased, whose colors shift as the pointer moves over it.
uniform float bands = 1.0;
uniform float pearl = 0.35;
uniform float crease = 0.5;
uniform float sparkle = 0.4;

vec3 around(float t) {
    float at = fract(t) * float(count);
    int i = min(int(at), count - 1);
    return mix(colors[i].rgb, colors[(i + 1) % count].rgb, smoothstep(0.0, 1.0, at - float(i)));
}

float foil(vec2 p) {
    for (int i = 1; i < 5; i++) {
        float k = float(i);
        p += crease / k * sin(k * 1.9 * p.yx + time * 0.1 + vec2(k * 2.3, k * 1.1));
    }
    return sin(p.x * 1.5 + p.y * 2.2);
}

vec4 paint(vec2 uv) {
    vec2 p = (uv - 0.5) * size / sqrt(size.x * size.y);
    vec2 q = p * 1.9;
    float h = foil(q);
    vec2 slope = vec2(foil(q + vec2(0.01, 0.0)) - h, foil(q + vec2(0.0, 0.01)) - h) / 0.01;
    vec3 normal = normalize(vec3(-slope * 0.35, 1.0));
    vec2 tilt = (mouse - 0.5) * hover;
    float phase = (dot(p, vec2(0.6, 0.45)) + dot(normal.xy, vec2(0.35, 0.5)) + dot(tilt, vec2(0.8, 0.6))) * bands + time * 0.02;
    float sheen = 0.5 + 0.5 * sin((phase + normal.x * 0.4) * 12.566);
    vec3 rgb = mix(around(phase), vec3(1.0), pearl * sheen);
    vec3 light = normalize(vec3(tilt * 1.5 + vec2(-0.35, -0.5), 1.0));
    rgb = rgb * (0.8 + 0.22 * normal.z) + 0.5 * pow(max(dot(normal, light), 0.0), 60.0) - 0.12 * (1.0 - normal.z);
    vec2 flake = floor(uv * size / 1.5);
    rgb += sparkle * step(0.96, hash(flake + 7.0)) * pow(0.5 + 0.5 * cos(6.283 * (hash(flake) + phase * 2.0)), 12.0);
    return vec4(rgb + (hash(uv * size) - 0.5) / 255.0, 1.0);
}
