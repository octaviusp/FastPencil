// A grid of dots that breathes and swells around the pointer, over the first color.
uniform float gap = 16.0;
uniform float dot_size = 2.2;
uniform float swell = 3.2;
uniform float reach = 110.0;

vec4 paint(vec2 uv) {
    float cell = max(gap, 2.0);
    vec2 at = (uv - 0.5) * size;
    vec2 center = (floor(at / cell) + 0.5) * cell;
    float near = hover * smoothstep(reach, 0.0, distance(center, (mouse - 0.5) * size));
    float wave = noise(center * 0.012 + vec2(time * 0.16, -time * 0.1));
    float radius = min(dot_size * (0.6 + 0.7 * wave) * (1.0 + (swell - 1.0) * near), cell * 0.5);
    float ink = smoothstep(radius + 0.5, radius - 0.5, distance(at, center)) * clamp(0.3 + 1.0 * wave + near, 0.0, 1.0);
    vec4 ground = count > 1 ? colors[0] : vec4(colors[0].rgb * 0.1, 1.0);
    float along = clamp(wave * 0.8 + near * 0.6, 0.0, 1.0) * float(max(count - 2, 0));
    int first = min(1 + int(along), count - 1);
    vec3 color = mix(colors[first].rgb, colors[min(first + 1, count - 1)].rgb, fract(along));
    float alpha = mix(ground.a, 1.0, ink);
    return vec4(mix(ground.rgb * ground.a, color, ink) / max(alpha, 0.0001), alpha);
}
