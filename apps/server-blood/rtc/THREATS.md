# Threats

`rtc` connects this server to a stranger's phone over UDP. Everything that arrives is hostile until shown otherwise, and stays under limits after that.

## What has to hold

1. Nothing of the book is sent to anyone but the peer whose certificate hash is in the answer.
2. Nobody on the way can read or change what is sent.
3. No datagram, however made, crashes the server, makes it use more memory than the limits below, or makes it send more than a trickle to someone who did not ask.

## Who is trusted with what

- **The caller** makes sure that the answer is the recipient's. For gifts, `server/gift_sender.blood` checks an HMAC over both descriptions with a key that is only in the link. Everything here rests on the fingerprint in that answer: whoever can forge an answer gets the book.
- **The broker** carries both descriptions, so it knows the ICE passwords. They only open the way to the DTLS handshake. They do not let anyone finish it, but whoever has them can spoil it from any address. **The broker has to be the owner's own:** the page a gift's link opens is served by it, so a changed broker could have that page send it the link's key. The Rust server's design is the same.
- **The peer** is not trusted either once it is known. Its SCTP packets are checked against what was really sent.
- **STUN servers and relays** are the owner's choice. They see addresses and how much is sent. A relay's answers count only with the right keyed hash; a STUN server's have none, so a lying one can only add a useless address to the offer.

## What an attacker can try

| Try | What stops it |
| --- | --- |
| Another certificate, or one stolen without its key | SHA-256 of the certificate is compared with the answer before its key is used; the handshake signature proves the key is held (`dtls.blood`) |
| Changing the handshake, or a weaker suite, curve or version | There is one of each. The last message covers every byte before it. Without the extended master secret there is no connection |
| Compression, renegotiation, resumption | Not there. A second handshake ends the connection |
| Repeating or reordering records | A window of 64 numbers, updated only after a record was found genuine |
| Using a nonce twice | A record's number is its nonce, is never set back and stops far below its end. Repeated flights get new numbers |
| Forged alerts or handshakes in the clear, to end a connection | Alerts in the clear are ignored, and after the handshake everything in the clear is. Until then a forged message from the peer's own address can spoil the attempt, as dropping the real ones would |
| Datagrams from anywhere | Only STUN is read from an unknown place. DTLS is read only from places that passed a check with the password |
| Making this server flood someone | Each address gets at most one check every 50 ms until it answers, over all ways out of this machine and all its ports, for 30 s. A check is under 170 bytes. Loopback and link-local addresses are refused. An answer can name 32 places, so whoever holds a link can still have small STUN requests sent to 32 addresses, also ones inside the owner's network. Answers to them are never shown to anyone |
| Going on sending to someone who has gone | Sending stops 30 s after the last answered check |
| Many small questions in one packet | One heartbeat is answered for each |
| Endless fragments, gaps or half messages | See the limits |
| Lies in acknowledgements | Any about data that was never sent are dropped whole |
| Guessing secrets by timing | Hashes, passwords and cookies are compared with `std.crypto`'s constant-time functions |

A fault in Blood code that is not caught here ends the process (a bad index, a number out of range). That is why each gift is sent by a process of its own: see `server/gift_children.blood`.

## Limits

| What | Most |
| --- | --- |
| Datagram read | 2048 bytes |
| Handshake message, and how many at once | 8192 bytes, 4 |
| Repeated flights | 20 |
| Local addresses, relays, channels of a relay | 32, 16, 48 |
| Places in an answer, pairs, callers before the answer | 32, 256, 16 |
| Message from the peer | 1024 bytes |
| Pieces held out of order | 64 of at most 1024 bytes |
| Waiting to be sent or acknowledged | 512 KiB, 512 pieces |
| Failed resends in a row | 10 |
| Time to open the channel | 45 s after the answer |

## Keys

One seed of 32 bytes from the system makes every secret of a connection (`dice.blood`). The certificate and its key are new each time. Keys are overwritten when a connection ends. This is best effort: Blood may leave copies in registers and on the stack, and the seed for a gift's own keys also exists in the server's records when gifts are kept.

## Not covered

- P-256, ECDSA and certificates come from Blood's `pkg/tls`, because `std.crypto` has none. Neither has been audited, and this package has not been either.
- The signed offer names the archive's size and hash in the clear, as the Rust server's does and the phone apps expect. The broker sees both, and can test guesses about the archive's first bytes.
- The addresses of this machine are in the offer, as in every WebRTC offer. The broker and the recipient learn them.
- How much is sent, and when, can be seen by anyone on the way.
- IPv6, TCP, TLS relays and `.local` names. The Rust sender resolves `.local` names; here such a peer has to reach this server first.
