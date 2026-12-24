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

Measured 2026-12-23, packed with Brotli as the web app's files are:

| | React | Blood |
|---|---|---|
| What the first page loads | 207 KB | **191 KB**, and 13 KB of script |
| The player and a book's page, right after the first screen, or at once when a book is in the player | in the first page | 134 KB |
| The menu, filters and news, right after the first screen | in the first page | 18 KB |
| The player's sheets, clips, samples and small window | in the first page | 55 KB |
| Signing in | in the first page | 7 KB |
| Settings, administration, stores, gifts, dialogs | about 95 KB | 303 KB, and 33 KB shared with other parts |
| Year in review | part of the above | 76 KB, and 10 KB of script and shaders |
| Games | not measured alone | 69 KB |
| The EPUB reader | about 30 KB, estimated | 112 KB, and 4 KB of script |

- The first page is smaller because more of it loads later; all parts together are far larger than React. On a slow line the
  player's side stays empty for a moment when the app opens with a book in it, and the first click on the menu can wait.
- Compiled code is larger than JavaScript: clearing one text takes 40 to 60 bytes, and passing a
  fixed text to a function about 35. Handlers and drawing closures make up a large part of it.
- **Parts that load later.** Blood has no way to split a program, so `split/`, written in Blood, does it. It reads the
  linker's list of what every number in the code stands for, takes along what only a part needs, functions and data, and
  writes each part as a program that shares memory with the first. The parts are named in `parts.txt` by the few functions
  they are entered by. Without it the first page would load everything.
- The rooms and the player's sheets are fetched when the browser is idle, so that opening them does not wait, but not when the reader asked the
  browser to spare data. A click on something that is still on its way waits for it. A part of another build cannot be
  joined to the running app; the page is then loaded again.
- The reader is fetched when a book with an EPUB is looked at, but not when data is spared.
- The phone apps load one more part (183 KB) and script (13 KB) from their own files, 70 KB when a gift is opened, and 32 KB
  with a Jellyfin server. Browsers never fetch them.
- Building the app takes up to 3 GB of memory. With less, the compiler stops without saying why.

## Compared with React

The `verify_*.mjs` scripts drive both apps the same way in one browser and compare the page, what was typed, where the
keyboard is, what was asked of the server and what was stored.

| 2026-12-23, all areas together | Checks | Differences |
|---|---|---|
| `verify_start`: choosing a server, claiming it, signing in | 68 | 0 |
| `verify_shelf`: shelf, search, book page, menu | 469 | 0 |
| `verify_player`, `verify_player_more`: playing and keeping the place | 1,441 | 1, see below |
| `verify_settings`: ledger, year in review, settings | 723 | 0 |
| `verify_admin`: administration, stores, dialogs | 657 | 0 |
| `verify_audible`: purchases at Audible, 3,000 of them too | 243 | 0 |
| `verify_parts`: parts that come late, not at all or from another build | 66 | 0 |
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

The last full run had 11 differences. Repeated up to five times, those of the player and the reader came and went: the two apps
report a place at different moments, and with other tests beside them they are sometimes caught in between. The place that was
kept was the same. These stayed. When the player's sheet opens, the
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

Measured on each area alone, before they were put together, on a busy machine.

| | React | Blood |
|---|---|---|
| A step of the clock while playing, all work | 16.4 ms | 4.0 ms |
| The same with the wide shelf open | 40.9 ms | 18.4 ms |
| Opening the ledger the first time | 369 ms | 78 ms |
| Opening the year in review the first time | 385 ms | 83 ms |
| A day chosen in the ledger | **10 ms** | 13 ms |
| Opening a book (files answered after 60 ms) | 384 ms | 300 ms |
| Turning a page | 48 ms | 15 ms |
| Jumping to another chapter | **118 ms** | 126 ms |
| Larger letters in a book | 122 ms | 22 ms |
| The list of accounts in administration | **faster** | 20 to 30% slower |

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
- On a phone, the shelf shows before old imports are searched for tags, and download folders are listed once, not several times
  for each book.
- Folio and Orrery ask for no frames while nothing moves. React runs both with every frame of the screen, Folio until it is paused.
- The demo answers in the server's place from one file, so the rest of the app does not know of it.
- Two clicks before the page could change send a request once. React sends it twice.
- The place in a book is with the server before that book is deleted or a backup is restored. React only starts saving it.
- An edited book costs one more request for the library, so that the copy for a start without a server is right.
- A late answer about a rating never replaces a newer tap or lands on another book.
- A chapter chosen in another file while paused is saved at once. React often loses it until Play.
- Clips of the first book are not fetched before somebody looks at it.
- Signing out stops an upload that is under way. Closing an Audible sign-in cancels it once, not twice.
- Pictures that fail are tried again as in React, but only their own rows are drawn again.

## Not tested well

- **Chromium only, and a made-up server.** Safari matters most, since the iPhone and Mac apps use it.
- Gifts were received from a made-up sender on this computer: no real phone, no relay, no two networks. Libro.fm on the phone
  was tried without a server only.
- Dragging in Up Next was only tried with made-up touches.
- No real Jellyfin server. A finished book that is played again stays "Finished" on the shelf until the next report; if the
  app is closed within seconds, it may not open with that book.
- Fingers, screen readers, other keyboards and languages.
- Real sound: the tests play generated files, and nobody has listened to the volume boost.
- **No real phone.** Downloads, the phone's own player, its lock screen and CarPlay ran against made-up plugins. Listening at
  random over kills and refusals was tried with the iPhone's plugin only.
- The phone settings page is compared by its elements, not by its look.
- Share videos of the year in review were never made in a test.
- Books as shops sell them: the reader was tried with made-up ones and the demo's Alice. A page with tens of thousands of
  nested elements freezes it for about 20 seconds, as in React.

## Not ported

- React keeps the news and the list of Audible purchases for the next start of the app; here they are fetched anew.
- React and this app were compared by what the tests do and by going through its source file by file. Something small may
  have been missed.
