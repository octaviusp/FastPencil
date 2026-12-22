// Flames that lick up from the bottom: the first color is the dark, the last the hottest.
uniform float height = 0.8;
uniform float scale = 1.0;
uniform float sparks = 1.0;

vec4 paint(vec2 uv) {
    float unit = sqrt(size.x * size.y);
    vec2 p = uv * size / unit * scale;
    float up = (1.0 - uv.y) / max(height, 0.05);
    vec2 lick = vec2(p.x * 3.2, p.y * 1.9 + time * 0.95);
    float curl = fbm(lick * 0.8 + vec2(0.0, time * 0.3));
    float flame = fbm(lick + vec2(curl * 1.7, curl * 0.6));
    float heat = clamp(flame * 2.1 + 0.05 - up * 1.05, 0.0, 1.0);
    vec3 dark = count > 1 ? colors[0].rgb : colors[0].rgb * 0.06;
    vec3 rgb = mix(dark, ramp(heat), smoothstep(0.0, count > 1 ? 0.25 : 1.0, heat));
    vec2 q = vec2(uv.x * size.x + 8.0 * sin(uv.y * 9.0 + time), uv.y * size.y + time * 46.0) / 38.0;
    vec2 cell = floor(q);
    float far = distance(fract(q), 0.25 + 0.5 * vec2(hash(cell), hash(cell + 9.0))) * 38.0;
    float spark = smoothstep(1.7, 0.2, far) * step(0.82, hash(cell + 4.0)) * smoothstep(1.35, 0.3, up);
    rgb += mix(colors[count - 1].rgb, vec3(1.0), 0.3) * spark * sparks;
    return vec4(rgb + (hash(uv * size) - 0.5) / 255.0, 1.0);
}
