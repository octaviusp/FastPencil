// Jelly: press the layer and it dents under the pointer, wobbles, and springs back.
uniform float dent = 0.16;
uniform float jelly = 5.0;
uniform float reach = 0.7;

vec4 paint(vec2 uv) {
    float unit = min(size.x, size.y);
    vec2 from = (uv - mouse) * size / unit;
    float near = exp(-dot(from, from) / max(reach * reach, 0.01));
    // It swings while the press comes and goes, and trembles a little while held.
    float spring = press * (1.0 + 1.4 * (1.0 - press) * sin(press * 14.0));
    vec2 push = from * near * dent * spring * unit;
    vec2 tremble = vec2(sin(uv.y * 7.0 + time * 9.0), cos(uv.x * 7.0 + time * 8.0));
    push += tremble * jelly * press * (0.35 + 1.3 * (1.0 - press));
    push += (uv - 0.5) * 2.0 * jelly * press;
    vec4 seen = content(uv + push / size);
    return vec4(seen.rgb * (1.0 - 0.12 * near * press), seen.a);
}
