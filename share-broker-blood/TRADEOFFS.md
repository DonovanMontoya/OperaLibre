# Trade-offs, weak spots and gaps in the gift broker

"Today's" is the broker in `share-broker/`, in TypeScript, as the servers install it.

## Better
- Signing a claim takes about a third less processor time.

That is all. Nobody would feel a difference, and today's broker is smaller and fits Cloudflare better, so it stays the one the
servers install. This one was the last part of the app that had no version in Blood.

## Worse
| | This broker | Today's |
|---|---|---|
| Size | 157 KB, 70 KB compressed, and 5 KB of JavaScript | 47 KB, 12 KB compressed |
| Signing a claim | 164 µs | 227 µs |
| Looking, with nothing new | 219 µs | 149 µs |
| Leaving something | 238 µs | 132 µs |
| Reading a preview of 120 KB | 0.72 ms | 0.46 ms |
| The gift page | 47 µs | 13 µs |
| Refusing a forged claim | 97 µs | 94 µs |

Processor time per request in Node on a laptop, the best of three rounds in turns (2026-12-25, `test/speed.mjs`); more than half
of it is Node's own. In `workerd`, from outside and with storage on disk, a refused request takes as long with either: 2.2 and 2.3 ms.

The reason is the border. JavaScript already has the request and what the room has stored as objects. For the program they
become JSON, which it reads, and its answer is read again. The first version was two to seven times slower than today's because
it read and copied the same text on every level. Now it reads each text once and jumps over strings 16 bytes at a time.
`OPT=3 ./build.sh` takes 20 to 40 µs off a request and adds 60 KB. A whole gift is some dozens of requests, so size was preferred.

None of this is felt: Cloudflare allows 10 ms of processor time per request on its free plan and 3 MB for a compressed Worker.

## What stays JavaScript
- `host/`: Cloudflare starts a Worker as a JavaScript module and gives requests, storage and random numbers only to JavaScript.
- The script in the gift page, 4 KB. It runs in the browser of whoever opens a link, which has nothing else to run, and the
  page's policy allows this one script and no connections, so it could not load a program either. It is to the letter the one
  of today's page. A test in `page.blood` fails if the policy does not match the script.

## Different
- Half a surrogate pair (`"\ud800"`) as the number in a claim becomes the replacement character, because Blood's texts are
  UTF-8. Such a claim cannot be had: the broker signs only letters, digits, `-` and `_`. In a message, which may hold
  anything, it stays as it came.
- A room reads a body before it looks at the address. Only the front reaches a room, and it has already checked the length.
- After a fault inside the program the request fails, nothing of it is stored, and the next request starts the program
  afresh. None has been seen.

## How it was tested
- `test/both.mjs`: 470,000 requests, ten seeds, and in each round every limit from both sides. Status, headers, body and
  everything stored were the same after each. The requests hold broken JSON, wrong types, the same name twice, bodies that
  are not UTF-8, and claims with odd content and the right signature. They reach every line of today's broker but the
  clearing of two caches, three checks that repeat an earlier one, and the page's script.
- Would that comparison notice a mistake? `test/faults.py` planted 713 small faults in the Blood, one at a time: every comparison,
  `and`, `or`, `true`, `false` and number changed once. 629 were noticed. Of the other 84, 33 were gaps in the comparison,
  which has these cases now and finds nothing wrong with them. The last 51 were looked at one by one: another check covers them,
  or they concern something neither broker ever stores or sends, or half a surrogate pair, whose case is described above.
- `test/today.sh`: the 32 tests of `share-broker/` that need no browser pass.
- `test/worker.mjs`: 67 requests in `workerd` 1.20261223.1 with storage on disk, then each broker went on with the other's rooms.
- `verify_sending.py` with `BROKER_WORKER=OUT`: whole gifts through it with both servers, 43 checks: resuming, forged requests,
  taking back, crashes, the relay.

## Not tested
- At Cloudflare itself. `workerd` is the same runtime, but limits, several places in the world and moving rooms are not in it.
- Installing it from a server. `share_broker_worker.json` holds text only; a server would have to send the program as a part of
  type `application/wasm` too.
- The page in a browser: it is byte for byte today's, whose tests open it in Chromium.
