# The gift broker in Blood

The Cloudflare Worker of [`share-broker`](../share-broker/README.md), with everything it decides written in Blood and compiled
to WebAssembly. It answers the same requests in the same way and keeps the same things in a room, so either can go on with
the rooms the other one left.

Nothing uses it yet. Both servers still install the broker in TypeScript, and this one has never run at Cloudflare itself, only
in Cloudflare's runtime (`workerd`) on a computer.

| File | What it does |
|---|---|
| `broker/front.blood` | what everybody can reach: who may ask, signing a claim, handing on to a room |
| `broker/room.blood` | one room: entering, resuming, sending, looking, the preview, giving it up |
| `broker/claims.blood` | what is signed and later believed; the owner's and the recipient's secrets |
| `broker/links.blood` | the two files that let a link open the app |
| `broker/page.blood` | the page a gift's link opens in a browser, made by `page.mjs` from the one in TypeScript |
| `broker/reader.blood` | reads JSON as JavaScript does, as stretches of the text |
| `broker/main.blood` | the functions the Worker calls |
| `host/index.js`, `host/broker.js` | what a Worker needs in JavaScript |

## How the two halves talk
The JavaScript hands a request over as JSON. The program answers with a status, headers and, behind a line break, what to
send. It can also ask for something first: the body (`read`, with the most it may be), what the room has stored under some
keys (`need`), or another room's answer (`pass`). Then the JavaScript gets it and asks again with that added. The program
remembers nothing in between. A room's storage is read and written within one transaction, and the program is asked inside it.

## Building and testing
```sh
./build.sh OUT                    # broker.wasm, broker.js, index.js
node test/both.mjs OUT            # the same requests to both brokers: answers and storage after each
test/today.sh OUT                 # the tests of share-broker/ against this one
node test/worker.mjs OUT WORKERD  # both in Cloudflare's runtime; each goes on with the other's rooms
node test/speed.mjs OUT           # processor time per request
python3 test/faults.py            # plants faults and tells which ones both.mjs misses; two hours
BROKER_WORKER=OUT python apps/server-blood/verify_sending.py …   # whole gifts through it
```
`WORKERD` is the program in the npm package `@cloudflare/workerd-linux-64`. No test reaches the internet.

[TRADEOFFS.md](TRADEOFFS.md) has the measurements, the differences and what is not tested.
