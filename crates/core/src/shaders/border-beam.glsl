// A comet of light that runs around the rim, clear inside, to lie over a card or a button.
uniform float width = 2.0;
uniform float glow = 14.0;
uniform float tail = 0.4;
uniform float every = 6.0;
uniform float rest = 0.14;

vec4 paint(vec2 uv) {
    float inside = -shape(uv);
    vec2 p = (uv - 0.5) * size;
    // Where along the rim this is, from 0 to 1, clockwise from the top left.
    vec2 side = size * 0.5 - abs(p);
    vec2 reach = max(size * 0.5 - min(side.x, side.y), vec2(0.001));
    float way = (p.x + reach.x + p.y + reach.y) / (4.0 * (reach.x + reach.y));
    float place = (side.y < side.x ? p.y < 0.0 : p.x > 0.0) ? way : 1.0 - way;
    float back = fract(time / max(every, 0.1) - place);
    float light = pow(max(1.0 - back / max(tail, 0.01), 0.0), 1.4) + smoothstep(0.985, 1.0, back);
    float line = smoothstep(-0.5, 0.5, inside) * smoothstep(width + 0.5, width - 0.5, inside);
    float halo = exp(-max(inside, 0.0) / max(glow, 0.1) * 2.0) * 0.8 * light * smoothstep(-0.5, 0.5, inside);
    vec3 rgb = mix(ramp(back > 0.98 ? 0.0 : back / max(tail, 0.01)), vec3(1.0), line * (0.5 * light * light));
    return vec4(rgb, clamp(max(line * max(light, rest), halo), 0.0, 1.0));
}
