// The layer as if on water: rings spread from the pointer while it is over it.
uniform float strength = 10.0;
uniform float rings = 0.09;

vec4 paint(vec2 uv) {
    vec2 from = (uv - mouse) * size;
    float far = length(from);
    float wave = sin(far * rings - time * 7.0) * exp(-far * 0.008) * hover;
    vec2 push = far > 0.0 ? from / far * wave * strength / size : vec2(0.0);
    vec4 seen = content(uv + push);
    return vec4(seen.rgb + wave * 0.06, seen.a);
}
