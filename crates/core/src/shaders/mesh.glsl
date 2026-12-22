// A mesh gradient: each color is a soft spot that wanders. With speed=0 it stays still.
uniform float soft = 1.0;
uniform float warp = 0.35;

vec4 paint(vec2 uv) {
    float t = time * 0.25;
    vec2 p = uv + warp * 0.5 * vec2(sin(uv.y * 4.0 + t * 1.3), cos(uv.x * 4.0 - t));
    vec4 sum = vec4(0.0);
    for (int i = 0; i < count; i++) {
        float k = float(i) * 2.399 + 0.7;
        vec2 at = 0.5 + 0.48 * vec2(cos(k + t * (0.5 + 0.13 * float(i))), sin(k * 1.31 + t * (0.4 + 0.11 * float(i))));
        float near = 1.0 / (pow(distance(p, at), 3.0 / max(soft, 0.1)) + 0.012);
        sum += vec4(colors[i].rgb, 1.0) * near;
    }
    return vec4(sum.rgb / sum.a + (hash(uv * size) - 0.5) / 255.0, 1.0);
}
