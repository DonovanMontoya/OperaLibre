# Trade-offs, weak spots and gaps in the Blood port

Kept up to date with every part that is ported. When something here is fixed, move it to "Settled" with
the evidence. "Rust" is the server in `apps/server`.

## Speed and size

`compare_speed.py`, 1,500 books (about 3,500 files), optimised Rust build with everything on `main` at `7ec04c95`, a laptop with
16 GB and other work going on, 2026-12-27, median of three runs. The scans and starts: both servers in turns, five rounds. Rows with a
note of their own are older.
One client on the same machine; differences under about 20% are noise.

| | Rust | Blood | Better |
|---|---|---|---|
| First start and scan, files of a few seconds | 0.48 s | 0.51 s | even |
| The same, 60 M4B of ten hours and 600 MP3 of 15 minutes, with covers | 2.5 s | 1.9 s | Blood; Rust took 17.7 s before #769 |
| The same, 120 books with covers of 1,400 pixels | 13.8 s | 7.2 s | Blood |
| The same, 1,500 books in one folder with a Libation record each | 0.89 s | 0.45 s | Blood |
| Later start, the four libraries in that order | 0.40, 0.30, 0.27, 0.87 s | 0.24, 0.14, 0.23, 0.29 s | Blood |
| Rescan, nothing changed, the same | 0.41, 0.27, 0.12, 0.80 s | 0.22, 0.07, 0.07, 0.27 s | Blood |
| Memory after the scan | 53 MB | 57 MB | Rust, slightly |
| Memory after heavy use | 109 MB | 106 MB | even; 107 to 129 and 104 to 122 MB |
| Health check | 0.23 ms | 0.23 ms | even |
| One book | 0.62 ms | 0.52 ms | about even |
| Whole listing | 35 ms | 30 ms | about even |
| Whole listing, packed, asked again | 95 ms, 385 KB | 0.6 ms, 386 KB | Blood |
| Unchanged listing (304) | 0.31 ms | 0.23 ms | about even |
| Save a place (100 books, 24 rounds of 250 in turns, 2026-12-26) | 0.67 ms | 0.53 ms | Blood, in 24 of 24 rounds |
| Rescan on a Windows PC, 3,000 small files | 0.41 s | 0.23 s | Blood |
| Small track request on a Windows PC | 0.71 ms | 0.58 ms | Blood |
| Loudness of 3,000 new short tracks on a Windows PC, both servers at work | 66 s | 90 s | Rust; each `ffmpeg` gets a console of its own there, which is likely why |
| Stats page | 0.80 ms | 0.58 ms | Blood |
| Small requests, 32 at once | 3,600/s | 4,200/s | Blood, slightly; 4,800 and 5,700 the day before, with less going on |
| Listing, 8 at once | 4.3 ms | 4.6 ms | even, see below |
| Restore a backup with 22,680 days of listening over as many, on Linux and on Windows | 0.2 s | 0.4 to 0.5 s | Rust, see below |
| Stream 400 MB | 0.17 s | 0.16 s | even |
| Move a library of 500 MB, in use (one run) | 5.4 s | 2.6 s | Blood |
| The same, not in use (median of 12) | 1.7 s | 1.6 s | even; single runs vary from 0.7 to 3 s |
| Program | 33 MB | 18 MB, 2 MB of it rustls | Blood |
| What a container does before the server starts (`verify_container.py`) | 9.2 ms, a shell script | 1.8 ms | Blood |
| The image, unpacked, nearly all of it Debian and ffmpeg | 826 MB (0.5.9) | 790 MB | Blood, slightly |
| From `docker run` to ready, empty folders (median of 10); started again | 0.39 s; 0.42 s | 0.49 s; 0.40 s | Rust, slightly, the first time only |
| Threads woken a second, nobody there (`verify_idle.py`, one minute) | 0.7 | 6.9 | Rust |
| The same, one listener | 9.6 | 17.8 | Rust |
| Processor, nobody there; one listener | 0.02 %; 0.13 % | 0.03 %; 0.23 % | Rust, slightly |

Until #764 Rust answered most of "Listing, 8 at once" with 429, so its 1.6 ms from then were no fair comparison.

About 70 % of a restore is bsqlite deleting and writing rows: 5 µs for each row deleted and 6 for each written, where SQLite needs
less than 0.1 and 1. Preparing the statement once, dropping the table and writing over the rows were tried on 2026-12-26; the best of them
gained an eighth. Leaving out rows that did not change would, but a restore should not depend on what was there.

## Trade-offs made on purpose

- **Gifts are sent over a WebRTC written here (`rtc/`).** It was reviewed once by someone who did not write it, and
  what they found is fixed; the P-256 and certificate code it takes from Blood has had no review. Each gift is sent by a process of its own, so a fault ends one gift and not the
  server. `rtc/THREATS.md` says what it is meant to withstand.
- **One cipher suite and P-256 certificates only** for gifts. Rust takes more. `.local` addresses are not looked up, as in
  Rust.
- **A gift's broker has to be the owner's own.** The page a link opens comes from it, so a changed broker could get at the
  key in the link. Rust's design is the same.
- **The broker is asked every half second,** in Rust every quarter. When it cannot be reached, sending goes on for up to 5
  seconds; a refusal stops it at once.
- **When the request handler crashes, gifts being sent stop.** They go on by themselves only if the owner keeps gifts and
  has automatic recovery on.
- **A gift broker must be a plain ASCII name or an IPv4 address and an IPv4 network.** Rust also takes IPv6 and
  international names. The gift itself is encrypted by Blood's own cryptography, which nobody has audited.
- **A Blood server only takes packages listed as `server-blood`.** The release
  scripts make such packages (`package_release.mjs --kind blood`) and refuse one listed as `server`, which a Rust
  server would install. No release has one yet, and the release workflow does not build one. See `UPDATES.md`.
- **After a change of servers each makes its covers anew,** once. Their PNGs differ in their bytes, and a loose picture is
  only known as a copy of the cover by the bytes of the PNG made of it.
- **Updates are fetched without the proxy settings Rust honours.**
- **Streams still playing are cut about 2 seconds after an update begins.** Rust gives them up to 30.
- **A read-along sync that is running starts its current chapter again after an update.**
- **Requests cross between two processes.** Blood cannot catch a trap, so request code runs apart from the
  connections. A crash costs one request, not the server: reads go again, uploads still arriving go on, and other changes
  under way at that moment answer 500. Small requests now go straight from the
  connection loop to the handler, so the price is no longer measurable.
