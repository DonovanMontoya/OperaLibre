// Three functions that Blood's runtime takes from Apple's system library, where they are not public. The App Store refuses apps
// that ask for such names, so the app brings its own, made of public functions. A name that the app itself has is never looked for
// in the system library. support_test.c runs them on any computer.
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

// A thread that sleeps until somebody says that the number at `at` has changed. The chain and `woken` belong to the shelf's lock.
typedef struct Sleeper { struct Sleeper *next; void *at; pthread_cond_t bell; int woken; } Sleeper;
typedef struct { pthread_mutex_t lock; Sleeper *first; } Shelf;
#define S { PTHREAD_MUTEX_INITIALIZER, 0 }
static Shelf shelves[16] = { S, S, S, S, S, S, S, S, S, S, S, S, S, S, S, S };
static Shelf *shelf_of(void *at) { uintptr_t n = (uintptr_t)at >> 2; return &shelves[(n ^ n >> 7 ^ n >> 13) & 15]; }

// Sleeps while the number at `at` is `value`, for `most` microseconds or without end when that is 0. As with `ULF_NO_ERRNO`:
// 0 or more after a wake or when the number is another one already, else the error's number below zero.
__attribute__((visibility("default"), used)) int __ulock_wait(uint32_t how, void *at, uint64_t value, uint32_t most) {
    if ((how & 0xff) != 1) return -EINVAL;
    Shelf *shelf = shelf_of(at); Sleeper me = { 0, at, PTHREAD_COND_INITIALIZER, 0 }; int r = 0;
    pthread_mutex_lock(&shelf->lock);
    // Looked at under the lock that the waker needs too: a change is either seen here or rings the bell.
    if (atomic_load((_Atomic uint32_t *)at) == (uint32_t)value) {
        struct timespec t; clock_gettime(CLOCK_REALTIME, &t);
        uint64_t end = (uint64_t)t.tv_nsec + (uint64_t)most * 1000; t.tv_sec += end / 1000000000; t.tv_nsec = end % 1000000000;
        me.next = shelf->first; shelf->first = &me;
        while (!me.woken && r == 0) r = most ? pthread_cond_timedwait(&me.bell, &shelf->lock, &t) : pthread_cond_wait(&me.bell, &shelf->lock);
        if (me.woken) r = 0;
        else for (Sleeper **p = &shelf->first; *p; p = &(*p)->next) if (*p == &me) { *p = me.next; break; }
    }
    pthread_mutex_unlock(&shelf->lock); pthread_cond_destroy(&me.bell);
    return -r;
}

// Wakes one sleeper, the one that has slept longest, or with 0x100 all of them.
__attribute__((visibility("default"), used)) int __ulock_wake(uint32_t how, void *at, uint64_t unused) {
    (void)unused; Shelf *shelf = shelf_of(at); int n = 0;
    pthread_mutex_lock(&shelf->lock);
    for (;;) {
        Sleeper **last = 0;
        for (Sleeper **p = &shelf->first; *p; p = &(*p)->next) if ((*p)->at == at) last = p;
        if (!last) break;
        Sleeper *s = *last; *last = s->next; s->woken = 1; n++;
        // Rung before the lock is given back: after that the sleeper and its bell may be gone.
        pthread_cond_signal(&s->bell);
        if (!(how & 0x100)) break;
    }
    pthread_mutex_unlock(&shelf->lock);
    return n ? 0 : -ENOENT;
}

// The next names of an open folder, packed as Apple's `struct dirent`, whose places Blood knows: number 0, offset 8, length of the
// record 16, of the name 18, kind 20, name 21. `at` is 0 in the first call and belongs to this function: how many names were given.
__attribute__((visibility("default"), used)) ssize_t __getdirentries64(int folder, void *into, size_t room, off_t *at) {
    int own = dup(folder); if (own < 0) return -1;
    DIR *d = fdopendir(own); if (!d) { int e = errno; close(own); errno = e; return -1; }
    // The copy shares its place with `folder`, and reading ahead has moved it.
    rewinddir(d);
    size_t used = 0; off_t n = 0; int bad = 0;
    for (;;) {
        errno = 0; struct dirent *e = readdir(d);
        if (!e) { bad = errno; break; }
        if (n++ < *at) continue;
        size_t long_ = strlen(e->d_name), size = (21 + long_ + 1 + 7) & ~(size_t)7;
        if (used + size > room) { if (!used) bad = EINVAL; break; }
        char *o = (char *)into + used; memset(o, 0, size);
        uint64_t number = e->d_ino, next = (uint64_t)n; uint16_t s = (uint16_t)size, l = (uint16_t)long_;
        memcpy(o, &number, 8); memcpy(o + 8, &next, 8); memcpy(o + 16, &s, 2); memcpy(o + 18, &l, 2); o[20] = (char)e->d_type; memcpy(o + 21, e->d_name, long_);
        used += size; *at = n;
    }
    closedir(d);
    if (bad && !used) { errno = bad; return -1; }
    return (ssize_t)used;
}

// Blood looks for the timed wait by name while the app runs. If it found the system's, a sleeper would miss our wake and only look
// again after a second.
int32_t opera_waits_are_ours(void) { return dlsym(RTLD_DEFAULT, "__ulock_wait") == (void *)__ulock_wait; }
#ifdef __APPLE__
_Static_assert(offsetof(struct dirent, d_name) == 21 && offsetof(struct dirent, d_reclen) == 16, "Apple's struct dirent is another one");
#endif
