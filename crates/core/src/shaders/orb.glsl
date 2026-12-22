// A glowing ball of living color, clear around it, for a voice or AI that listens: voice is how loud.
uniform float voice = 0.3;
uniform float fill = 0.7;
uniform float glow = 0.6;
uniform float swirl = 1.0;

vec4 paint(vec2 uv) {
    float unit = min(size.x, size.y) * 0.5 * max(fill, 0.05);
    vec2 p = (uv - 0.5) * size / unit;
    float loud = clamp(voice + 0.35 * hover + 0.35 * press, 0.0, 1.5);
    float a = atan(p.y, p.x);
    float shake = sin(a * 3.0 + time * 2.1) + sin(a * 5.0 - time * 2.9) * 0.6 + 0.5 * sin(a * 2.0 - time * 1.3);
    float r = length(p) / (1.0 + 0.02 * sin(time * 1.4) + 0.035 * loud * shake);
    float z = sqrt(max(1.0 - r * r, 0.0));
    vec2 q = p * (1.5 - 0.6 * z) * swirl;
    for (int i = 1; i < 5; i++) {
        float k = float(i);
        q += 0.6 / k * sin(k * 1.2 * q.yx + time * (0.35 + 0.3 * loud) + vec2(k, k * 2.3));
    }
    vec3 rgb = ramp(0.5 + 0.5 * sin(q.x * 1.3 + q.y));
    float rim = pow(1.0 - z, 2.5);
    rgb = rgb * (0.7 + 0.45 * z - 0.3 * p.y * (1.0 - z)) + rim * 0.45;
    rgb += 0.55 * exp(-dot(p - vec2(-0.38, -0.48), p - vec2(-0.38, -0.48)) * 9.0);
    float body = smoothstep(0.7, -0.7, (r - 1.0) * unit);
    float room = max(0.5 * min(size.x, size.y) / unit, 1.05);
    float halo = glow * (0.6 + 0.6 * loud) * exp(-max(r - 1.0, 0.0) * 4.0) * smoothstep(room, 1.0, length(p));
    vec3 air = ramp(0.5 + 0.5 * sin(a + time * 0.4));
    float alpha = mix(clamp(halo, 0.0, 1.0), 1.0, body);
    return vec4(mix(air, rgb, body) + (hash(uv * size) - 0.5) / 255.0, alpha);
}
