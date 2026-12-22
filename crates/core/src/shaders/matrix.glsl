// Code that rains in columns of glyphs over the first color, the last color at the tip of each.
uniform float glyph = 14.0;
uniform float trail = 11.0;
uniform float fall = 7.0;
uniform float glow = 0.5;

vec4 paint(vec2 uv) {
    vec2 box = vec2(0.72, 1.0) * max(glyph, 4.0);
    vec2 cell = floor(uv * size / box);
    vec2 in_ = fract(uv * size / box);
    float lane = hash(vec2(cell.x, 3.0));
    float lap = 14.0 + floor(18.0 * hash(vec2(cell.x, 8.0)));
    float behind_ = mod(time * fall * (0.5 + lane) + lane * 97.0 - cell.y, lap);
    float lit = exp(-behind_ / max(trail, 0.5) * 2.2) * smoothstep(lap, lap - 3.0, behind_);
    float tip = smoothstep(1.6, 0.4, behind_);
    // A glyph is five by seven points, mirrored now and then, that changes as it falls.
    float seed = hash(cell) * 64.0 + floor(time * (0.4 + 2.0 * hash(cell + 5.0)) + hash(cell + 9.0) * 8.0);
    vec2 grid = floor((in_ - vec2(0.12, 0.1)) / vec2(0.76, 0.8) * vec2(5.0, 7.0));
    float mark = step(0.0, min(grid.x, grid.y)) * step(grid.x, 4.0) * step(grid.y, 6.0);
    float side = hash(vec2(seed, 1.0)) > 0.45 ? abs(grid.x - 2.0) : grid.x;
    mark *= step(0.5, hash(vec2(side + floor(seed) * 7.0, grid.y * 3.0 + cell.x)));
    vec3 ground = count > 1 ? colors[0].rgb : colors[0].rgb * 0.06;
    vec3 body = colors[min(1, count - 1)].rgb;
    vec3 ink = mix(count > 2 ? mix(body, colors[count - 2].rgb, lit) : body, mix(colors[count - 1].rgb, vec3(1.0), 0.35), tip);
    vec3 rgb = mix(ground, ink, clamp(mark * lit, 0.0, 1.0));
    rgb += body * lit * glow * 0.22 * (1.0 - length(in_ - 0.5));
    return vec4(rgb + (hash(uv * size) - 0.5) / 255.0, 1.0);
}
