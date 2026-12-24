// cc -pthread -rdynamic support.c support_test.c -ldl   sleepers, wakers and folders, for a few seconds. Says what went wrong, or "ok".
#include "opera.h"
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
int __ulock_wait(uint32_t, void *, uint64_t, uint32_t); int __ulock_wake(uint32_t, void *, uint64_t); ssize_t __getdirentries64(int, void *, size_t, off_t *);
#define NEED(x) do { if (!(x)) { printf("line %d: %s\n", __LINE__, #x); exit(1); } } while (0)
enum { WAIT = 0x1000001, ALL = 0x1000101, THREADS = 8, ROUNDS = 200000 };
// The lock that Blood's mutex is: 0 free, 1 taken, 2 taken and somebody sleeps. A lost wake stops the test for good.
static _Atomic uint32_t locks[3]; static long sums[3];
static void take(_Atomic uint32_t *l, int timed) { uint32_t c = 0; if (atomic_compare_exchange_strong(l, &c, 1)) return; while (atomic_exchange(l, 2) != 0) __ulock_wait(WAIT, l, 2, timed ? 500 : 0); }
static void give(_Atomic uint32_t *l) { if (atomic_exchange(l, 0) == 2) __ulock_wake(WAIT, l, 0); }
static void *work(void *who) { unsigned seed = (unsigned)(uintptr_t)who; for (int i = 0; i < ROUNDS; i++) { int k = rand_r(&seed) % 3; take(&locks[k], rand_r(&seed) % 4 == 0); sums[k]++; if (i % 64 == 0) sched_yield(); give(&locks[k]); } return 0; }
static _Atomic uint32_t gate, through;
static void *stand(void *x) { while (atomic_load(&gate) == 0) __ulock_wait(WAIT, &gate, 0, 0); atomic_fetch_add(&through, 1); return x; }
int main(void) {
    pthread_t t[THREADS]; NEED(opera_waits_are_ours() == 1);
    for (int i = 0; i < THREADS; i++) pthread_create(&t[i], 0, work, (void *)(uintptr_t)(i + 1));
    for (int i = 0; i < THREADS; i++) pthread_join(t[i], 0);
    NEED(sums[0] + sums[1] + sums[2] == (long)THREADS * ROUNDS);
    for (int round = 0; round < 300; round++) {
        atomic_store(&gate, 0); atomic_store(&through, 0);
        for (int i = 0; i < THREADS; i++) pthread_create(&t[i], 0, stand, 0);
        if (round % 3 == 0) usleep(300);
        atomic_store(&gate, 1); __ulock_wake(ALL, &gate, 0);
        for (int i = 0; i < THREADS; i++) pthread_join(t[i], 0);
        NEED(atomic_load(&through) == THREADS);
    }
    uint32_t word = 5; NEED(__ulock_wait(WAIT, &word, 4, 0) >= 0); NEED(__ulock_wait(WAIT, &word, 5, 2000) == -ETIMEDOUT); NEED(__ulock_wake(ALL, &word, 0) == -ENOENT); NEED(__ulock_wait(7, &word, 5, 1) == -EINVAL);
    char home[] = "/tmp/opl-support-XXXXXX", path[400]; NEED(mkdtemp(home));
    enum { FILES = 900 };
    for (int i = 0; i < FILES; i++) { snprintf(path, sizeof path, "%s/%d-%.*s", home, i, i % 200, "nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn"); if (i % 5) close(open(path, O_CREAT | O_WRONLY, 0600)); else mkdir(path, 0700); }
    int fd = open(home, O_RDONLY | O_DIRECTORY); char buf[4096]; off_t at = 0; ssize_t n; static char seen[FILES]; int all = 0, dots = 0, calls = 0;
    while ((n = __getdirentries64(fd, buf, sizeof buf, &at)) > 0) for (ssize_t p = (calls++, 0); p < n;) {
        uint16_t size, l; memcpy(&size, buf + p + 16, 2); memcpy(&l, buf + p + 18, 2); char *name = buf + p + 21; NEED(size % 8 == 0 && p + size <= n && strlen(name) == l);
        if (name[0] == '.') dots++; else { int i = atoi(name); NEED(!seen[i]); seen[i] = 1; all++; NEED(buf[p + 20] == (i % 5 ? DT_REG : DT_DIR)); snprintf(path, sizeof path, "%s/%s", home, name); }
        p += size;
    }
    NEED(n == 0 && all == FILES && dots == 2 && calls > 20); NEED(fcntl(fd, F_GETFD) != -1); close(fd);
    errno = 0; at = 0; NEED(__getdirentries64(-1, buf, sizeof buf, &at) == -1 && errno == EBADF);
    DIR *d = opendir(home); for (struct dirent *e; (e = readdir(d));) { snprintf(path, sizeof path, "%s/%s", home, e->d_name); if (e->d_name[0] != '.') remove(path); } closedir(d); NEED(rmdir(home) == 0);
    puts("ok"); return 0;
}
