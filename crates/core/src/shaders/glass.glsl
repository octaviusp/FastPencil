// Clear glass that bends what is behind it at its edge, with a light that follows the pointer.
uniform float blur = 2.0;
uniform float bend = 28.0;
uniform float edge = 26.0;
uniform float split = 0.12;
uniform float tint = 0.08;

vec4 paint(vec2 uv) {
    vec2 at = (uv - 0.5) * size;
    float d = -shape(uv);
    float rim = 1.0 - clamp(d / edge, 0.0, 1.0);
    vec2 out_ = vec2(shape(uv + vec2(1.0, 0.0) / size) - shape(uv - vec2(1.0, 0.0) / size), shape(uv + vec2(0.0, 1.0) / size) - shape(uv - vec2(0.0, 1.0) / size));
    vec2 normal = length(out_) > 0.0 ? normalize(out_) : vec2(0.0);
    vec2 push = -normal * bend * (1.0 - sqrt(max(1.0 - rim * rim, 0.0))) / size;
    vec3 rgb = vec3(behind(uv + push * (1.0 + split), blur).r, behind(uv + push, blur).g, behind(uv + push * (1.0 - split), blur).b);
    rgb = mix(rgb, vec3(1.0), tint);
    vec2 light = normalize(mix(vec2(-0.6, -0.8), mouse - 0.5 + vec2(0.001), hover));
    float shine = pow(rim, 5.0) * (0.35 + 0.65 * pow(abs(dot(normal, light)), 3.0));
    return vec4(rgb + shine * 0.75, 1.0);
}
