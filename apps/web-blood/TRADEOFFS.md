# Trade-offs, weak spots and gaps in the web app's Blood port

"React" is the app in `apps/web`. The server has its own list in `apps/server-blood/TRADEOFFS.md`.

## How it is built

The app is Blood compiled to WebAssembly. It draws the page as ordinary HTML elements with React's class names, so
the existing stylesheets are used unchanged.

- **Some JavaScript stays.** WebAssembly cannot touch a page, so `host/host.js` carries out changes, passes events in and
  offers what a browser has: sound, storage, files, windows. `host/stage.js` draws and plays the year in review, and
  `host/reader.js` lays out, measures and marks a book's page; each loads only when needed. What may be in a book's page is
  decided in Blood, which writes every page anew. They decide next to nothing; the exceptions are that a Kobo download that ends short is refused and that
  the keyboard's place moves only when it was lost.
- **Blood's own `ui` package is not used.** It paints on a canvas, which would lose the stylesheets, text selection,
  the browser's own form fields and password managers, and could not show a book's HTML.
- **The whole page is described again after every event** and compared with the last one. Rows of books are skipped when
  nothing they show has changed.
- **A fault inside the app loads the page again**, once a minute at most. Blood cannot catch one. React shows an error or
  a blank page. What was typed is lost.
- `host/popout.css` is a copy of React's stylesheet for the small player window and has to be kept in step.

## Size: the largest open problem

Measured 2026-12-24, packed with Brotli as the web app's files are:

| | React | Blood |
|---|---|---|
| What the first page loads | 214 KB | **163 KB**, and 14 KB of script |
| The player and a book's page, right after the first screen, or at once when a book is in the player | in the first page | 111 KB |
| The menu, filters and news, right after the first screen | in the first page | 15 KB, and 29 KB shared with other parts |
| The player's sheets, clips, samples and small window, when nothing else is going on | in the first page | 40 KB |
| Signing in | in the first page | 6 KB |
| The ledger, stores, gifts, dialogs | small parts | 131 KB |
| Administration, adding books, editing one | about 50 KB | 117 KB |
| Year in review | 26 KB | 57 KB, and 10 KB of script and shaders |
| Games | about 25 KB | 55 KB |
| The EPUB reader | about 30 KB | 92 KB, and 5 KB of script |
| All of it | **410 KB** | 814 KB, and 25 KB of script |

What a visit by somebody who only listens fetches, program code only, with the build of the day before in brackets:

| | React | Blood |
|---|---|---|
| The shelf is there | 214 KB | **178 KB**, and 199 KB more by itself (751) |
| Left open, a book looked at and played | 217 KB | 376 KB (863) |
| Then the ledger | 224 KB | 507 KB (863) |
| Or the owner, opening administration | 251 KB | 624 KB (863) |

- All parts together are twice as large as React. On a slow line the player's side stays empty for a moment when the app opens
  with a book in it, and the first click on the menu can wait.
- Compiled code is larger than JavaScript. Handlers and drawing closures make up a large part of it.
- **Parts that load later.** Blood has no way to split a program, so `split/`, written in Blood, does it. It reads the
  linker's list of what every number in the code stands for, takes along what only a part needs, functions and data, and
  writes each part as a program that shares memory with the first. The parts are named in `parts.txt` by the few functions
  they are entered by. Without it the first page would load everything.
- **`slim/` takes a fifth off.** Also written in Blood, it stands between Blood and its C compiler and rewrites the program
  text: what frees and copies stays a function instead of being written out in thousands of places, so does adding a fixed text to another;
  words that are only read become fixed data instead of being put on the stack; and a check before freeing goes where freeing checks
  the same. The linker then looks at the whole program at once. It knows only the forms that Blood 0.0.19 writes. With another
  version it is left out, the app is a quarter larger, and the build says so; its forms then have to be looked at again. No step was
  slower for it in `speed_*.mjs`. `PLAIN=1` builds without it, to tell whether a fault comes from there.
