// The layer in only the colors given, dark to light, mixed by the dots of an old screen.
uniform float pixel = 2.0;
uniform float contrast = 1.1;
uniform float bright = 0.0;

float bayer(vec2 p) { p = floor(p); return fract(p.x * 0.5 + p.y * p.y * 0.75); }

vec4 paint(vec2 uv) {
    float cell = max(pixel, 0.5);
    vec2 at = floor(uv * size / cell);
    vec4 seen = content(min((at + 0.5) * cell / size, max(uv, 1.0 - 0.5 / size)));
    float order = (bayer(at * 0.25) * 0.25 + bayer(at * 0.5)) * 0.25 + bayer(at);
    float tone = clamp((dot(seen.rgb, vec3(0.299, 0.587, 0.114)) - 0.5) * contrast + 0.5 + bright, 0.0, 1.0);
    int last = max(count - 1, 1);
    int step_ = int(min(floor(tone * float(last) + order * 0.984 + 0.008), float(last)));
    vec3 rgb = count > 1 ? colors[step_].rgb : colors[0].rgb * (step_ > 0 ? 1.0 : 0.1);
    return vec4(rgb, seen.a);
}
