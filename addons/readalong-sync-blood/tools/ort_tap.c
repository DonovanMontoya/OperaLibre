// ort_tap.c: a stand-in for OrtGetApiBase, preloaded into the reference, that writes every tensor going into and out
// of each graph to $REF_DUMP. Test tool only. Build: clang -shared -fPIC -O1 ort_tap.c -o ort_tap.so -ldl
// Record: u32 run, u32 is_output, u32 name length, name, u32 element type, u32 rank, i64 dims, data.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef struct { const void *(*GetApi)(uint32_t); const char *(*GetVersionString)(void); } Base;
enum { RUN = 9, DATA = 51, ELEM = 60, NDIM = 61, DIMS = 62, SHAPE = 65, SLOTS = 600 };
static void *table[SLOTS]; static FILE *out; static uint32_t runs; static Base mine;
typedef void *(*F2)(const void *, void *); typedef void *(*F3)(const void *, void *, size_t);
typedef void *(*RunFn)(void *, const void *, const char *const *, const void *const *, size_t, const char *const *, size_t, void **);
static void put(uint32_t x) { fwrite(&x, 4, 1, out); }
static void dump(const char *name, void *v, uint32_t is_out) {
  void *info = 0, *data = 0; int et = 0; size_t nd = 0; int64_t d[8];
  ((F2)table[SHAPE])(v, &info); ((F2)table[ELEM])(info, &et); ((F2)table[NDIM])(info, &nd); ((F3)table[DIMS])(info, d, nd);
  ((F2)table[DATA])(v, &data);
  size_t n = 1; for (size_t i = 0; i < nd; i++) n *= d[i];
  size_t w = et == 1 || et == 6 ? 4 : et == 7 ? 8 : 1;
  put(runs); put(is_out); put(strlen(name)); fwrite(name, 1, strlen(name), out); put(et); put(nd); fwrite(d, 8, nd, out); fwrite(data, w, n, out);
}
static const Base *real; static RunFn real_run;
static void *tapped_run(void *s, const void *o, const char *const *in, const void *const *iv, size_t ni, const char *const *on, size_t no, void **ov) {
  void *st = real_run(s, o, in, iv, ni, on, no, ov);
  if (!st) { for (size_t i = 0; i < ni; i++) dump(in[i], (void *)iv[i], 0); for (size_t i = 0; i < no; i++) dump(on[i], ov[i], 1); fflush(out); runs++; }
  return st;
}
// With $REF_GRAPHS set, every model is also written there the way the runtime rearranged it before running it.
static void *(*real_open)(const void *, const char *, const void *, void **); static int opened;
static void *tapped_open(const void *e, const char *path, const void *o, void **session) {
  char name[600]; const char *to = getenv("REF_GRAPHS");
  if (to) { snprintf(name, sizeof name, "%s/%d.onnx", to, opened++); ((void *(*)(const void *, const char *))table[11])(o, name); }
  return real_open(e, path, o, session);
}
static void *(*real_open_bytes)(const void *, const void *, size_t, const void *, void **);
static void *tapped_open_bytes(const void *e, const void *d, size_t n, const void *o, void **session) {
  char name[600]; const char *to = getenv("REF_GRAPHS");
  if (to) { snprintf(name, sizeof name, "%s/%d.onnx", to, opened++); ((void *(*)(const void *, const char *))table[11])(o, name); }
  return real_open_bytes(e, d, n, o, session);
}
static const void *get_api(uint32_t v) {
  const void *a = real->GetApi(v); if (!a) return a;
  if (!real_run) { memcpy(table, a, sizeof table); real_run = (RunFn)table[RUN]; table[RUN] = (void *)tapped_run; real_open = table[7]; table[7] = (void *)tapped_open; real_open_bytes = table[8]; table[8] = (void *)tapped_open_bytes; out = fopen(getenv("REF_DUMP"), "wb"); }
  return table;
}
static const char *version(void) { return real->GetVersionString(); }
const Base *OrtGetApiBase(void) {
  if (!real) {
    void *h = dlopen("/srv/operalibre-app/addons/readalong-sync/node_modules/sherpa-onnx-linux-x64/libonnxruntime.so", RTLD_NOW | RTLD_LOCAL);
    const Base *(*f)(void) = (const Base *(*)(void))dlsym(h, "OrtGetApiBase"); real = f();
    fprintf(stderr, "tap: onnxruntime %s\n", real->GetVersionString());
  }
  mine.GetApi = get_api; mine.GetVersionString = version; return &mine;
}
