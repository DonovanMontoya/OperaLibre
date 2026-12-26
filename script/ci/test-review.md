# Test review, 26 December 2026

## Good tests

Keep these regression checks. A pass on retry can hide a real timing bug.

| Check | What it caught |
| --- | --- |
| `playback.spec.ts` — offline rewind superseded by another device | The player resumed at 90 seconds instead of 160 when metadata arrived between a seek and a render. [Failure](https://github.com/DonovanMontoya/OperaLibre/actions/runs/49433163891), [fix](https://github.com/DonovanMontoya/OperaLibre/pull/682). |
| `layout.spec.ts` search and `playback.spec.ts` natural completion and rating | Wrapping empty HTTP responses broke library refresh. [Failure](https://github.com/DonovanMontoya/OperaLibre/actions/runs/48805007492), [reproduction and fix](https://github.com/DonovanMontoya/OperaLibre/pull/662). |
| `cover-grid.spec.ts` reload and failed image batches | The puzzle repeated artwork before showing every cover and could miss readable covers after a failed batch. [Failures](https://github.com/DonovanMontoya/OperaLibre/actions/runs/47563554525), [fix](https://github.com/DonovanMontoya/OperaLibre/pull/616). |
| `contrast.spec.ts` after returning to the shelf | The avatar text fell to 1.15:1 against black, below the required 4.5:1. [Measured failure](https://github.com/DonovanMontoya/OperaLibre/actions/runs/51653376971). |
| `AudiobookPlayerTests.testCancelledRemoteSeekDuringQueueAdvance` | Pausing at 1.75× left the recovery checkpoint 0.27 seconds behind the player. [Trace and fix](https://github.com/DonovanMontoya/OperaLibre/pull/693). |
| `nativeAudioReattach.test.ts` queue refresh | Reloading a track lost three quarter-second updates and could start before playback stopped. [Reproduction](https://github.com/DonovanMontoya/OperaLibre/pull/695). |
| `test/tear/progress.tear.ts` and `progressReconciliation.test.ts` | Phone and CarPlay rewinds were lost when local storage filled up. [Model findings](https://github.com/DonovanMontoya/OperaLibre/pull/722), [regressions run against the old code](https://github.com/DonovanMontoya/OperaLibre/pull/725). |
| `progressReconciliation.property.test.ts` and the restore hook examples | The property caught checkpoint drift. The examples cover refusal and lost resend cases outside the model. [Model comparison](https://github.com/DonovanMontoya/OperaLibre/pull/596), [hook regressions](https://github.com/DonovanMontoya/OperaLibre/pull/595). |
| `cancelled_rotation_retries_same_pending_successor_after_delayed_remote_commit` | A child process could keep the recovery lease locked after its owner closed the file. [Failure and fix](https://github.com/DonovanMontoya/OperaLibre/pull/660). |
| `completed_generation_shows_the_final_chapter` | A response could signal completion without the last chapter. The regression reproduced 30 times before the [fix](https://github.com/DonovanMontoya/OperaLibre/pull/572). |

## Baseline

From 26 November 07:57 UTC to 26 December 07:57 UTC, GitHub listed 1,785
pull request workflow runs across all workflows. Of the 543 named CI, 421
ended in success or failure, 119 were cancelled and 3 were still running.
Median wall time from creation to last update was 17m02s across those 421
runs, including queueing and retries. The [full run on the base commit](https://github.com/DonovanMontoya/OperaLibre/actions/runs/51918272436)
took 14m14s.

Of 59 final failures, 33 had only runner losses confirmed by GitHub's
“was not acquired by Runner” annotations, apart from the dependent summary
job. Four more had only download failures or runner losses and download
failures. That makes 37/421 (8.8%) a lower bound for infrastructure failures.
Another 35 runs passed after runner losses alone. We counted each run ID
once and inspected earlier attempts separately.

Fixtures caused additional failures. The [clip removal test](https://github.com/DonovanMontoya/OperaLibre/actions/runs/50501756612)
needed to [wait for the pending clip](https://github.com/DonovanMontoya/OperaLibre/commit/83ee2d4bc772112e2271bb96f56cd8861fa226f6).
The [book preview route](https://github.com/DonovanMontoya/OperaLibre/actions/runs/48463167920)
needed [fresh JSON](https://github.com/DonovanMontoya/OperaLibre/commit/27c34fcde2b23bb10903cb0155eab7330b218e0f)
before rewriting a cached response. Both checks still cover user behavior.
