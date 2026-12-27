#version 450
// What all of these begin with. Numbers lie in the card's memory as 16-bit floats, four in a `uvec2`, or as 32-bit ones.
// Nothing here needs more than the first Vulkan has.
vec4 opened(uvec2 h) { return vec4(unpackHalf2x16(h.x), unpackHalf2x16(h.y)); }
// The driver may round as it likes when it packs, and some cut off instead, which adds up from step to step. So the number is brought to
// the nearest one that fits first, and to the even one of two that are as near.
uvec2 closed(vec4 v) {
    uvec4 n = floatBitsToUint(v);
    v = uintBitsToFloat((n + 0xfffu + ((n >> 13u) & 1u)) & 0xffffe000u);
    return uvec2(packHalf2x16(v.xy), packHalf2x16(v.zw));
}
vec4 rough(vec4 v) { return opened(closed(v)); }

// How an answer is written down.
const uint WIDE = 2u;      // As 32-bit floats.
const uint ADDED = 4u;     // Added to the 32-bit floats that are there.
const uint BENT = 8u;      // Through GELU, in the form with a tangent, from and to 16-bit floats as whisper.cpp's table has it.
const uint SHIFTED = 16u;  // With an offset for each output.
const uint SMOOTH = 32u;   // Through SiLU.
const uint CUT = 64u;      // No lower than 0.

vec4 bent(vec4 x) {
    vec4 r = rough(x);
    vec4 y = rough(0.5 * r * (1.0 + tanh(0.79788456080286535588 * r * (1.0 + 0.044715 * r * r))));
    return mix(mix(y, vec4(0.0), lessThanEqual(x, vec4(-10.0))), x, greaterThanEqual(x, vec4(10.0)));
}
vec4 smoothed(vec4 x) { return x / (1.0 + exp(-x)); }
