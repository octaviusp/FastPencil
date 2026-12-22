// The colors of the layer come apart like in a cheap lens as the pointer comes over it.
uniform float strength = 9.0;
uniform float falloff = 1.0;

vec4 paint(vec2 uv) {
    vec2 from = uv - mix(vec2(0.5), mouse, 0.5 * hover);
    vec2 push = from * pow(length(from) * 1.6, falloff) * 2.0 * strength * hover / sqrt(size.x * size.y);
    // Never past the rim, which stays clean.
    float inside = max(-shape(uv), 0.0);
    push *= inside / (inside + length(push * size) + 0.001);
    vec4 sum = vec4(0.0);
    vec3 weight = vec3(0.0);
    for (int i = 0; i < 9; i++) {
        float k = float(i) / 4.0 - 1.0;
        vec3 hue = max(vec3(-k, 1.0 - 1.6 * abs(k), k), vec3(0.0)) + 0.02;
        vec4 seen = content(uv + push * k);
        sum += vec4(seen.rgb * seen.a * hue, seen.a / 9.0);
        weight += hue;
    }
    return vec4(sum.rgb / weight / max(sum.a, 0.0001), sum.a);
}
