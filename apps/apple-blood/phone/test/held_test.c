// Whether the app ends when a call into Blood is refused, whoever calls, and only then. `held_test.sh` builds and runs it.
#include "blood.h"
#include "opera.h"
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <unistd.h>
uint64_t opera_method(uint64_t, uint64_t, uint64_t, uint64_t, uint64_t, uint64_t, uint64_t, uint64_t, double, double, double, double), opera_block(uint64_t, uint64_t, uint64_t, uint64_t), opera_focus(uint64_t, uint64_t, uint64_t, uint64_t, uint64_t, uint64_t, uint64_t), opera_thread(uint64_t);
void opera_later(uint64_t), opera_due(uint64_t), opera_windows(uint64_t), opera_pump(uint64_t);
static void call(int k, uint64_t n) {
    switch (k) {
    case 0: opera_method(n, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0); break; case 1: opera_block(0, n, 0, 0); break; case 2: opera_focus(n, 0, 0, 0, 0, 0, 0); break; case 3: opera_thread(n); break;
    case 4: opera_later(n); break; case 5: opera_due(n); break; case 6: opera_windows(n); break; case 7: opera_pump(n); break; case 8: opera_tell(n, 0); break; case 9: opera_hinge((int32_t)n, 0); break;
    }
}
static int bad;
static void need(int ok, const char *what, int k) { if (!ok) { bad++; printf("NOT %s %d\n", what, k); } }
int main(void) {
    need(opera_method(1, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0, 2.0) == 27, "every number arrives", 0); need(opera_start() == 0 && opera_resume() == 1 && opera_roll_call() == 0, "answers", 0);
    // Without the way in, it goes on: this is what held.c is for.
    need(opera_phone_block(0, 9, 0, 0) == 0 && blood_cdylib_last_trap(), "a call that is refused answers 0", 0);
    for (int k = 0; k < 10; k++) for (int wrong = 0; wrong < 2; wrong++) {
        fflush(stdout); pid_t p = fork(); int s = 0;
        if (!p) { if (!freopen("/dev/null", "w", stderr)) _exit(9); call(k, 0); call(k, wrong ? 9 : 2); _exit(0); }
        waitpid(p, &s, 0);
        if (wrong) need(WIFSIGNALED(s) && WTERMSIG(s) == SIGABRT, "it ends when a call is refused", k); else need(WIFEXITED(s) && WEXITSTATUS(s) == 0, "it goes on", k);
    }
    puts(bad ? "failed" : "ok"); return bad != 0;
}
