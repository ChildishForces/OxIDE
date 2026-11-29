// A Metal vertex and fragment function: the vertex function twists the
// mesh (its attributes at `[[attribute(0)]]` to `(2)`: position, normal,
// uv), the fragment function shades it. The preview fills in `mvp` and
// `time`; `twist` is yours.

#include <metal_stdlib>
using namespace metal;

struct VertexIn {
    float3 position [[attribute(0)]];
    float3 normal [[attribute(1)]];
    float2 uv [[attribute(2)]];
};

struct VertexOut {
    float4 position [[position]];
    float3 normal;
    float2 uv;
};

struct Params {
    float4x4 mvp;
    float time;
    float twist;
};

vertex VertexOut vertex_main(VertexIn in [[stage_in]],
                             constant Params &params [[buffer(0)]]) {
    float a = in.position.y * params.twist * sin(params.time);
    float c = cos(a);
    float s = sin(a);
    float3 p = float3(in.position.x * c - in.position.z * s, in.position.y,
                      in.position.x * s + in.position.z * c);
    VertexOut out;
    out.position = params.mvp * float4(p, 1.0);
    out.normal = in.normal;
    out.uv = in.uv;
    return out;
}

fragment float4 fragment_main(VertexOut in [[stage_in]]) {
    float lit = max(dot(normalize(in.normal), normalize(float3(0.4, 0.8, 0.6))), 0.0);
    return float4(float3(in.uv, 1.0) * (0.2 + 0.8 * lit), 1.0);
}
