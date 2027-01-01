/* What the NDK puts into every library itself. */
__attribute__((visibility("hidden"))) void *__dso_handle = &__dso_handle;
int __cxa_atexit(void (*)(void *), void *, void *);
__attribute__((visibility("hidden"))) int atexit(void (*f)(void)) { return __cxa_atexit((void (*)(void *))f, 0, &__dso_handle); }
