// Rings: a Metal fragment function on its own (the preview's vertex
// function hands it the position and `uv` as `[[user(locn0)]]`). Compiled
// by macOS's Metal; previewed on macOS only. The preview fills in `time`;
// `rings` and `tint` are yours, from the struct at `[[buffer(0)]]`.

#include <metal_stdlib>
using namespace metal;

struct Params {
    float time;
    float rings;
    float3 tint;
};

struct FragmentIn {
    float4 position [[position]];
    float2 uv [[user(locn0)]];
};

fragment float4 fragment_main(FragmentIn in [[stage_in]],
                              constant Params &params [[buffer(0)]]) {
    float d = length(in.uv - 0.5);
    float v = 0.5 + 0.5 * sin(d * params.rings * 40.0 - params.time * 3.0);
    return float4(params.tint * v, 1.0);
}
