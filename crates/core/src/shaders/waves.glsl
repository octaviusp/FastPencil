// Layered paper waves that roll slowly, from the first color at the back to the last in front.
uniform float layers = 5.0;
uniform float height = 0.09;
uniform float stretch = 1.0;
uniform float shade = 0.35;

vec4 paint(vec2 uv) {
    float x = (uv.x - 0.5) * size.x / sqrt(size.x * size.y) / max(stretch, 0.05);
    float many = clamp(floor(layers), 1.0, 8.0);
    vec3 rgb = ramp(0.0) * (1.0 + 0.15 * (0.5 - uv.y));
    for (int i = 0; i < 8; i++) {
        float k = float(i);
        if (k >= many) break;
        float t = time * (0.22 + 0.05 * k);
        float swell = 0.62 * sin(x * 3.1 + t + k * 1.9) + 0.38 * sin(x * 5.3 - t * 1.4 + k * 4.1);
        float below = uv.y - mix(0.24, 0.88, k / many) - swell * height;
        float body = smoothstep(-0.6, 0.6, below * size.y);
        rgb *= 1.0 - shade * exp(min(below, 0.0) * 16.0) * (1.0 - body);
        vec3 lit = ramp((k + 1.0) / many) * (1.0 - 0.18 * smoothstep(0.0, 0.5, below)) + 0.14 * exp(-max(below, 0.0) * 22.0);
        rgb = mix(rgb, lit, body);
    }
    return vec4(rgb + (hash(uv * size) - 0.5) / 255.0, 1.0);
}
