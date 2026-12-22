// The layer breaks into big pixels on hover, and some of them blow away.
uniform float pixel = 12.0;
uniform float gone = 0.22;

vec4 paint(vec2 uv) {
    vec4 plain = content(uv);
    float cell = max(pixel, 1.0);
    vec2 at = floor(uv * size / cell);
    vec4 block = content(min((at + 0.5) * cell / size, max(uv, 1.0 - 0.5 / size)));
    float turn = smoothstep(0.0, 0.35, hover * 1.35 - hash(at));
    float blink = 0.5 + 0.5 * sin(time * 1.6 + hash(at + 11.0) * 6.283);
    float lost = turn * smoothstep(1.0 - gone, 1.0 - gone + 0.15, hash(at + 5.0)) * (0.55 + 0.45 * blink);
    vec4 made = mix(plain, block, turn);
    return vec4(made.rgb + 0.1 * turn * (hash(at + 3.0) - 0.5), made.a * (1.0 - lost));
}
