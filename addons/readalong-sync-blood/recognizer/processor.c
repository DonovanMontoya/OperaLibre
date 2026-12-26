// What an x64 processor can do. Windows tells of AVX2 only, and a virtual machine may have that and hide the rest.
#include <stdint.h>
#if defined(__x86_64__)
#include <cpuid.h>
#endif

// Whether it has everything that compilers call x86-64-v3, and the system keeps the wide registers.
int32_t opl_processor_is_v3(void) {
#if defined(__x86_64__)
    uint32_t a, b, c, d;
    // SSE3, SSSE3, FMA, CMPXCHG16B, SSE4.1, SSE4.2, MOVBE, POPCNT, OSXSAVE, AVX, F16C
    const uint32_t first = 1u << 0 | 1u << 9 | 1u << 12 | 1u << 13 | 1u << 19 | 1u << 20 | 1u << 22 | 1u << 23 | 1u << 27 | 1u << 28 | 1u << 29;
    if (!__get_cpuid(1, &a, &b, &c, &d) || (c & first) != first) return 0;
    uint32_t low, high;
    __asm__("xgetbv" : "=a"(low), "=d"(high) : "c"(0));
    if ((low & 6) != 6) return 0;
    // BMI1, AVX2, BMI2
    const uint32_t seventh = 1u << 3 | 1u << 5 | 1u << 8;
    if (!__get_cpuid_count(7, 0, &a, &b, &c, &d) || (b & seventh) != seventh) return 0;
    // LAHF in 64 bits, LZCNT
    const uint32_t more = 1u << 0 | 1u << 5;
    return __get_cpuid(0x80000001u, &a, &b, &c, &d) && (c & more) == more;
#else
    return 0;
#endif
}