- **A handler crash clears failed sign-in counts and the job list.** Both live in its memory.
- **A crash leaves no core dump.** The server turns them off, since they hold its memory and delay the restart. The log
  has where it crashed.
- **Freed memory goes back to the system every 20 seconds.** Without that, 32 worker threads kept 2.2 GB.
- **gzip only, and text files over 4 MB are sent as they are.** Rust also offers Brotli and zstd. Packed listings are kept, so they are packed better than other
  answers.
- **Two listings are built at a time; more wait their turn,** up to 30 seconds, and then get 503. A turn is over
  as soon as the listing is made (28 ms for 1,500 books), so nobody waits for another's slow download. Rust keeps a turn until the last
  byte is sent; since #764 more wait there for up to 3 seconds, at most 4 for one account, and then get 429. Each one that waits here
  holds a handler thread.
- **Sign-ins are remembered until something is written.** A change another program makes to the database is only
  noticed after the server's own next write.
- **The scan's crash note is not synced to disk.** It survives a crash, not a power cut. A power cut only
  means a file is parsed again.
- **Tokens are changed by comparing and swapping one document,** because bsqlite has no `json_each`.
- **PDFs are sized by estimate,** and ones packed with LZW or ASCII85 count as unreadable.
- **One worker does all Libation work, in the order asked.** Rust starts a task per job and they queue for one
  lock. The order is clearer here; nothing runs at the same time either way.
- **Audible sign-in uses a small terminal module written here** (`server/terminal.blood`) on Linux. Blood's own terminal
  package holds C code, which its compiler refuses to build with a Clang installed in a home folder. macOS and Windows use
  that package. On Windows the screen is 8,000 wide, since Windows breaks long addresses itself, and its colour codes are taken out.
- **What differs between systems is in one file** (`server/system.blood`), with the nearest thing each has:
  - *Windows: no other program can read the database while the server runs.* Blood's SQLite cannot share its log there, so it
    keeps the file to itself. Rust lets others in. `--export-json` works only with the server stopped.
  - *Windows: the two processes talk over a port of this machine*, since Blood has no local sockets there. Whoever connects
    has to know 32 random bytes from a file in the user's own folder for temporary files.
  - *Windows: a new web app is put in place in two steps*, so a page asked for in between can be missing. Linux and macOS
    swap the folders in one. Rust does it in two everywhere.
  - *Windows: files that make up one answer are removed when it has been sent*, not before, so a server that is killed
    leaves them until the next start.
  - *Windows has no time zone files*, so nightly times go by a table of what each zone does from now on
    (`core/zone_rules.blood`). It is wrong in Ramadan for Gaza and Hebron, and new rules need a new build.
  - *Windows: only `.exe` programs are started.* An aligner that npm installed is a `.cmd` file; its script is read out of
    that and started with Node.js. Any other `.cmd` or `.bat` named in the settings does not work. Rust can run them, but
    finds npm's file for other systems first, which it cannot start.
  - *macOS: a move of the library is copied through this program*, not by the system.
- **Outside services are reached over rustls, as in Rust** (`shield/`): Libro.fm, OpenAI, the model for notes, Cloudflare, the
  gift broker and updates. It is the only part of this server that is not Blood, since Blood's own TLS has not been audited and
  passwords travel over it. It has the same versions, provider and key exchange as the Rust server, so TLS 1.2 works too, and
  a build now needs Rust once (`shield/build.sh`). Two differences: the system's list of authorities is used when there is
  one, and Mozilla's only when there is none, where Rust always uses Mozilla's; and connections are IPv4 only. Neither looks
  whether a certificate was revoked. `verify_https.py` and `verify_names.py` test it.
- **Downloads from Libro.fm say `User-Agent: blood`.** Blood's client always sends one. Rust sends none there.
- **A queued Libro.fm import reads the account again when its turn comes.** Disconnecting first stops it; Rust
  goes on with the sign-in it had.
- **At most three Libro.fm imports download at once** on the whole server, or fewer if the owner allows fewer.
- **Background work that crashes three times in a row rests for ten minutes** (`server/rest.blood`). It covers the
  watched folder, loudness, Libation jobs and granting access. Other background work is not covered: it either
  starts only when someone asks, or is very small.
- **Background work that was under way in a crash waits a second before it goes on.** Without that it could crash the new
  handler too before the requests that waited for it had their answer: a page asked for was then lost, three times in one test.
- **Background work is woken by a bell** (`server/bell.blood`) that every change to jobs, books and settings rings. A change
  that forgot to ring would be seen up to 30 seconds late. In tests it would never be, so that they find it. It takes two
  threads more than before.
- **Read-along maps are kept in memory ready to send.** The last two maps opened stay written out sentence by
  sentence. Later chapters come faster than from Rust; the first one is slower and it takes about twice the memory.
- **A known address with the wrong method answers 404,** not 405 as Rust does. No client is known to depend on it.
- **Read-along maps are made by the same add-on as Rust uses** (a Node program with speech models), run from outside
  like ffmpeg. Only the server around it is in Blood.
- **Saved syncs do not carry over between the two servers' checkpoints.** The queue and schedules do. Rust ties a
  checkpoint to its own source code; here `RUN_REVISION` in `server/runner.blood` must be raised by hand.
- **A checkpoint trusts a file's size, times and place on disk** instead of reading every audio file again, which
  is faster on long books. Copying a library to another disk in the middle of a sync starts that book over.
- **A crash in any request restarts a running sync at its current chapter.** Finished chapters are kept. A sync
  that is running at three crashes in a row is given up, so that the queue goes on.
- **OpenAI is sent up to seven pieces at once,** then waits for all of them. Rust keeps a steady seven under way.
  A pause waits for requests that are under way; Rust drops them.
- **Time zones are read from `/usr/share/zoneinfo`.** Rust carries its own copy. Without that folder a nightly sweep
  cannot be set.
- **Moving the library ends with a new request handler.** Connections and files being streamed go on, but what lives
  only in the handler's memory starts empty: finished jobs, failed sign-ins, an Audible sign-in under way. Rust
  swaps the folder inside the running process.
