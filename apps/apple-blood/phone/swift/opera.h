// What the Swift files call. held.c passes it on to the Blood library, whose own header `blood.h` the build writes.
#include <stdint.h>
uint64_t opera_start(void);
void opera_tell(uint64_t what, uint64_t object);
uint64_t opera_resume(void);
uint64_t opera_roll_call(void);
void opera_hinge(int32_t how, double degrees);
// support.c: 1 when Blood's timed waits find our `__ulock_wait` and not the system's.
int32_t opera_waits_are_ours(void);
