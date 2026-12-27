// A libvulkan.so.1 that misbehaves, for verify_card.py. It hands everything to the real one (REAL_VULKAN), except for what FAULT asks for,
// words with commas between them:
//   crash   goes down when it is asked for anything       hang    never answers
//   card    says that the processor's card is a real one  room=N  has no memory left from the Nth piece on
//   lost=N  loses the card with the Nth order             late=N  is never done with the Nth order
//   die=N   goes down with the Nth order                  skip=N  leaves out every Nth program without a word
//   odd=N   answers with what is no number from the Nth order on
// Like NVIDIA's on a laptop whose desktop did not answer, it also never answers a program that shows it a desktop.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <signal.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <unistd.h>

// Without a dump of the memory: that is most of a gigabyte each time, with the model in it.
static void crash(void) { prctl(PR_SET_DUMPABLE, 0); raise(SIGSEGV); }
typedef int32_t (*Call)();
static void *(*real)(void *, const char *);
static Call submit, wait_for, allocate, dispatch, properties, map;
static int orders, pieces, programs, maps;
static struct { uint32_t *at; uint64_t size; } mapped[64];

static int fault(const char *name) {
    const char *f = getenv("FAULT"); size_t n = strlen(name);
    for (; f && *f; f += strcspn(f, ","), f += *f == ',') if (!strncmp(f, name, n) && (f[n] == '=' || f[n] == ',' || !f[n])) return f[n] == '=' ? atoi(f + n + 1) : 1;
    return 0;
}
static int32_t my_submit(void *queue, uint32_t n, const void *what, void *fence) {
    orders++;
    if (orders == fault("die")) crash();
    return orders == fault("lost") ? -4 : submit(queue, n, what, fence);
}
static int32_t my_wait(void *device, uint32_t n, const void *fences, uint32_t all, uint64_t time) {
    int32_t r = wait_for(device, n, fences, all, time);
    if (fault("odd") && orders >= fault("odd")) for (int i = 0; i < maps; i++) for (uint64_t k = 0; k < mapped[i].size / 4; k += 1000) mapped[i].at[k] = 0x7fc00000;
    return orders == fault("late") ? 2 : r;
}
static int32_t my_map(void *device, void *memory, uint64_t from, uint64_t size, uint32_t how, void **at) {
    int32_t r = map(device, memory, from, size, how, at);
    if (!r && maps < 64) { mapped[maps].at = *at; mapped[maps++].size = size; }
    return r;
}
static int32_t my_allocate(void *device, const void *what, const void *by, void *memory) { return ++pieces >= fault("room") && fault("room") ? -2 : allocate(device, what, by, memory); }
static void my_dispatch(void *list, uint32_t x, uint32_t y, uint32_t z) { int n = fault("skip"); if (!n || ++programs % n) dispatch(list, x, y, z); }
static void my_properties(void *card, uint32_t *p) { properties(card, p); if (fault("card")) p[4] = 2; }

void *vkGetInstanceProcAddr(void *instance, const char *name) {
    if (fault("crash")) crash();
    if (fault("hang") || getenv("DISPLAY") || getenv("WAYLAND_DISPLAY")) for (;;) pause();
    if (!real) { void *l = dlopen(getenv("REAL_VULKAN"), RTLD_NOW); real = l ? (void *(*)(void *, const char *))dlsym(l, "vkGetInstanceProcAddr") : NULL; }
    void *f = real ? real(instance, name) : NULL;
#define INSTEAD(call, theirs, mine) if (f && !strcmp(name, call)) { theirs = (Call)f; return (void *)mine; }
    INSTEAD("vkQueueSubmit", submit, my_submit) INSTEAD("vkWaitForFences", wait_for, my_wait) INSTEAD("vkAllocateMemory", allocate, my_allocate)
    INSTEAD("vkMapMemory", map, my_map) INSTEAD("vkCmdDispatch", dispatch, my_dispatch) INSTEAD("vkGetPhysicalDeviceProperties", properties, my_properties)
    return f;
}
