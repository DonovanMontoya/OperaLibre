// The end of a product: four numbers of one row, from output `j` on.
layout(std430, binding = 0) readonly buffer A { uvec2 a[]; };
layout(std430, binding = 1) readonly buffer B { uvec2 b[]; };
layout(std430, binding = 2) readonly buffer C { float offsets[]; };
layout(std430, binding = 3) writeonly buffer D { uvec2 halves[]; };
layout(std430, binding = 4) buffer E { float wholes[]; };
// Where a table begins, how far its rows and its heads are apart: all in numbers, and multiples of four.
layout(push_constant) uniform Say {
    uint rows, inputs, outputs, how;
    float by;
    uint a_at, a_step, a_head, b_at, b_step, b_head, o_at, o_step, o_head;
    float zero;
};

// Four numbers of the second table from `at` on. With BYTES it holds bytes, each `zero` too high.
#ifdef BYTES
vec4 weights(uint at) { uint w = b[at / 8u][(at / 4u) % 2u]; return vec4(uvec4(w, w >> 8, w >> 16, w >> 24) & 255u) - zero; }
#else
vec4 weights(uint at) { return opened(b[at / 4u]); }
#endif

void put(uint row, uint j, uint head, vec4 sum) {
    if (row >= rows || j >= outputs) return;
    vec4 v = sum * by;
    if ((how & SHIFTED) != 0u) for (uint i = 0u; i < 4u; i++) if (j + i < outputs) v[i] += offsets[j + i];
    if ((how & BENT) != 0u) v = bent(v);
    if ((how & SMOOTH) != 0u) v = smoothed(v);
    if ((how & CUT) != 0u) v = max(v, vec4(0.0));
    uint at = o_at + head * o_head + row * o_step + j;
    if ((how & (WIDE | ADDED)) == 0u) { halves[at / 4u] = closed(v); return; }
    for (uint i = 0u; i < 4u; i++) if (j + i < outputs) wholes[at + i] = (how & ADDED) != 0u ? wholes[at + i] + v[i] : v[i];
}
