// The way into the Blood library, for Apple and for Swift. In a library Blood does not end the program when one of its checks fails
// (an index out of range, a number too large): it leaves the call, answers 0 and lets the rest go on. What the call had in hand is
// lost then, perhaps the whole player, and the sound would play on while nobody notes the place. So the app ends here and starts
// again from its last note, which is at most seconds old.
#include "blood.h"
#include "opera.h"
#include <stdio.h>
#include <stdlib.h>
#ifdef __APPLE__
#include <os/log.h>
#endif

static void mind(void) {
    if (!blood_cdylib_last_trap()) return;
    const char *why = blood_last_trap_msg();
#ifdef __APPLE__
    os_log_fault(OS_LOG_DEFAULT, "OperaLibre ends: %{public}s", why);
#endif
    fprintf(stderr, "OperaLibre ends: %s\n", why); abort();
}
#define ANSWERS(name, params, args) uint64_t opera_##name params { uint64_t r = opera_phone_##name args; mind(); return r; }
#define DOES(name, params, args) void opera_##name params { opera_phone_##name args; mind(); }

// Apple's.
ANSWERS(method, (uint64_t this_, uint64_t sel, uint64_t a, uint64_t b, uint64_t c, uint64_t d, uint64_t e, uint64_t f, double p, double q, double r_, double s), (this_, sel, a, b, c, d, e, f, p, q, r_, s))
ANSWERS(block, (uint64_t block, uint64_t a, uint64_t b, uint64_t c), (block, a, b, c))
ANSWERS(focus, (uint64_t this_, uint64_t sel, uint64_t a, uint64_t b, uint64_t c, uint64_t d, uint64_t e), (this_, sel, a, b, c, d, e))
ANSWERS(thread, (uint64_t line), (line))
DOES(later, (uint64_t what), (what))
DOES(due, (uint64_t ticket), (ticket))
DOES(windows, (uint64_t what), (what))
DOES(pump, (uint64_t with), (with))
// Swift's.
ANSWERS(start, (void), ())
ANSWERS(resume, (void), ())
ANSWERS(roll_call, (void), ())
DOES(tell, (uint64_t what, uint64_t object), (what, object))
DOES(hinge, (int32_t how, double degrees), (how, degrees))
