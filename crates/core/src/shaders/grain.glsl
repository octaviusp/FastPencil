// A soft gradient with film grain over it, for posters, heroes and covers.
uniform float amount = 0.2;
uniform float angle = 120.0;
uniform float warp = 0.9;
uniform float dot_size = 1.0;
uniform float flicker = 8.0;

vec4 paint(vec2 uv) {
    vec2 p = (uv - 0.5) * size / sqrt(size.x * size.y);
    float t = time * 0.08;
    vec2 bent = p + 0.35 * vec2(noise(p * 1.7 + t), noise(p.yx * 1.7 - t + 9.0));
    float along = dot(uv - 0.5, vec2(cos(radians(angle)), sin(radians(angle))));
    float tone = clamp(0.5 + along + (noise(bent * 2.2 + 3.0) - 0.5) * warp, 0.0, 1.0);
    vec3 rgb = count > 1 ? ramp(tone) : colors[0].rgb * mix(0.25, 1.0, tone);
    vec2 speck = floor(uv * size / max(dot_size, 0.25));
    float frame = mod(floor(time * flicker), 61.0);
    float film = hash(speck + frame * 17.0) + hash(speck + frame * 31.0 + 7.0) - 1.0;
    return vec4(clamp(rgb + film * amount, 0.0, 1.0), 1.0);
}
