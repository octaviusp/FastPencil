// Bright bands that melt into each other like a lava lamp, for bold and playful surfaces.
uniform float scale = 1.0;
uniform float bands = 1.0;

vec4 paint(vec2 uv) {
    vec2 p = (uv - 0.5) * size / sqrt(size.x * size.y) * 5.0 * scale;
    float t = time * 0.4;
    float v = sin(p.x + t) + sin(p.y * 1.3 - t * 0.7) + sin((p.x + p.y) * 0.8 + t * 0.6);
    vec2 eye = p + 2.0 * vec2(sin(t * 0.33), cos(t * 0.41));
    v += sin(length(eye) * 1.6 - t);
    float tone = 0.5 + 0.5 * sin(v * 1.4 * bands);
    vec3 rgb = count > 1 ? ramp(tone) : colors[0].rgb * mix(0.3, 1.0, tone);
    rgb += 0.1 * pow(0.5 + 0.5 * cos(v * 1.4 * bands), 6.0);
    return vec4(rgb + (hash(uv * size) - 0.5) / 255.0, 1.0);
}
