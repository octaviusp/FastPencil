// A fine grid whose cells glimmer now and then and light up near the pointer, over the first color.
uniform float gap = 28.0;
uniform float line = 1.0;
uniform float faint = 0.3;
uniform float glimmer = 0.6;
uniform float reach = 140.0;

vec4 paint(vec2 uv) {
    float cell_size = max(gap, 2.0);
    vec2 at = (uv - 0.5) * size + cell_size * 0.5;
    vec2 cell = floor(at / cell_size);
    vec2 side = cell_size * 0.5 - abs(at - (cell + 0.5) * cell_size);
    float edge = smoothstep(line * 0.5 + 0.4, line * 0.5 - 0.4, min(side.x, side.y));
    float near = hover * smoothstep(reach, 0.0, distance(uv * size, mouse * size));
    float middle = hover * smoothstep(reach, 0.0, distance((cell + 0.5) * cell_size - cell_size * 0.5, (mouse - 0.5) * size));
    float turn = time * 0.22 + hash(cell + 5.0) * 9.0;
    float chosen = step(0.8, hash(cell + floor(turn) * 7.0));
    float lit = chosen * pow(sin(fract(turn) * 3.14159), 2.0) * glimmer;
    lit = max(lit, middle * middle * (0.25 + 0.35 * hash(cell)));
    float fade = 1.0 - 0.75 * smoothstep(0.2, 0.75, distance(uv, vec2(0.5)));
    float ink = clamp(max(edge * (faint * fade + 0.7 * near), lit * (1.0 - edge) * 0.8), 0.0, 1.0);
    vec4 ground = count > 1 ? colors[0] : vec4(colors[0].rgb * 0.1, 1.0);
    vec3 color = colors[count > 2 ? 1 + int(hash(cell + 2.0) * 0.999 * float(count - 2)) : count - 1].rgb;
    color = mix(color, colors[count - 1].rgb, edge);
    float alpha = mix(ground.a, 1.0, ink);
    return vec4(mix(ground.rgb * ground.a, color, ink) / max(alpha, 0.0001), alpha);
}
