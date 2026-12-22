// A band of light sweeps over the layer again and again while the pointer is on it, for buttons.
uniform float every = 2.4;
uniform float width = 0.16;
uniform float slant = 20.0;
uniform float strength = 0.55;

vec4 paint(vec2 uv) {
    vec4 seen = content(uv);
    float lean = tan(radians(slant)) * size.y / size.x;
    float along = uv.x + (uv.y - 0.5) * lean;
    float edge = 0.5 * abs(lean) + 2.0 * width;
    float turn = smoothstep(0.0, 0.7, fract(time / max(every, 0.1)));
    float far = (along - mix(-edge, 1.0 + edge, turn)) / max(width, 0.01);
    float band = exp(-far * far * 3.0) + 0.35 * exp(-(far + 1.1) * (far + 1.1) * 30.0);
    vec2 near = (uv - mouse) * size / min(size.x, size.y);
    float light = hover * (band * strength + 0.1 * exp(-dot(near, near) * 2.5));
    return vec4(1.0 - (1.0 - seen.rgb) * (1.0 - min(light, 1.0)), seen.a);
}
