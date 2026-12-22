// Folds of liquid silk with a satin light, for premium heroes and cards.
uniform float scale = 1.0;
uniform float folds = 0.75;
uniform float gloss = 0.45;

float silk(vec2 p) {
    float t = time * 0.18;
    for (int i = 1; i < 6; i++) {
        float k = float(i);
        p += folds / k * sin(k * 1.6 * p.yx + t + vec2(k * 1.3, k * 2.1));
    }
    return 0.5 + 0.5 * sin(p.x * 1.4 + p.y);
}

vec4 paint(vec2 uv) {
    vec2 p = (uv - 0.5) * size / sqrt(size.x * size.y) * 2.4 * scale;
    float h = silk(p);
    vec2 slope = vec2(silk(p + vec2(0.01, 0.0)) - h, silk(p + vec2(0.0, 0.01)) - h) / 0.01;
    vec3 normal = normalize(vec3(-slope, 1.6));
    vec3 light = normalize(vec3(-0.5, -0.7, 0.8));
    float satin = pow(max(dot(normal, normalize(light + vec3(0.0, 0.0, 1.0))), 0.0), 24.0);
    vec3 rgb = ramp(h) * (0.62 + 0.5 * max(dot(normal, light), 0.0)) + satin * gloss;
    return vec4(rgb + (hash(uv * size) - 0.5) / 255.0, 1.0);
}
