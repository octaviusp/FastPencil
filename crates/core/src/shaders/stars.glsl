// A deep field of stars that twinkle in a faint nebula, and shift with the pointer.
uniform float density = 0.8;
uniform float star_size = 1.0;
uniform float nebula = 0.55;
uniform float drift = 1.5;

vec4 paint(vec2 uv) {
    vec2 at = (uv - 0.5) * size;
    vec2 p = at / sqrt(size.x * size.y);
    vec3 rgb = count > 1 ? colors[0].rgb : colors[0].rgb * 0.08;
    float cloud = fbm(p * 2.0 + fbm(p * 2.6 + time * 0.01) * 1.4 + 4.0);
    int tint = max(count - 1, 0);
    vec3 mist = mix(colors[min(1, tint)].rgb, colors[min(2, tint)].rgb, smoothstep(0.3, 0.7, noise(p * 1.8 + 20.0)));
    rgb += mist * smoothstep(0.42, 0.95, cloud) * nebula;
    for (int i = 0; i < 3; i++) {
        float k = float(i);
        float gap = 54.0 - 15.0 * k;
        vec2 q = (at + vec2(time * drift, 0.0) / (k + 1.0) - (mouse - 0.5) * hover * 26.0 / (k + 1.0)) / gap;
        vec2 cell = floor(q) + k * 57.0;
        float far = distance(fract(q), 0.2 + 0.6 * vec2(hash(cell + 3.0), hash(cell + 8.0))) * gap;
        float bright = pow(hash(cell + 13.0), 4.0);
        float twinkle = 0.7 + 0.3 * sin(time * (0.5 + 2.0 * hash(cell + 21.0)) + 6.28 * hash(cell + 34.0));
        float radius = (0.45 + 1.1 * bright) * star_size;
        float light = smoothstep(radius + 0.6, max(radius - 0.6, 0.0), far) * (0.35 + 0.65 * bright + 0.2 * (2.0 - k));
        light += bright * 0.55 * exp(-far * 0.55) * smoothstep(gap * 0.2, 0.0, far);
        vec3 color = mix(vec3(1.0), colors[int(hash(cell + 55.0) * 0.999 * float(count))].rgb, 0.3);
        rgb += color * light * twinkle * step(hash(cell), density);
    }
    return vec4(rgb + (hash(uv * size) - 0.5) / 255.0, 1.0);
}