- The large parts are fetched just before they are needed: with the menu, or when the pointer reaches a button that opens
  one. On a touch screen that is the moment of the tap, so on a slow line the first opening waits, as in React, but for a
  larger file. Nothing is fetched ahead when the reader asked the browser to spare data. With a store connected, its page comes by itself
  for administrators, because the shelf has to hear when a title they asked for has arrived; with data spared it hears of that only once
  that page was opened. A click on something that is still on its way waits for it. A part of another build cannot be joined to the running app; the page is then loaded again.
- The phone apps load one more part (151 KB) and script (13 KB) from their own files, 57 KB when a gift is opened, and 27 KB
  with a Jellyfin server. Browsers never fetch them.
- **Compressed copies have to be made when the app is built for a server**, with `OPERALIBRE_PRECOMPRESS=1` as for React. Neither server packs
  a program by itself, and without the copies a browser gets three times as much. The Blood build had none until
  2026-12-24, so everything it had sent to a browser before was unpacked.
- **The files of a build stand in a folder named after what is in them.** Both servers tell browsers to keep `/assets/` for a year.
  Until 2026-12-24 the names were always the same, and a browser would have kept the old app after an update.
- Building the app takes up to 3 GB of memory. With less, the compiler stops without saying why.

## Compared with React

The `verify_*.mjs` scripts drive both apps the same way in one browser and compare the page, what was typed, where the
keyboard is, what was asked of the server and what was stored.

| 2026-12-24, all areas together | Checks | Differences |
|---|---|---|
| `verify_start`: choosing a server, claiming it, signing in | 68 | 0 |
| `verify_shelf`: shelf, search, book page, menu | 469 | 0 |
| `verify_player`, `verify_player_more`: playing and keeping the place | 1,441 | 1, see below |
| `verify_settings`: ledger, year in review, settings | 723 | 0 |
| `verify_admin`: administration, stores, dialogs | 657 | 0 |
| `verify_audible`: purchases at Audible, 3,000 of them too | 243 | 0 |
| `verify_parts`: parts that come late, not at all or from another build | 81 | 0 |
| `verify_games`: the five games, with the same dice | 426 | 1, see below |
| `verify_gifts`, `verify_gift_setup`: giving a book, and the owner's broker over HTTPS | 404 | 0 |
| `verify_notes`: chapter notes on a book's page and the player's sheet | 107 | 0 |
| `verify_demo`: the demo, with its book and its year in review | 100 | 0 |
| `verify_reader`: pages, looks, following, sync, and books that mean harm | 479 | 0 |
| `verify_phone`: the phone apps' layout | 603 | 0 |
| `verify_phone_files`, `_local`, `_update`: books on the phone, and going from React's app to this one and back | 1,536 | 0 |
| `verify_phone_sound`: the phone's own player, its lock screen, CarPlay | 1,349 | 0 |
| `verify_phone_reader`: reading and following on the phone | 786 | 0 |
| `verify_phone_gifts`: receiving gifts, hostile ones too | 1,120 | 1, see below |
| `verify_phone_libro`: Libro.fm on the phone | 392 | 0 |
| `verify_phone_stores`: the stores on the phone | 678 | 0 |
| `verify_phone_servers`: Jellyfin, several addresses, servers no longer supported | 493 | 0 |
| `verify_phone_news`: news, sharing, and what else only the phone apps do | 302 | 0 |

The last full run, two suites at a time on a busy machine, had 30 differences. Four were faults that had come in that day, and are
fixed: a click that missed its row in a short list, and a store's download that ended without the shelf hearing of it. The others were
repeated alone, up to six times. Most did not come back; those of the player and of turning pages like paper on Android come and go,
with the build of the day before as well: the two apps report a place, or end a turn, at different moments, and are sometimes caught in
between. The place that was kept was the same. These stayed. When the player's sheet opens, the
two apps move the keyboard at different moments. In Orrery the bodies lie in the same places, but turned by a few degrees: how
they roll depends on when the browser draws. A damaged entry in the list of unfinished gifts is kept as `null`; neither app
acts on it.

