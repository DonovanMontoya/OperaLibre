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
| What the first page loads | 207 KB | 323 KB, and 12 KB of script |
| The player's sheets, clips, samples and small window | in the first page | 55 KB |
| Settings, administration, stores, gifts, dialogs | about 95 KB | 282 KB |
| Year in review | part of the above | 72 KB, and 10 KB of script and shaders |
| Games | not measured alone | 69 KB |
| The EPUB reader | about 30 KB, estimated | 112 KB, and 4 KB of script |

- It is not one mistake. Compiled code is larger than JavaScript: clearing one text takes 40 to 60 bytes, and passing a
  fixed text to a function about 35. Handlers and drawing closures make up a large part of it.
- **Parts that load later.** Blood has no way to split a program, so `split/`, written in Blood, does it. It reads the
  linker's list of what every number in the code stands for, takes along what only a part needs, functions and data, and
  writes each part as a program that shares memory with the first. The parts are named in `parts.txt` by the few functions
  they are entered by. Without it the first page would load everything.
- The rooms and the player's sheets are fetched when the browser is idle, so that opening them does not wait, but not when the reader asked the
  browser to spare data. A click on something that is still on its way waits for it. A part of another build cannot be
  joined to the running app; the page is then loaded again.
- The reader is fetched when a book with an EPUB is looked at, but not when data is spared.
- Building the app takes 2.3 GB of memory. With less, the compiler stops without saying why.

## Compared with React

The `verify_*.mjs` scripts drive both apps the same way in one browser and compare the page, what was typed, where the
keyboard is, what was asked of the server and what was stored.

| 2026-12-23, all areas together | Checks | Differences |
|---|---|---|
| `verify_start`: choosing a server, claiming it, signing in | 37 | 0 |
| `verify_shelf`: shelf, search, book page, menu | 469 | 0 |
| `verify_player`, `verify_player_more`: playing and keeping the place | 1,441 | 0, see below |
| `verify_settings`: ledger, year in review, settings | 723 | 0 |
| `verify_admin`: administration, stores, dialogs | 660 | 0 |
| `verify_parts`: parts that come late, not at all or from another build | 39 | 0 |
| `verify_games`: the five games, with the same dice | 426 | 1, see below |
| `verify_gifts`, `verify_gift_setup`: giving a book, and the owner's broker over HTTPS | 404 | 0 |
| `verify_notes`: chapter notes on a book's page and the player's sheet | 107 | 0 |
| `verify_demo`: the demo, with reading and following its book | 43 | 0 |
| `verify_reader`: pages, looks, following, sync, and books that mean harm | 479 | 0 |

The last full run also had one difference in the player and two in the sync queue. Repeated alone, they did not come back.

In Orrery the bodies lie in the same places, but turned by a few degrees: how they roll depends on when the browser draws.

In Folio a piece falls by itself, so the two apps are sometimes a row apart when they are compared. Where React draws lots an
unknown number of times (another cover for the puzzle), the pieces themselves are left out of the comparison.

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

- Links that lead out of a book are taken from its page. React leaves them for the browser to block.
- A book's page shows before its pictures have loaded, then settles.
- A sentence that occurs twice is marked where it is being read; React may mark the first one.
- Archives that unpack to more than 200 times their size are refused (files over 4 MB).
- After a fault in the app an open book stays shut, so that it cannot fail again and again.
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
- Fingers, dragging, screen readers, other keyboards and languages.
- Real sound: the tests play generated files, and nobody has listened to the volume boost.
- The phone settings page is compared by its elements, not by its look.
- Share videos of the year in review were never made in a test.
- Books as shops sell them: the reader was tried with made-up ones and the demo's Alice. A page with tens of thousands of
  nested elements freezes it for about 20 seconds, as in React.

## Not ported

- The desk view, the turning page's animation, and books kept on the phone for reading.
- Receiving gifts, which only the phone apps do.
- The demo's year in review.
- The list of purchases at Audible, its activity panel and the choice of accounts.
- Reordering Up Next by dragging; "Move earlier" does the same.
- The phone apps' own layout, of which only the tabs for games and settings are here, and what else they do differently: downloads, files from the phone, sharing through the phone, CarPlay and the back bar.
- Messages about servers that are no longer supported, and Jellyfin.
