// Frosted glass with a fine grain over what is behind it, for panels, bars and sheets.
uniform float blur = 18.0;
uniform float tint = 0.14;
uniform float grain = 0.05;
uniform float rough = 3.0;
uniform float edge = 0.35;

vec4 paint(vec2 uv) {
    vec2 at = uv * size;
    vec2 speck = vec2(hash(floor(at * 2.0)), hash(floor(at * 2.0) + 19.0)) - 0.5;
    vec3 rgb = behind(uv + speck * rough / size, blur).rgb;
    float gray = dot(rgb, vec3(0.299, 0.587, 0.114));
    rgb = mix(vec3(gray), rgb, 1.25);
    // A tint below zero darkens in place of lightening.
    rgb = mix(rgb, vec3(tint < 0.0 ? 0.0 : 1.0), abs(tint) * (1.15 - 0.3 * uv.y));
    rgb += speck.x * grain;
    float inside = -shape(uv);
    rgb += edge * smoothstep(1.6, 0.4, inside) * (0.35 + 0.65 * (1.0 - uv.y));
    rgb += hover * 0.07 * exp(-dot(at - mouse * size, at - mouse * size) / 9000.0);
    return vec4(rgb, 1.0);
}
