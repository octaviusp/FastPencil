// What a program sees and may write as GLSL has it. The struct that follows is made of it.
typedef float2 vec2; typedef float3 vec3; typedef float4 vec4;
typedef int2 ivec2; typedef int3 ivec3; typedef int4 ivec4;
typedef uint2 uvec2; typedef uint3 uvec3; typedef uint4 uvec4; typedef bool2 bvec2;
typedef float2x2 mat2; typedef float3x3 mat3; typedef float4x4 mat4;
static inline thread float2 &operator*=(thread float2 &a, float2x2 m) { a = a * m; return a; }
static inline thread float3 &operator*=(thread float3 &a, float3x3 m) { a = a * m; return a; }
static inline thread float4 &operator*=(thread float4 &a, float4x4 m) { a = a * m; return a; }
template <typename T, typename U> static inline T mod(T x, U y) { return x - y * floor(x / y); }
static inline float atan(float y, float x) { return metal::atan2(y, x); }
static inline float2 atan(float2 y, float2 x) { return metal::atan2(y, x); }
static inline float3 atan(float3 y, float3 x) { return metal::atan2(y, x); }
template <typename T> static inline T atan(T x) { return metal::atan(x); }
template <typename T> static inline T inversesqrt(T x) { return rsqrt(x); }
template <typename T> static inline T dFdx(T x) { return dfdx(x); }
template <typename T> static inline T dFdy(T x) { return dfdy(x); }
template <typename T> static inline T radians(T x) { return x * (M_PI_F / 180.0f); }
template <typename T> static inline T degrees(T x) { return x * (180.0f / M_PI_F); }
template <typename T> static inline vec<bool, vec_elements<T>::value> lessThan(T a, T b) { return a < b; }
template <typename T> static inline vec<bool, vec_elements<T>::value> greaterThan(T a, T b) { return a > b; }

#define PROGRAM_SEES \
    texture2d<float> seen_; texture2d<float> under_; \
    float4 region_; float4 below_; float2 column_[3]; float3 pixels_[3]; float zoom_; \
    float4 content(float2 uv) { \
        float2 page = column_[0] * uv.x + column_[1] * uv.y + column_[2]; \
        float4 made = seen_.sample(clear_edge, (page - region_.xy) / region_.zw, level(0)); \
        return float4(made.rgb / max(made.a, 1e-4), made.a); \
    } \
    float4 behind(float2 uv, float blur) { \
        float2 page = column_[0] * uv.x + column_[1] * uv.y + column_[2]; \
        float3 at = pixels_[0] * page.x + pixels_[1] * page.y + pixels_[2]; \
        float2 pixel = (at.xy / at.z - below_.xy) / below_.zw; \
        float far = blur * zoom_; \
        if (far < 0.5) return float4(under_.sample(near_edge, pixel, level(0)).rgb, 1); \
        float4 sum = 0; \
        float lod = max(log2(far) - 1.0, 0.0); \
        for (int i = 0; i < 24; i++) { \
            float r = sqrt((float(i) + 0.5) / 24.0) * 2.0, a = float(i) * 2.39996; \
            float weight = exp(-r * r * 0.5); \
            sum += float4(under_.sample(near_edge, pixel + float2(cos(a), sin(a)) * r * far / below_.zw, level(lod)).rgb, 1) * weight; \
        } \
        return float4(sum.rgb / sum.a, 1); \
    } \
    float4 behind(float2 uv) { return behind(uv, 0.0); }

