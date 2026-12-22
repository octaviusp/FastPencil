// Sunlight through water: a bright web that dances over the first colors, for calm backgrounds.
uniform float scale = 1.0;
uniform float depth = 1.0;
uniform float light = 1.0;

vec4 paint(vec2 uv) {
    vec2 p = (uv - 0.5) * size / sqrt(size.x * size.y) * 13.0 * scale;
    p += 1.4 * vec2(noise(p * 0.5 + time * 0.12), noise(p * 0.5 - time * 0.1 + 7.0));
    // How much the waves above gather the rays that fall here.
    float xx = 1.0;
    float yy = 1.0;
    float xy = 0.0;
    for (int i = 0; i < 7; i++) {
        float k = float(i);
        float a = k * 2.399;
        vec2 dir = vec2(cos(a), sin(a)) * (0.9 + 0.22 * k);
        float bend = 0.36 * depth * sin(dot(dir, p) + time * (0.5 + 0.12 * k) + k * 1.7) / (1.0 + 0.12 * k);
        xx += bend * dir.x * dir.x;
        yy += bend * dir.y * dir.y;
        xy += bend * dir.x * dir.y;
    }
    float web = 0.16 / (abs(xx * yy - xy * xy) + 0.13);
    vec3 rgb = ramp(0.15 + 0.6 * noise(p * 0.25 + 3.0) + 0.15 * (0.5 - uv.y));
    rgb = rgb * (0.72 + 0.35 * web) + mix(colors[count - 1].rgb, vec3(1.0), 0.6) * web * web * 0.5 * light;
    return vec4(rgb + (hash(uv * size) - 0.5) / 255.0, 1.0);
}
