// Glossy drops that merge and part over the first color, and lean toward the pointer.
uniform float drops = 8.0;
uniform float drop_size = 1.0;
uniform float gloss = 0.6;

vec4 paint(vec2 uv) {
    float unit = sqrt(size.x * size.y);
    vec2 span = size / unit;
    vec2 p = (uv - 0.5) * span;
    float field = 0.0;
    vec2 slope = vec2(0.0);
    vec2 lean = vec2(0.0);
    vec3 mixed = vec3(0.0);
    for (int i = 0; i < 12; i++) {
        float k = float(i);
        if (k >= drops) break;
        float t = time * (0.22 + 0.05 * hash(vec2(k, 4.0))) + k * 2.4;
        vec2 at = vec2(sin(t + k), cos(t * 0.83 + k * 1.7)) * span * 0.38;
        at = mix(at, (mouse - 0.5) * span, hover * 0.25);
        float r = (0.08 + 0.09 * hash(vec2(k, 9.0))) * max(drop_size, 0.05);
        vec2 from = p - at;
        // One at the rim of a drop alone, more inside it, soon nothing outside.
        float near = dot(from, from) + 0.4 * r * r;
        float pull = pow(1.4 * r * r / near, 2.0);
        field += pull;
        slope -= 4.0 * pull * from / near;
        lean += pull * from / r;
        mixed += pull * colors[count > 1 ? 1 + i % (count - 1) : 0].rgb;
    }
    float body = smoothstep(-0.7, 0.7, (field - 1.0) / max(length(slope), 0.0001) * unit);
    field = max(field, 0.0001);
    // Its side faces out as a ball's does; where two meet they even out.
    lean /= field;
    lean /= pow(1.0 + pow(length(lean), 6.0), 1.0 / 6.0);
    vec3 normal = normalize(vec3(lean, sqrt(max(1.0 - dot(lean, lean), 0.02))));
    vec3 light = normalize(vec3(-0.45, -0.7, 0.75));
    vec3 rgb = mixed / field * (0.55 + 0.6 * max(dot(normal, light), 0.0));
    rgb += gloss * pow(max(dot(normal, normalize(light + vec3(0.0, 0.0, 1.0))), 0.0), 50.0);
    rgb += 0.25 * pow(1.0 - normal.z, 3.0);
    vec4 ground = count > 1 ? colors[0] : vec4(colors[0].rgb * 0.1, 1.0);
    float alpha = mix(ground.a, 1.0, body);
    rgb = mix(ground.rgb * ground.a, rgb, body) / max(alpha, 0.0001);
    return vec4(rgb + (hash(uv * size) - 0.5) / 255.0, alpha);
}