- **While the library moves, uploads and other changes to it get "A library move is in progress".** Rust lets them
  wait until the move is over, which can be hours.
- **A model for chapter notes is reached over plain HTTP when the owner gives such an address,** as in Rust, since
  models at home seldom have a certificate.
- **Only the places of a map's sentences are held in memory;** each chapter is read from the file. Later chapters take
  about 1 ms longer than when everything was held, and still less than in Rust.
- **A whole map's tag is SHA-256, Rust's is SHA-1,** so a client that switches servers fetches it once more.
- **An uploaded book needs its size twice on macOS and Windows** while it is unpacked. On Linux the space of what was read
  is given back at once, so once is enough, as in Rust.
- **Books whose name is not UTF-8, or more than 64 folders deep, are not shown.** The log says so. Rust shows them.
- **Answers over 1 MB that wait in memory for slow readers may take 64 MB in each of the four loops.** More get 503, and
  one that nobody reads for a minute is dropped. Pages of e-books seldom count: they go out from the book's own file.
- **Two e-book pages at a time in each loop,** eight in all; more wait. Rust also allows eight, and four for one account.
- **A crash of the request handler loses the sittings under way,** up to 15 minutes of each listener's history. The place and
  the day's total are kept. In Rust only the end of the whole server does that.
- **After a crash a finish is taken for the one already noted** when the same listener finished the same book within a day.
- **A server that crashes ten times in a row while it reads the library starts without it,** so that it can be set right from
  the settings or a backup. A rescan tries again.
- **What must outlive a power cut is synced to the disk,** as in Rust, but a power cut can still take the last changes to the
  database in both (`synchronous=NORMAL`).
- **ffmpeg does the audio work,** as it does for Rust. There is no MP3 or AAC decoder in Blood.
- **A container's `PUID` and `PGID` have to be numbers,** as `docs/docker.md` says. The script takes the name of a user in the
  image as well. When the library is a link, Blood looks at the folder behind it before it gives that away; the script looks at
  the link and gives away the folder.
- **The image is compiled on Ubuntu 24.04 and runs on Debian 13.** Blood 0.0.19 refuses Debian 13's C headers, because some of
  them are links that lead out of their folder. rustls is compiled on Debian 12, whose C library is older than both.
- **The web program is always built without `BLOOD_CPU`.** With `generic`, which the server needs, LLVM crashes on it.

## Where Rust is still better

- **Keys and archives nobody makes:** signing keys outside the group that every key maker draws from are refused; Rust
  accepts them. So are ZIPs that list more than 262,144 files, which was not compared with Rust.

| What | Can Blood match it? |
|---|---|
| A fault in background work ends only that work, with nothing else interrupted | Partly. Blood's handler restarts up to three times, then that work is paused. Other requests survive a restart (`verify_crash.py`), so moving it to a process of its own would gain little |
| Sleeps while nobody is there | Almost: 7 threads woken a second, in Rust fewer than one. Blood's wait for a connection comes back after a second at the latest, and four loops and the process above them each have one. No setting changes that, so it would need a wait of our own |

## Where Blood is better

- **Saving a place while another program has the database locked** waits up to 5 seconds and goes through, and reads go on
  meanwhile. Rust answers 500 at once.
- **Downloading a book needs no second copy.** The ZIP is sent from the book's own files, so it needs no free space, starts
  as soon as each file has been read once for its checksum, and can go on where it was cut off. Rust writes the whole
  archive to disk first, refuses when there is no room, and always starts anew. Memory stays at 38 MB for all three
  processes over 25 downloads of 90 MB.
- **Exporting a book as an EPUB with its narration (384 MB of audio):** 0.44 s, in Rust 0.94 s, and 21 MB on the disk
  meanwhile instead of 405, because the audio is sent from the library. Tracks that have to be converted are still
  written to disk first.
- **Sending a gift of 419 MB:** 62 to 67 MB/s with 6 s of processor time and 3 MB of memory; a small sender on the library
  Rust uses takes 51 to 62 MB/s, 12 s and 10 MB.
- **What can be given of a book of 40 tracks:** 1.5 ms, in Rust 2.4 ms.
- **Updating the web app or the add-on:** the old and the new folder trade places in one step, so no page finds its
  files missing. The old one is moved, not copied. Removing the add-on takes 0.05 s, in Rust 1.2 s.
- **Installing the read-along add-on (200 MB):** 1.6 s, in Rust 2.0 s, one run on a busy machine. Unpacked files go to
  the disk while the next ones are unpacked.
- **An updater that gives up at once does not take the server down.** Rust stops anyway.
- **Too little room on the disk is reported before a download,** and what a failed one left is removed.
- **Matching a book to its narration:** 57,000 words take 0.17 to 0.18 s, in Rust 1.0 to 1.1 s. (Measured before the merge, against optimised Rust.)
- **Large sync maps (22 MB):** the first chapter takes 46 to 97 ms, in Rust 112 to 138; the whole map unpacked 15 to
  19 ms, in Rust 46 to 55; packed 107 to 138 ms, in Rust 818 to 1,077. Without words both take about 50 ms.
- **Going back to an older version (`--export-json`):** all ten files are written before any old one is replaced. Rust
  replaces them one by one. Both write the same files, and each starts from the other's (`verify_legacy.py`).
- **Changing servers loses nothing.** `script/test_release_upgrade.py` passes with real packages in all 24 scenarios:
  Blood to Blood, Rust to Blood and Blood to Rust, each also going back, with failed starts, with and without the web
  app. Places, settings, clips, edits, accounts and files are kept.
- Starts on an IPv6 `host`. Rust stops with "invalid socket address syntax", so with such a `host` an owner cannot change back to it: its
  trial start fails and this server returns. (Read in the code, not tried.)
- A listing that was rebuilt but came out the same still answers 304. Rust sends it again.
- Tells caches that packed and plain answers differ (`Vary: Accept-Encoding`). Rust does not.
- Reads some damaged MP4 files that Rust rejects.
- Converted MP4 files are synced to disk before they replace the original. Rust's are not.
- While a long Audible download runs, readers still get their last purchase list after 3 seconds. Rust keeps them
  waiting until the download ends or the request times out.
