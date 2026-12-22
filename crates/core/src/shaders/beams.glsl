// Shafts of light that fall from above into the first color, for dark heroes and stages.
uniform float x = 0.25;
uniform float y = -0.35;
uniform float rays = 7.0;
uniform float reach = 1.0;
uniform float glow = 1.0;

vec4 paint(vec2 uv) {
    vec2 from = (uv - vec2(x, y)) * size / sqrt(size.x * size.y);
    float angle = atan(from.x, from.y);
    float far = distance(uv, vec2(x, y)) / max(reach, 0.05);
    vec3 rgb = count > 1 ? colors[0].rgb : colors[0].rgb * 0.1;
    for (int i = 0; i < 7; i++) {
        if (i >= max(count - 1, 1)) break;
        float k = float(i) * 13.7;
        float wide = noise(vec2(angle * rays + k + time * 0.06, time * 0.11 + k));
        float fine = noise(vec2(angle * rays * 3.3 - k - time * 0.09, time * 0.17));
        float light = smoothstep(0.3, 0.95, wide) * (0.55 + 0.45 * fine) * exp(-far * far * 0.5) * 1.5 * glow;
        vec3 color = colors[min(i + 1, count - 1)].rgb;
        rgb = 1.0 - (1.0 - rgb) * (1.0 - clamp(color * light, 0.0, 1.0));
    }
    return vec4(rgb + (hash(uv * size) - 0.5) / 255.0, 1.0);
}
