/* The few functions the NDK would bring along, and one that Android answers wrongly for us. */
/* Thread-local storage for Android 9. Its loader does not know ELF thread-local storage (that came with Android 10),
   so clang asks this function for the address instead. Normally the NDK's own library holds it. */
typedef unsigned long size_t;
typedef unsigned int pthread_key_t;
typedef struct { size_t size, align; union { size_t index; void *address; } object; void *value; } control;
int pthread_once(int *, void (*)(void));
int pthread_key_create(pthread_key_t *, void (*)(void *));
void *pthread_getspecific(pthread_key_t);
int pthread_setspecific(pthread_key_t, const void *);
int posix_memalign(void **, size_t, size_t);
void free(void *);
void abort(void);
#define SLOTS 64
static pthread_key_t key;
static int once;
static size_t used;
static void end(void *all) {
    void **slots = all;
    /* Other destructors may still ask, so wait for the last rounds: slot 0 counts them. */
    if ((size_t)slots[0] < 3) { slots[0] = (void *)((size_t)slots[0] + 1); pthread_setspecific(key, slots); return; }
    for (int i = 1; i < SLOTS; i++) free(slots[i]);
    free(slots);
}
static void begin(void) { if (pthread_key_create(&key, end)) abort(); }
__attribute__((visibility("hidden"))) void *__emutls_get_address(control *c) {
    pthread_once(&once, begin);
    size_t index = __atomic_load_n(&c->object.index, __ATOMIC_ACQUIRE);
    if (!index) {
        static int lock;
        while (__atomic_exchange_n(&lock, 1, __ATOMIC_ACQUIRE)) {}
        index = c->object.index;
        if (!index) { index = ++used; if (index >= SLOTS) abort(); __atomic_store_n(&c->object.index, index, __ATOMIC_RELEASE); }
        __atomic_store_n(&lock, 0, __ATOMIC_RELEASE);
    }
    void **slots = pthread_getspecific(key);
    if (!slots) {
        if (posix_memalign((void **)&slots, 16, SLOTS * sizeof(void *))) abort();
        for (int i = 0; i < SLOTS; i++) slots[i] = 0;
        if (pthread_setspecific(key, slots)) abort();
    }
    if (!slots[index]) {
        size_t align = c->align < sizeof(void *) ? sizeof(void *) : c->align;
        unsigned char *at;
        if (posix_memalign((void **)&at, align, c->size)) abort();
        for (size_t i = 0; i < c->size; i++) at[i] = c->value ? ((unsigned char *)c->value)[i] : 0;
        slots[index] = at;
    }
    return slots[index];
}

/* Blood asks the system which processor it runs on and lays out its records by the answer. When Android translates this
   library for another processor, as its emulator does, the system names the wrong one. The library knows better. */
long syscall(long, ...);
__attribute__((visibility("hidden"))) int uname(char *name) {
#ifdef __aarch64__
    static const char machine[] = "aarch64";
    long r = syscall(160, name);
#else
    static const char machine[] = "x86_64";
    long r = syscall(63, name);
#endif
    if (r == 0) for (unsigned i = 0; i < sizeof machine; i++) name[4 * 65 + i] = machine[i];
    return (int)r;
}

/* Android has this one only since version 14, and naming it would keep the library from loading on older ones.
   Blood copies with plain reads and writes when it hears that the system does not have it. */
int *__errno(void);
__attribute__((visibility("hidden"))) long copy_file_range(int a, long *b, int c, long *d, size_t e, unsigned f) { *__errno() = 38; return -1; }

/* The way into the library. When one of Blood's checks fails in a library (an index out of range, a number too large), Blood
   leaves the call, answers 0 and lets the program go on, without what the call had in hand: a download could go on that nobody
   counts any more. So the app ends here, as it would after a Java error nobody caught, and starts again from what it has noted. */
typedef unsigned long u64;
int blood_cdylib_last_trap(void);
const char *blood_last_trap_msg(void);
void android_set_abort_message(const char *);
u64 opera_start(u64, u64);
u64 opera_on(u64, u64, u64, int, u64, u64, u64, u64, long);
static u64 mind(u64 answer) {
    if (blood_cdylib_last_trap()) { android_set_abort_message(blood_last_trap_msg()); abort(); }
    return answer;
}
#define JAVA __attribute__((visibility("default")))
JAVA u64 Java_com_operalibre_mobile_Native_start(u64 env, u64 cls) { return mind(opera_start(env, cls)); }
JAVA u64 Java_com_operalibre_mobile_Native_on(u64 env, u64 cls, u64 state, int what, u64 host, u64 a, u64 b, u64 c, long n) { return mind(opera_on(env, cls, state, what, host, a, b, c, n)); }