- A Libation run left behind by a crash is found and ended at the next start. Rust leaves it running.
- An archive from Libro.fm is unpacked in steps: 700 MB out of a 696 KB archive took 51 to 56 MB of memory in all. (Rust
  also writes in steps; it was not measured.)
- A book as a read-along EPUB: 0.45 s against 0.73 s with 384 MB of audio, and a third of the added memory. One chapter
  with about 3,000 elements inside one another ends the whole Rust server; here it is answered or refused at once.
- The same EPUB has the right characters. Rust has 444 HTML names wrong (`&oelig;` vanishes, `&Omega;` becomes `:`),
  damages pages that start with a byte order mark and a document type, and refuses EPUBs packed by the `zip` program.
- **Long e-book pages travel packed**, as they lie in the EPUB: an 11 MB page as 1.1 MB. Rust unpacks them first.
- A crash while reading a file is remembered, and the file is skipped after two, or after three when it was the picture in it: several
  pictures are read at once until the first crash.
- With a 22 MB map: later chapters 2 to 3 ms (Rust 6), its index 0.7 ms (12), without word times 23 ms (44),
  packed 141 ms (789, though Rust's is 13% smaller), graded after 0.95 s (1.48).
- A map is checked in pieces during a scan and only its few details are kept. (Rust does the same.) One that
  crashes the reader twice is left alone.

- Refuses a library move at once when the new disk has too little room. Rust finds out while copying.
- Map making starts the next window's recognition while the current one is aligned, as Rust does, and never reads
  whole audio files just to recognise a book after a pause.

## Not tested well

- **Sending gifts on Windows** was never tried, so they cannot be turned on there, as in Rust.
- **Sending gifts:** tested with webrtc-rs and Chromium through a lossy network, a relay and hostile peers. No real phone,
  home router, public relay or gift over 1.2 GB was tried.
- **Gifts:** no real broker and no real Cloudflare account was used. The preview and the offer were checked against values
  made in Python, not against Rust's own.
- **Updates:** nothing has been fetched from the real github.com. Rollback was tested with stand-in programs, not with
  a Blood build that changes the database. A power cut, a full disk and the real add-on package are untested. Network and archive failures are compared with Rust by status code only.
- **The image** was tried on 64-bit Intel and AMD only, for minutes, on Linux. Its first program also runs on ARM, but an
  image for ARM has never been put together, and none was ever published.
- **Checks that depend on luck.** Three were found on 2026-12-26 after they failed on GitHub with nothing wrong in the server: a
  case for a finished book that was only finished when a random place was near the end, made-up faults that seldom closed an
  import cycle, and a number that other programs on the computer change. Each now makes its case on purpose. There may be more:
  a check is only as good as the cases it draws.
- **Real clients.** The web app was used by hand once, early on. The Android app in Blood signs in, downloads a book and
  plays it with this server, in an emulator (`apps/android-blood`, `real.py`). No real phone, and no Audiobookshelf or
  OPDS app, has talked to it. Packet streams are only checked by script.
- **Real libraries.** All test audio is made by ffmpeg or damaged on purpose. `verify_library.py` and the
  speed test use small files; nothing larger than 400 MB, and no library above 1,500 books.
- **Time.** The longest run is 70 minutes (2026-12-24): both servers side by side, 400 books, six listeners at once, a
  scan and a backup every two minutes, 234,000 requests each. Blood answered all of them and stayed between 42 and 56 MB
  with no more files or threads open at the end than at the start; Rust went from 90 to 292 MB. A run of days is missing.
- **Speed in the normal checks.** `verify_all.sh` runs `verify_idle.py` but not `compare_speed.py`, and small test libraries
  hid a scan that took 33 seconds until 2026-12-22.
- **Two things at once.** Uploads, edits, scans, restores and conversions are mostly tested one at a time.
- **No memory left:** a sign-in gets 500 then, and the server goes on. When a whole Windows PC had none left, the process with the
  connections ended too and was started again; nothing was lost. Rust answers a right password with "Invalid username or password" then.
- **A hung handler** (alive but stuck) is not noticed or restarted, and not tested.
- **A power cut or a read-only disk** is not tested, only that files are synced before they take their place. A full disk is, on
  Linux (`verify_storage.py`).
- **A folder swapped for a link during a scan on Windows** can leave some of a book's tracks out until the next scan, which has
  them all again. It happened in 1 of 273 swaps on a PC. Elsewhere such a scan fails and the old list stays.
- **Weak in both servers:** a track that another program holds without sharing makes a whole scan fail on Windows. Books in
  folders named `$RECYCLE.BIN`, `System Volume Information` or `@eaDir` are taken but never shown. A restore writes the
  database and then the list of the library's ids, so a crash between the two leaves them apart. After a clock that ran
  ahead, places from apps that do not say what they saw last are refused until it is that time.
- **Measuring loudness two at a time** only happens with 8 or more cores; the single path has no test here.
- **Security.** Blood's cryptography has not been audited. Sign-in and access rights were attacked once by someone who did
  not write them (2026-12-24): nine weaknesses, five of them serious, all fixed and kept as tests (`verify_safety.py`).
  Files, archives, restores and updates were attacked the same way on that day: 14 weaknesses, eight of them serious, all
  fixed and kept as tests (`verify_hostile.py`), after a million damaged files that found nothing more. Then what crashes, a
  full disk and other programs do to the stored data: 11 weaknesses, four of them serious, kept in `verify_storage.py`. How
  names and paths are treated on Windows was attacked on a real PC (2026-12-24): five weaknesses that Rust does not have, one
  of them serious, all fixed. The attacks were repeated on the fixed version: 150 other spellings of the same folders were
  all refused, where Rust let 67 through. Not attacked: macOS, real Libation and made-up answers from outside services. Keep
  it off the internet.
- **Other systems.** This is used on Linux on x86-64. For Windows, macOS and Linux on ARM,
  `.github/workflows/blood-server.yml` builds it and runs the comparisons with Rust that need nothing else (`elsewhere.py`).
  On 2026-12-25 all 30 or so groups passed on all four: Windows, both kinds of Mac and Linux on ARM. On Linux on ARM gifts
  were sent and servers updated and changed as well, since the encryption of gifts is Blood's own and other code there. On a
  real Windows PC what touches files, crashes and speed was run. Not run on Windows or a Mac: sending gifts and updates.
  Nobody has used it on any of them.
- **Changing servers in Administration** is tested on Linux only, with the real servers and updater but a made-up release
  (`verify_switch.py`, 73 checks, and `verify_switch_service.py` as a systemd service): six changes with use on both sides,
  and packages that do not start. On a real Windows PC the servers were changed by hand, there and back twice on the same
  data: the sign-in, the ids and the places stayed. Packages can be made and listed for every system since 2026-12-24. Not
  tried: the change through Administration on Windows or a Mac, a large real library, a gift on its way, Libation or a sync
  job under way, the one-line installer over a Blood installation, and any release that really has both. Nobody can use it
  before such a release exists.
- **After a change that failed** the server, its web app and the version are the old ones again, but the small programs that
  start and stop it stay those of the failed package. Every update in OperaLibre does that, with either server.
- **Changing servers on Windows.** Both now store the paths of imported Libro.fm downloads alike, and take a companion
  file's id from the path as Windows writes it. The groups that check this pass there. If `library_root` is written with `/`, or
  begins with `\\?\` after a move, those ids can still differ from Rust's, and a phone fetches its e-books again.
- **Libation** is only tested against a made-up one (`fake_libation.py`). No real Audible account, sign-in page
  or download has been tried, and the 100 and 1,000 download limits and the 10 minute sign-in limit are not
  reached in tests.
- **Libro.fm** is only tested against a made-up one, over plain HTTP and with a Rust copy patched to use it. No real
  account has signed in and no real purchase was downloaded. The encryption is tested apart from it, by
  `verify_https.py`, and against libro.fm's front page. The 20 second and one hour time limits, 200 pages and
  20,000 books are not reached.
- **The watched folder** waits 3 seconds in tests instead of 60. Network drives were not tried.
- **Read-along maps** in tests are made up (`verify_sync.py`), with silent audio. No map from a real book was used,
  no app has read along with this server, and each map is small except in one speed test run by hand.
- **Making read-along maps** is tested against stand-ins (`fake_aligner.py`), never with the real add-on, real speech
  or a graphics card. Time limits (two hours, ten minutes) are not reached. OpenAI is a stand-in too.
- **Read-along matching** (`readalong/`) equals Rust's over 6,000 made-up cases, but never saw real speech.
- **A map that is a bare JSON list** is taken for a map by Rust's scan and refused here. Neither can be read along.
- **Chapter notes** are tested against a made-up model, over plain HTTP. No real model has written any here, and the
  prompts are only checked to be the same as Rust's.
- **Read-along EPUBs** over 4 GB, in KOReader itself, or with a client that stalls halfway.
- **Moving the library** was tried with half a gigabyte, on one disk. A disk that fills up, disappears or lies about
  what it wrote was not.
- **bsqlite** against another program that writes, beyond start-up and saving places (`verify_kept.py`).
- **A port that a server just stopped still holds** is now tried for three seconds. Before, a start right after a stop
  could fail (seen once in `verify_updates.py`). Written after the last test run, not tested yet.
- **Link-time optimisation** (`--lto full`) made the server larger and not measurably faster. The runs were too noisy to
  rule out a small gain.
- **A map overwritten in place while it is being read** answers 500. No test does that.

The web, phone and Mac apps, the launcher and the read-along add-on each have a list of their own.

### The programs beside the server

What is better, worse and not tested about them is in their own files: `installer/README.md`, `follow/README.md` and
`streaming/README.md`. The gaps that matter most:

- The installer never ran on a Mac, and never with a real release.
- The follow-along tools were compared on one real book, not on the private library, and never as a weekly service.
- The streaming benchmark never built its app with the real Xcode.

## Settled

| Found | What it was | Fixed |
|---|---|---|
| 2026-12-27 | **Every start made every cover again:** each picture inside a book was decoded and packed as PNG only to learn its tag. 120 books with pictures of 1,400 pixels took 18 s. Rust had the same until #769 | What each picture became is remembered in `covers/normalized.json`, by the picture's own bytes; the file is checked before it is used again. New ones are made four at a time. `verify_pictures.py` |
| 2026-12-27 | **Loose books read each other's Libation records:** each of them read and parsed the records of all before it. With 300 such books a start took 4.7 s, with 1,500 it was not done after three minutes. Rust had the same until #767 | The records of such a folder are read once, with an index by ASIN and file name. Up to 16 MB of their text is kept, `verify_libation.py` |
| 2026-12-27 | A place could be refused with "database is locked" when another program had the database nearly all the time, as on a slow disk: it lets go for a moment only, and this server looked every 5 ms. Found on a busy computer | It looks every millisecond, for 5 seconds as before, `verify_kept.py` |
| 2026-12-27 | Ctrl-C while the installer unpacked could leave its hidden folder behind in the installation. The files went while others were still being written. The old version stayed whole | Unpacking stops when its folder is gone, the clearing is repeated until nothing is left, and nothing is moved into place once the end has begun, `verify_install.py` |
| 2026-12-27 | The cover of a book that was removed stayed in the data folder for good | It goes with the scan that finds the book gone, as in Rust |
| 2026-12-27 | To measure the loudness late in a long MP3, `ffmpeg` read the file from its beginning. Rust did the same until #773 | It goes there directly, and looks again in the exact place when it hears nothing, `verify_audio.py` |
| 2026-12-26 | The programs for Windows needed Microsoft's Visual C++ runtime, which a new Windows does not have. Every machine they were tried on had it, so no test noticed. It was found on the read-along add-on | They hold what they need of it, and `script/ci/link_blood.py` makes no program that asks for it |
| 2026-12-26 | **A book in two works, as a restored backup can have it, was finished in the list and not on its own page.** One book asked for alone looked only at the first of them | Every work with the book counts, `verify_backup.py` |
| 2026-12-26 | `HEAD /api/users` got 404. It was the only one of 148 addresses, with six methods each, that Rust has and Blood lacked | Answered. `verify_routes.py` asks both servers for every address the Rust source names |
| 2026-12-26 | Lists for Audiobookshelf apps and assistants also read the places, volumes and ratings of everybody who shares, and showed none of it. Rust did the same until #757 and #760 | Only the listener's own places are read |
| 2026-12-25 | **The limit on archives counted only their making.** Once an archive was being sent the next one could begin, also through the players' `/abs` addresses | The process that sends counts them, until the last byte or until the client is gone, `verify_files.py` |
| 2026-12-25 | **A purchase could be lost when the library was moved right after it,** because the wait for it and the stop of all jobs came in the wrong order. So could a listener's last place, and a file of somebody's own that was called like our unfinished copy | Purchases and places that were accepted are finished first, and only a copy that is ours by its number on the disk is removed, `verify_libro.py`, `verify_storage.py` |
| 2026-12-25 | A database of a newer version was changed before it was refused: its journal, and tables it did not have. A table `opened` that belonged to somebody else was removed | The version is read first, and the table for the trial write has a name nobody has, `verify_legacy.py` |
| 2026-12-25 | `--export` could write over old files that were never brought in, their only copy | Refused, `verify_legacy.py` |
| 2026-12-25 | The very first form of the book index, without a version, was refused | It is read, and the original stays beside it as `.pre-v1`, `verify_storage.py` |
| 2026-12-25 | **A sync queue that could not be read because of the disk was taken for an empty one** | The server does not start and says why. A damaged one is kept, as before, `verify_storage.py` |
| 2026-12-25 | When an account could not be deleted, its Libro.fm sign-in was gone all the same | It is put aside and comes back, also after a crash in between, `verify_storage.py` |
| 2026-12-25 | An Audible download whose end could not be written down for want of room was forgotten, and one that could not be written down at its start ran all the same | Tried again every second until it is saved, and not started, `verify_libation.py` |
| 2026-12-25 | An upload that arrived whole but was refused then, after a sign-out, left its file behind | Removed, `verify_files.py` |
| 2026-12-25 | **The web app in Blood stayed an empty page on both servers.** Their rules for the browser allow neither a script inside the page nor WebAssembly. The web app's tests had a made-up server without such rules | The script is a file, and both servers allow WebAssembly for a page that has it, `verify_accounts.py` and `verify_served.mjs` in `apps/web-blood` |
| 2026-12-25 | Changing servers was offered when the release had no package to come back with. An update could begin during a move of the library, and a ZIP was taken whose last part never ended | None of it any more, `verify_updates.py`, `verify_switch.py` |
| 2026-12-25 | **The server was never quiet.** With nobody there it woke threads 407 times a second and used 2.2 % of a processor, day and night: about twenty loops looked for work every 50 to 200 ms. Rust sleeps. No comparison of speed or answers shows such a thing | They sleep until something happens: 7 times a second and 0.03 %. A finished download's follow-up now also starts at once. `verify_idle.py` measures it and is part of `verify_all.sh` |
| 2026-12-24 | **A server that was ended in the first moments of its life could never start again.** It left a journal beside an empty database, or beside the one an older version's data was being moved into, and bsqlite refuses to go on with that. SQLite, and so Rust, throws it away. It happened in one of several runs of a test that ends the import at eight moments | So does this server now. `verify_storage.py` leaves such a journal, and ends 24 first starts at different moments |
| 2026-12-25 | **A server that was stopped during a sync could keep a chapter as failed.** Stopped at once with its programs, as the launcher does it on Windows, the speech program may end a moment earlier, and the server still wrote down that the chapter could not be aligned. The finished map then missed that chapter. GitHub's Windows run showed it once | A failure is only believed a second later, when a server that is being stopped is gone. `verify_make.py` ends the programs just before the server. The same goes for a Libation download |
| 2026-12-25 | A server that was killed while it wrote a file left the half of it beside the data for good. A Mac at GitHub showed it | Halves of processes that are gone are swept at the next start, `verify_storage.py` |
| 2026-12-25 | **The server and the launcher did not start on older processors:** x86-64 without AVX2, which many small home servers have (Celeron, Atom), and ARM such as the Raspberry Pi 4. Blood builds for newer ones unless told otherwise. Nobody had tried, and Rust runs there | They are built with `BLOOD_CPU=generic`. Two rounds of `compare_speed.py` show no difference, and in a virtual machine without AVX, three rounds, it stands to Rust as it does here. The old build ends with "Illegal instruction" on an emulated Nehalem, the new one serves; GitHub starts the ARM one on an emulated Cortex-A72 |
| 2026-12-25 | **A long address for the Audible sign-in could be cut off,** on every system. Libation prints in blocks of 256 letters, and the address was taken as soon as its beginning was there. Rust does the same and still gives 256 of 1,472 letters when the pieces come apart | The last word counts only when something follows it, or when nothing has come for 2 seconds, `verify_libation.py`. On a real PC under load 104 of 104 long addresses came whole, 69 before |
| 2026-12-25 | On Windows an Audible sign-in could end with "did not provide an Audible sign-in URL in time", three times in one of four runs at GitHub. A console there does not pass on what a program prints but says how its screen changes. Its commands were left out, also those that go to the next line, and then the address stuck to the words before it. A real PC showed it: in 569 of 2,880 recordings, and under load the old build failed in 34 of 208 sign-ins, this one in none of 208 | What is sent is put on a small screen (`core/screen.blood`), which is then read line by line. Nine ways to get to the next line are tested, and every place where the text may be cut |
| 2026-12-25 | A rescan read one file at a time, so on Windows it took longer than Rust's, with less work | Files that have not changed are read by four at once. A file that begins to crash the server is still found: after a crash all are read one by one again, with a note of each, `verify_crash.py` |
| 2026-12-25 | Reading a file's tags took some 20 to 40 small reads, 256 KB of every MP3, and the whole index of an M4B, 6 MB for a book of ten hours. All of it again at each scan. Test files of a few seconds did not show it | What is near is read together, and of an index only what is needed: for 60 long M4B and 600 MP3 files 2,968 reads and 393 MB instead of 12,624 and 899. What is left are the covers in MP3 files. Rust reads 665 MB and takes 13 s for these, Blood 0.7. 9,019 whole and damaged files give the same answers as before |
| 2026-12-25 | Each track request opened its file and the library's folder several times to see that no link is on the way, on Windows five times in all | The file is opened the way the scan found it, which tells the same at once |
| 2026-12-25 | A gift's files were opened after their folder had been looked at, so a link put in its place in between would have been followed | They are opened as all others are, with no link possible on the way |
| 2026-12-24 | **On Windows a library that is a whole drive (`D:\`) did not work.** Books on it could never be given away, no book could be deleted, and a loose file took no cover. Since the last rewrite of the check that keeps links out, every track got 404 or the scan 500 as well. The top of a drive is the one folder whose name ends in the mark that is put before the next name, and it was put there twice | One function puts a name after a folder. `verify_hostile.py` uses a drive's letter for a folder on every PC, a drive in Wine, and a small disk of its own on GitHub |
| 2026-12-24 | On Windows a folder made by another system whose name ends in a dot or a space made the whole scan fail, if there was one of that name without it | It is left out, which is said in the log. Rust shows it |
| 2026-12-24 | The check that keeps files outside the library from being opened, on Windows by looking at every folder of the path twice, made a rescan of 3,000 unchanged tracks take 2.9 s there and not 0.7 | Windows is asked where the opened file lies, one call for each. On the PC a rescan of those 3,000 took 1.17 s then, Rust 0.5 |
| 2026-12-24 | **On Windows a server that was killed while it started a program left that program behind, at rest for ever,** in 21 of 99 kills. Its file could not be replaced. Blood makes a program at rest and ties it to its own only then | Before each start of the request handler such programs are looked for and ended: those of the very files this server starts, by whatever path, whose maker is gone and that never ran. The first version of this ended none, since it gave Windows the address of a number instead of the number; `verify_hostile.py` now leaves some behind, with others beside them that have to live. The gap itself is in Blood's library |
| 2026-12-24 | **Making a backup got slower with the square of the days listened:** 1.3 s for 23,000 of them, Rust 0.1 s. A listener's whole list was copied out and back for each day. A restore makes such a copy first, so it took 1.7 s, and 3.3 s right after a restart. The test that kills the server during restores showed it: on GitHub none of 89 got to its end | The list is filled where it is: 0.05 s for the copy, 0.3 s for the restore. The books of a year in review and older places are gathered in the same way now |
| 2026-12-24 | One file that Windows opens somewhere else than where it was looked for made a whole scan fail | It is left out, which is said in the log, `verify_hostile.py` in Wine |
| 2026-12-24 | A backup with 23,000 days of listening took 14 s to restore on Windows, Rust 0.3 s: every row was a statement of its own, and bsqlite looks at its files anew for each | Up to 480 values go into one statement, `verify_backup.py` |
| 2026-12-24 | An update of a system service starts the new server where `/tmp` is gone. With a data folder whose path has 40 to 48 characters it did not start then, and the old one was put back: the socket of the two processes had too long a name | The limit is counted right, and a longer one meets in `/dev/shm`. `verify_storage.py` starts it without `/tmp` with six lengths |
| 2026-12-24 | **On Windows a folder was told from another by its letters.** Moving the library to its own folder written in other letters was "complete", with the advice to remove the old one, which was the library. The data folder, the web app's and the watched one passed in the same way. Rust refuses them all | Folders are compared by their id on the disk, which also sees a second mount and a share of the same machine. `verify_move.py` |
| 2026-12-24 | On a network folder of Windows every upload of a book failed: the received file was still open when its folder got its name | It is closed first |
| 2026-12-24 | A library that could not be read was reported as still being looked for, so a launcher would have waited for ever | `/api/health` says so, as Rust does, `verify_storage.py` |
| 2026-12-24 | On Windows `library_root = \Books` or `D:Books` never got ready, and connections to the server's own port that said nothing kept a new request handler waiting 2 seconds each | Read as Windows means them. Eight are heard at once, for half a second each |
| 2026-12-24 | A book whose folder had become a link to another book since the scan: deleting it deleted the other one. Rust still does | Refused until the next scan, `verify_backup.py` |
| 2026-12-24 | Found on a real Windows PC: a request that is refused by its head alone (no host, no length, too long) lost the answer when its rest came a moment later, 60 times out of 60. Rust always answers | Every refusal now waits up to 5 seconds until the client has stopped sending, `verify_safety.py` |
| 2026-12-24 | Of two uploads with one new name at the same moment the slower got 500 on Windows, not 409. Nothing was lost | The name is looked at once more when it cannot be taken, `verify_files.py` |
| 2026-12-24 | **On a Mac about 115 people playing at once used up all 256 files a program may have open there.** New connections then got no answer, and the server kept a processor busy asking for them. Rust has the same limit and does not raise it | The server asks for more at its start (10,240 on a Mac, 65,536 on Linux). From half of them on, a new connection takes the place of the one idle longest, or waits, so that some are left for the books. Before, running out also cut the link between the server's two processes for good. `verify_media.py` runs with 256 on every system but Windows |
| 2026-12-23 | **A gift that was taken back could still arrive whole:** when it was taken back while being made or resumed, when its sender's account went, or when the broker was slow | Sending is stopped before anything is stored or asked, a stopped gift cannot start again, and no lock is held while a broker is asked. `verify_gift_stop.py` repeats the attacks |
| 2026-12-24 | Saving a place was about 10% slower than in Rust, up to 25% on a busy machine | Its five statements are kept ready instead of being read and planned each time (`server/kept.blood`): 122 µs became 58 in the database alone. After any error they are made anew; `verify_kept.py`, 18 checks with another program locking, changing and packing the database |
| 2026-12-23 | Memory rose for as long as the database grew, up to the 16 MB bsqlite keeps of it | 4 MB are kept. No request became measurably slower |
| 2026-12-23 | Stopped by systemd, only the first process ended at once, and systemd warned about the other two | Each waits for the one it started. `verify_systemd.py` restarts it 12 times with the settings of the release's unit |
| 2026-12-23 | Chapter ids differed from Rust's for chapters that start on a whole second. The test hid it by leaving ids out | Made alike, and `verify_library.py` now checks them |
| 2026-12-23 | Descriptions from edits and side files were cut after 16 KiB, which Rust does only for tags in audio files | Only those are cut |
| 2026-12-23 | A database from an older version was refused: bsqlite's `query` does not answer `PRAGMA table_info` in any form | The column is asked for instead, `verify_legacy.py` |
| 2026-12-23 | Requests to Libro.fm, OpenAI, GitHub, Cloudflare and the model for notes carried two `User-Agent` lines, Blood's and ours. No test saw it, because they read headers into a dictionary | `server/one_name.blood` takes Blood's out. `verify_names.py` looks at the bytes that arrive over real TLS |
| 2026-12-24 | Some ZIPs that Rust opens were refused, and names not marked as UTF-8 came out differently | Opened by the rules of the library Rust uses. 58 odd archives and 1,500 damaged ones get the same answers from both, `verify_zips.py` |
| 2026-12-23 | Nobody had let the server run for long | `verify_soak.py`, 40 minutes: 98,667 requests, none wrong, 40 to 60 MB of memory, once 74 |
| 2026-12-22 | The setting that returns freed memory was undone by Blood's own start-up code: 512 MB after heavy use | Set after it, 125 MB |
| 2026-12-22 | Grouping editions compared every book with every other | Looked up instead, part of the faster first scan |
| 2026-12-22 | The sessions page copied every edition group | It no longer does |
| 2026-12-22 | A place and its listening time were two writes, so a crash between them lost the time | One transaction |
| 2026-12-22 | Grading a map trapped when a search stopped inside a multi-byte letter | Compared by bytes. Found by `verify_sync.py`; the server stayed up because the work was paused |
| 2026-12-22 | Lowercasing `İ` differs between Blood and Rust, which changed 2,889 matching answers | Handled in `readalong/words.blood`. Blood's own `lower` still differs, also where titles are compared |
| 2026-12-22 | A fault in background work restarted the request handler without end: 407 times in one test run | Paused after three, the rest keeps working, `verify_crash.py` |
| 2026-12-22 | The watched folder's first look could trap, because the clock was read before the time it was compared with | Read in the right order |
| 2026-12-22 | Packed tracks in a Libro.fm archive were refused as damaged | The decoder now gets the ending it waits for |
| 2026-12-22 | Every scanned file waited for a disk sync: 33 s for 1,500 books | Now 0.9 s |
| 2026-12-22 | Each request copied the whole library: listing 229 ms, "unchanged" 178 ms, 2.2 GB | 32 ms, 0.4 ms, 487 MB |
| 2026-12-22 | Failed sign-ins counted per IPv6 address, so changing address allowed more guesses | Counted per /64, as in Rust |
| 2026-12-22 | ffmpeg installed as a link was not found | Links are followed |
| 2026-12-22 | No compression, no listing pages, no IPv6 | Added, `verify_delivery.py` |
| 2026-12-22 | Ratings showed on the wrong edition after relinking, from a speed-up made the same day | Caught by `verify_history.py`, fixed |
| 2026-12-22 | A password reset that lost a race still signed the listener out | Only after the change is stored |
| 2026-12-24 | After a stack overflow requests waited 3.7 s, because Linux first wrote the crashed process to disk | Dumps are off: 0.1 s, `verify_crash.py` |
| 2026-12-24 | On Windows the whole server ended when its connection process was ended from outside | It is started again, as elsewhere |
| 2026-12-24 | On Windows folders were shown, saved in the settings and given to Libation with `/` | In Windows' own form, without the `\\?\` that Rust shows |
| 2026-12-24 | Blood seemed to need more memory after a scan (68 MB against 58) | It did not: the test counted the program's pages once for each of its three processes. `compare_speed.py` now counts a shared page once |
| 2026-12-24 | On Windows an uploaded CUE sheet that names a file like `a:b.mp3` was refused | Such a name is checked after the file has its new one, as in Rust |
| 2026-12-24 | `/media/PATH` gave any account any file in the library, also of closed books, and ran pages lying there as this server | The route is gone. Files only go out as part of a book the listener may open |
| 2026-12-24 | A new data folder could be read by other users of the computer, with password hashes and keys in it | Shut at every start, as Rust does |
| 2026-12-24 | A page of another site could set up a new server or sign a visitor in, with a body it did not call JSON | 415, as in Rust. In `local` mode setup also needs `localhost` or 127.x as the address, which Rust does not ask |
| 2026-12-24 | A sign-in with the old password during a reset left a session that stayed | A session only opens while the checked password is still the account's |
| 2026-12-24 | A listener could open the e-book, extras and pages of a closed book if they knew its id | Checked before anything is looked up |
| 2026-12-24 | Any number of passwords were checked at once, 19 MB each | Four at a time and twelve waiting, as in Rust |
| 2026-12-24 | On a Mac, after one crash of the request handler, requests were never answered again, and a library move hung | Blood does not learn from a Mac which process is at the other end of a stream, so new streams passed for those of the crashed one. The Mac is now asked for the number (`LOCAL_PEERPID`), and an unknown one never counts as gone. Shown on Linux by leaving the number out |
| 2026-12-24 | Files made on purpose could keep a scan busy for hours, fill the memory or stop the handler: tags with thousands of notes, archives with thousands of endings, lengths that lie | The work grows with the file and no faster, lengths are checked, `verify_hostile.py` |
| 2026-12-24 | Someone who may write in the library could swap a folder for a link during a scan or a stream and get at files outside it | Each folder is opened from the one above it without following links (`library/inside.blood`): 41,522 swaps, nothing got out |
| 2026-12-24 | A damaged or made-up backup could stop every later scan or write files outside the covers folder | Refused, or its odd numbers are bounded |
| 2026-12-24 | Readers who never read their e-book pages could take 1.7 GB | Long pages go out from the book's own file, and what waits in memory has a limit |
| 2026-12-24 | A crash cost the uploads that were arriving | They go on and are finished by the next handler |
| 2026-12-24 | A crash or a nearly full disk during the first start with an older version's files left an empty server, and the next start deleted the old places | The import is made again until it is whole, and refused when the disk has no room for it, `verify_storage.py` |
| 2026-12-24 | One change that the full disk refused broke every request that needs the database until the handler was restarted | The connection is replaced: reads go on, and changes work as soon as there is room |
| 2026-12-24 | What listeners saved during a restore could end up nowhere (235 of 1,214 clips) | Changes wait from the safety copy to the end of the restore |
| 2026-12-24 | A request asked again after a crash could finish a book twice, not at all, or be answered as refused | The second try says that it is one |
| 2026-12-24 | While another program held the database, four waiting changes kept readers waiting for 20 s | They wait outside the lock: 0.0 s |
| 2026-12-24 | A new account could be left without its books after a crash, and a library move forgot the sittings under way | One change for both; stored before the handler ends |
| 2026-12-24 | A server that could never start tried for ever, so systemd saw no failure | It gives up with exit code 1, as Rust does |