`verify_phone_places` listens at random, with kills, refusals, no server, other devices and the car. It found two ways to lose a
place, both described below under "Different on purpose". One of them failed in 14 of 42 repeats under load, and in none of 66
since. In 30 further runs the place was twice a few seconds *later* than the test expected. That fits the page's own player, which
goes on when the phone's fails and which this test does not see, but it was not proven.

The logic in `rules/` matches the TypeScript in all but 1 of 619,551 calls. Its deliberate differences: names sort in one
general order for every reader, dates are always in English, and times without a zone count as UTC.

## Speed against React, 1,500 books

Measured 2026-12-24 with `speed_*.mjs`, one after another on a machine that other work was using too. Medians.

| | React | Blood |
|---|---|---|
| The shelf the first time | 1,017 ms | 832 ms |
| A search that finds much, until painted | 170 ms | 127 ms |
| To the grid with its covers | 1,721 ms | 1,148 ms |
| To the compact list | 109 ms | 54 ms |
| A step of the clock while playing, all work | 15.4 ms | 6.2 ms |
| The same with the wide shelf open | 55.3 ms | 19.3 ms |
| Opening the ledger the first time | 379 ms | 74 ms |
| Opening the year in review the first time | 400 ms | 81 ms |
| Administration opened | 328 ms | 44 ms |
| The list of accounts | 225 ms | 138 ms |
| The list of books in administration | 1,451 ms | 471 ms |
| Books to sync | 298 ms | 129 ms |
| Opening a book | 177 ms | 171 ms |
| Turning a page | 48 ms | 15 ms |
| Larger letters in a book | 56 ms | 27 ms |
| Following a book, work for each step of the clock | 18.5 ms | 6.6 ms |
| The list of 3,000 titles at Audible | 1,368 ms | 942 ms |
| The same sorted by author | 1,261 ms | 1,335 ms |
| Into the next chapter | 49 ms | 52 ms |

- What React does a little faster is within what two runs differ by: the last two rows, and choosing achievements in the
  ledger (12 ms against 17, both within one picture of the screen).
- **Long lists in administration are laid out only where they are seen** (`content-visibility` in `host/lists.css`), which the
  React app does not do. On a wide window the edges of letters in them are smoothed a little differently.
- The program names its elements and attributes again and again, so the host remembers the last thousand of them instead of decoding each.

## Different on purpose

- **A book's page shows its art and the rating buttons at once.** React waits for the large picture and for the server's answer
  about the rating, so on a slow line both are missing until then. Here the small picture from the shelf stands in for the
  large one, and the buttons show what was last known. With 1.5 s for each answer both came after 0.07 s, against 1.56 s before
  (`verify_slow.mjs`). A server without ratings gets the buttons for a moment, once; a choice made early is not undone by a late answer.
- Links that lead out of a book are taken from its page. React leaves them for the browser to block.
- A book's page shows before its pictures have loaded, then settles.
- **A browser can move the sound back to its beginning by itself,** when a file ends sooner than it was said to. That place is not
  kept; the player goes back to where the listener was. Told to play at the end of a file it goes on with the next one, where
  a browser would begin the file anew. React loses the place both times.
- When the iPhone's player could not load a book and the page's own could not either, as without a server, pressing Play asks
  the iPhone's once more. React's app stays silent then until it is opened anew.
- A phone app that starts in the dark takes its look under the launch picture at once. The soft change between light and dark is
  only for one that comes later; at the start its panes were drawn above that picture and flashed for a third of a second.
- When the iPhone's player went on to the next file just as the app opened, it is asked again before an older place is loaded.
- A rescan that fails says why. React says "Library rescan complete." even then.
- A book's edit is confirmed at once. If the copy for a start without a server cannot be written, the shelf says so; React
  keeps the form open.
- Signing out of Jellyfin reports the end of listening first, while the sign-in still holds.
- If the sign-in is over when an Audible title is added, it is not asked for. React still sends that request.
- An unfinished gift is taken up once at each start of the app, not with every load of the library. If the account changes
  while a gift is open, it goes back to its wrapping.
