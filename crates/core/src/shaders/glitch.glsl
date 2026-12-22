// A broken signal: slices of the layer jump and its colors come apart, harder on hover.
uniform float amount = 0.45;
uniform float slice = 14.0;
uniform float split = 3.0;

vec4 paint(vec2 uv) {
    float force = mix(amount, 1.0, hover);
    float beat = floor(time * 9.0);
    float burst = 0.35 + 0.65 * step(0.45, hash(vec2(floor(time * 2.0), 5.0)));
    float band = floor(uv.y * size.y / max(slice, 1.0) + hash(vec2(beat, 1.0)) * 5.0);
    float jump = hash(vec2(band, beat)) - 0.5;
    float moved = step(1.0 - 0.4 * force * burst, hash(vec2(band + 40.0, beat)));
    float push = jump * moved * 46.0 * force;
    float apart = split * force * (1.0 + 2.5 * moved * burst);
    vec4 mid = content(uv + vec2(push, 0.0) / size);
    vec4 red = content(uv + vec2(push + apart, 0.0) / size);
    vec4 blue = content(uv + vec2(push - apart, 0.0) / size);
    float alpha = max(mid.a, max(red.a, blue.a));
    vec3 rgb = vec3(red.r * red.a, mid.g * mid.a, blue.b * blue.a) / max(alpha, 0.0001);
    rgb *= 1.0 - 0.1 * force * step(0.5, fract(uv.y * size.y / 3.0));
    rgb += moved * force * 0.08;
    return vec4(rgb, alpha);
}
