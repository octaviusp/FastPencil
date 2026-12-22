float hash(vec2 p) { vec3 q = fract(vec3(p.xyx) * 0.1031); q += dot(q, q.yzx + 33.33); return fract((q.x + q.y) * q.z); }

float noise(vec2 p) { vec2 i = floor(p); vec2 f = fract(p); vec2 u = f * f * (3.0 - 2.0 * f); return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y); }

float fbm(vec2 p) { float sum = 0.0; float part = 0.5; for (int i = 0; i < 5; i++) { sum += part * noise(p); p = mat2(1.6, 1.2, -1.2, 1.6) * p + 17.0; part *= 0.5; } return sum; }

mat2 rot(float a) { return mat2(cos(a), -sin(a), sin(a), cos(a)); }

float sdBox(vec2 p, vec2 b) { vec2 d = abs(p) - b; return length(max(d, vec2(0.0))) + min(max(d.x, d.y), 0.0); }

float shape(vec2 uv) { vec2 p = (uv - 0.5) * size; float r = p.x < 0.0 ? (p.y < 0.0 ? corners.x : corners.w) : (p.y < 0.0 ? corners.y : corners.z); return sdBox(p, size * 0.5 - vec2(r)) - r; }

vec3 ramp(float t) { float at = clamp(t, 0.0, 1.0) * float(count - 1); int i = int(min(floor(at), float(count - 2))); return mix(colors[max(i, 0)].rgb, colors[min(max(i, 0) + 1, count - 1)].rgb, smoothstep(0.0, 1.0, at - float(max(i, 0)))); }