- A sentence that occurs twice is marked where it is being read; React may mark the first one.
- Archives that unpack to more than 200 times their size are refused (files over 4 MB).
- After a fault in the app an open book stays shut, so that it cannot fail again and again.
- On a phone, places are kept that React loses: a book begun without a server goes on from the phone's own record, where React
  starts at the beginning, and a place that came from the server keeps its revision, where React's next report is refused and
  the player jumps back. "Not finished" survives a restore.
- **A finished book begun again is still open after a restart.** The list a device keeps can call it finished, and React then
  forgets that it was open. Blood waits for the server's word, also when the first request fails, and keeps the book open when
  no word comes at all. Until 2026-12-26 it depended on which list came first.
- On a phone, the shelf shows before old imports are searched for tags, and download folders are listed once, not several times
  for each book.
- Folio and Orrery ask for no frames while nothing moves. React runs both with every frame of the screen, Folio until it is paused.
  In React a body that leans on another keeps turning in its place, about two degrees a second; in Blood it stops with the rest.
- The demo answers in the server's place from one file, so the rest of the app does not know of it.
- The account menu keeps the line "AI assistants" once it has been shown. In React it comes a moment after the menu, each time, and
  a quick click meant for Administration can land on it. In Blood that can only happen the first time the menu opens.
- Two clicks before the page could change send a request once. React sends it twice.
- The place in a book is with the server before that book is deleted or a backup is restored. React only starts saving it.
- An edited book costs one more request for the library, so that the copy for a start without a server is right.
- A late answer about a rating never replaces a newer tap or lands on another book.
- A chapter chosen in another file while paused is saved at once. React often loses it until Play.
- Clips of the first book are not fetched before somebody looks at it.
- Signing out stops an upload that is under way. Closing an Audible sign-in cancels it once, not twice.
- Pictures that fail are tried again as in React, but only their own rows are drawn again.
- When the browser's store never answers, the shelf comes from the server at once. React still shows "Loading library…" after ten seconds.

- **A chapter that does not come leaves the page as it is,** in both apps. In search of the pictures a narrator describes, React reads the
  chapters one at a time, this app up to four. At most 8 MiB of a book's chapters are kept; others are fetched again when needed.
- When the phone's lists of folders both say that a server has nothing there, no book is looked for by itself. React then checks each one.

## Not tested well

- **Chromium only, and a made-up server.** Safari matters most, since the iPhone and Mac apps use it. Until 2026-12-25 the page
  stayed empty on both real servers, which forbid a script inside a page, and no test noticed. `verify_served.mjs` now opens it on
  both, makes an account and comes to the shelf. Everything else is still compared with the made-up one.
- Gifts were received from a made-up sender on this computer: no real phone, no relay, no two networks. Libro.fm on the phone
  was tried without a server only.
- Dragging in Up Next was only tried with made-up touches.
- No real Jellyfin server. A finished book that is played again stays "Finished" on the shelf until the next report.
- Fingers, screen readers, other keyboards and languages.
- Real sound: the tests play generated files, and nobody has listened to the volume boost.
- **No real phone.** Downloads, the phone's own player, its lock screen and CarPlay ran against made-up plugins. Listening at
  random over kills and refusals was tried with the iPhone's plugin only.
- The phone settings page is compared by its elements, not by its look.
- Share videos of the year in review were never made in a test.
- Books as shops sell them: the reader was tried with made-up ones and the demo's Alice. A page with tens of thousands of
  nested elements freezes it for about 20 seconds, as in React.

- The limit of 8 MiB for a book's chapters was never reached in a test, and a request that hangs instead of failing holds a page for up
  to 60 seconds.
- After a few minutes of use the tests' browser stops drawing and playing in both apps, so a long run has differences that are gone when
  the suite is repeated alone. In the last full run (2026-12-27) 27 of 33 suites had none at once. Four more were clean when repeated,
  `verify_player_more` in all but the keyboard's place named above, and `verify_rules` has the differences it always had.

## Not ported

The app was compared with React at `7ec04c95`, by what the tests do and by going through its source file by file, so something small may
have been overlooked. These came to `main` later and were not looked at here yet: #770, #780, #782, #790, #800, #802 and #813. #782 is about
keeping a place after rewinding offline, so it comes first.
