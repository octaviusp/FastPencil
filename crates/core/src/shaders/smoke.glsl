// Slow smoke that curls out of the first color, for moody backgrounds behind words.
uniform float scale = 1.0;
uniform float density = 1.0;

vec4 paint(vec2 uv) {
    vec2 p = uv * size / sqrt(size.x * size.y) * 2.2 * scale;
    float t = time * 0.07;
    vec2 curl = vec2(fbm(p + vec2(0.0, t)), fbm(p + vec2(5.2, 1.3 - t)));
    float thick = fbm(p + 2.6 * curl + vec2(t * 0.6, t));
    float haze = clamp(smoothstep(0.28, 0.82, thick) * density, 0.0, 1.0);
    vec3 ground = count > 1 ? colors[0].rgb : colors[0].rgb * 0.08;
    vec3 rgb = mix(ground, ramp(0.25 + haze * 0.55 + (curl.x - 0.45) * 0.9), haze);
    rgb += 0.1 * haze * smoothstep(0.45, 0.75, curl.y);
    return vec4(rgb + (hash(uv * size) - 0.5) / 255.0, 1.0);
}
