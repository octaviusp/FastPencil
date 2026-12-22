// The layer as a printed page: dots of cyan, magenta, yellow and black on paper.
uniform float dot_size = 5.0;
uniform float paper = 0.97;
uniform float ink = 1.0;

float plate(vec2 uv, float turn, float tone) {
    float cell = max(dot_size, 1.5);
    vec2 q = fract(rot(radians(turn)) * (uv * size) / cell) - 0.5;
    // As wide as covers that much of the cell, and all of it at the end.
    float radius = sqrt(clamp(tone, 0.0, 1.0)) * mix(0.564, 0.74, tone * tone);
    return smoothstep(0.6, -0.6, (length(q) - radius) * cell) * smoothstep(0.0, 0.2, radius) * ink;
}

vec4 paint(vec2 uv) {
    vec4 seen = content(uv);
    vec3 tone = 1.0 - seen.rgb;
    float black = min(tone.r, min(tone.g, tone.b));
    tone = (tone - black) / max(1.0 - black, 0.001);
    vec3 rgb = vec3(paper);
    rgb *= mix(vec3(1.0), vec3(0.0, 0.66, 0.93), plate(uv, 15.0, tone.r));
    rgb *= mix(vec3(1.0), vec3(0.93, 0.12, 0.55), plate(uv, 75.0, tone.g));
    rgb *= mix(vec3(1.0), vec3(1.0, 0.9, 0.1), plate(uv, 0.0, tone.b));
    rgb *= mix(vec3(1.0), vec3(0.1), plate(uv, 45.0, black));
    return vec4(rgb, seen.a);
}
