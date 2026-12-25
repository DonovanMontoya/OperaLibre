/* A `libcuda.so.1` that fails when it is told to, for verify_card.py. It passes every call on to the driver's own library, $REAL, or, without
   that, says yes to everything and answers with bytes of $FILL. The call number $FAIL_AT fails, and so does every one of the function $FAIL_NAME.
   How many calls there were is written to $COUNT when the program ends.

       gcc -shared -fPIC -O1 fake_card.c -o libcuda.so.1 -ldl */
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static long calls;
static void *real(const char *name) {
    static void *library;
    const char *path = getenv("REAL");
    if (!library && path && *path && !(library = dlopen(path, RTLD_NOW))) abort();
    return library ? dlsym(library, name) : 0;
}
static int told_to_fail(const char *name) {
    const char *at = getenv("FAIL_AT"), *which = getenv("FAIL_NAME");
    calls++;
    return (at && atol(at) == calls) || (which && !strcmp(which, name));
}
__attribute__((destructor)) static void count(void) {
    const char *path = getenv("COUNT");
    FILE *f = path ? fopen(path, "w") : 0;
    if (f) { fprintf(f, "%ld\n", calls); fclose(f); }
}

#define CALL(name, types, args, otherwise) \
    int name types { if (told_to_fail(#name)) return 999; int (*own) types = real(#name); if (own) return own args; otherwise; return 0; }
typedef unsigned long long at;
CALL(cuInit, (unsigned flags), (flags), )
CALL(cuDeviceGet, (int *out, int n), (out, n), *out = 0)
CALL(cuCtxCreate_v2, (at *out, unsigned flags, int device), (out, flags, device), *out = 1)
CALL(cuCtxDestroy_v2, (at context), (context), )
CALL(cuModuleLoadData, (at *out, const void *text), (out, text), *out = 1)
#ifndef OLD
CALL(cuModuleGetFunction, (at *out, at module, const char *name), (out, module, name), *out = 1)
#endif
CALL(cuMemAllocHost_v2, (at *out, size_t bytes), (out, bytes), *out = (at)calloc(1, bytes))
CALL(cuMemAlloc_v2, (at *out, size_t bytes), (out, bytes), *out = 4096)
CALL(cuMemFree_v2, (at a), (a), )
CALL(cuMemsetD8_v2, (at a, unsigned char byte, size_t bytes), (a, byte, bytes), )
CALL(cuMemcpyHtoD_v2, (at to, const void *from, size_t bytes), (to, from, bytes), )
CALL(cuMemcpyDtoH_v2, (void *to, at from, size_t bytes), (to, from, bytes), memset(to, getenv("FILL") ? atoi(getenv("FILL")) : 0, bytes))
CALL(cuLaunchKernel, (at f, unsigned x, unsigned y, unsigned z, unsigned a, unsigned b, unsigned c, unsigned shared, at stream, void **values, void **extra), (f, x, y, z, a, b, c, shared, stream, values, extra), )
int cuGetErrorString(int code, const char **out) { int (*own)(int, const char **) = real("cuGetErrorString"); if (own) return own(code, out); *out = "told to fail"; return 0; }
