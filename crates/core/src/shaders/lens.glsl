// A round magnifier over what is behind the layer, that follows the pointer and rests in the middle.
uniform float radius = 64.0;
uniform float power = 1.7;
uniform float split = 0.03;
uniform float rim = 0.7;

vec4 paint(vec2 uv) {
    vec2 center = mix(vec2(0.5), mouse, hover);
    float r = max(min(radius, min(size.x, size.y) * 0.46), 1.0);
    vec2 from = (uv - center) * size;
    float far = length(from) / r;
    // Flat in the middle, it bends hard at its edge as real glass does.
    float shrink = mix(1.0 / max(power, 0.1), 1.25, pow(min(far, 1.0), 6.0));
    vec2 push = from / size;
    vec3 rgb;
    rgb.r = behind(center + push * shrink * (1.0 - split * far * far)).r;
    rgb.g = behind(center + push * shrink).g;
    rgb.b = behind(center + push * shrink * (1.0 + split * far * far)).b;
    float edge = smoothstep(0.86, 1.0, far);
    vec2 dir = from / max(length(from), 0.001);
    rgb = mix(rgb, vec3(1.0), 0.04 + edge * rim * (0.2 + 0.8 * pow(abs(dot(dir, vec2(-0.6, -0.8))), 3.0)));
    float body = smoothstep(0.7, -0.7, (far - 1.0) * r);
    float shadow = 0.3 * exp(-max(length(from - vec2(0.0, 5.0)) - r, 0.0) / 7.0);
    float alpha = mix(shadow, 1.0, body);
    return vec4(rgb * body / max(alpha, 0.0001), alpha);
}
