// Soft curtains of light that drift, the first color behind them.
uniform float scale = 1.0;
uniform float height = 0.6;

vec4 paint(vec2 uv) {
    vec2 p = vec2(uv.x * size.x / size.y, uv.y) * scale;
    vec3 rgb = colors[0].rgb;
    for (int i = 1; i < count; i++) {
        float k = float(i);
        float drift = fbm(vec2(p.x * 1.4 + k * 7.3 - time * 0.06, time * 0.09 + k * 3.1));
        float edge = 0.12 + drift * height + 0.12 * k / float(count);
        float below = smoothstep(edge + 0.42, edge, uv.y) * smoothstep(edge - 0.55, edge, uv.y);
        float rays = 0.65 + 0.35 * noise(vec2(p.x * 14.0 + drift * 6.0, time * 0.35 + k));
        rgb = mix(rgb, colors[i].rgb, clamp(below * rays, 0.0, 1.0) * 0.85);
    }
    return vec4(rgb + (hash(uv * size) - 0.5) / 255.0, 1.0);
}
