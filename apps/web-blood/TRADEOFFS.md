# Trade-offs, weak spots and gaps in the web app's Blood port

"React" is the app in `apps/web`. The server has its own list in `apps/server-blood/TRADEOFFS.md`.

## How it is built

The app is Blood compiled to WebAssembly. It draws the page as ordinary HTML elements with React's class names, so
the existing stylesheets are used unchanged.

- **Some JavaScript stays.** WebAssembly cannot touch a page, so `host/host.js` (5 KB) carries out changes and passes
  events in. It holds no decisions. Everything a browser offers (sound, storage, files) will need a few lines there.
- **Blood's own `ui` package is not used.** It paints on a canvas, which would lose the stylesheets, text selection,
  the browser's own form fields and password managers, and could not show a book's HTML.
- **The whole page is described again after every event** and compared with the last one. For 1,500 books that takes
  2 to 9 ms a key press.
- **A crash ends the app until the page is loaded again.** Blood cannot catch one. React shows an error or a blank page.
  Not handled yet: the host should notice, and load the page again with what was typed kept.

## Compared so far

`verify_start.mjs` drives both apps the same way in a browser and compares the page, what was typed, where the
keyboard is, what was asked of the server and what was stored.

| 2026-12-23 | React | Blood |
|---|---|---|
| Opening, choosing a server, claiming it, signing in | | 37 checks, no difference |
| Program, unpacked | 1,488 KB (whole app) | 266 KB (these screens and all icons) |

The sizes cannot be compared yet: the Blood app has a small part of the screens.

## Not tested well

- Chromium only. Safari matters most, since the iPhone and Mac apps use it.
- Events from a finger, dragging, screen readers and other keyboards.

## Not ported

Everything after signing in: shelf, player, readers, downloads, settings, administration, gifts, games, the demo.
On the start screens: messages about servers that are no longer supported, saved addresses, Jellyfin, and what the
phone apps do differently. Addresses are only tidied in a simple way until the shared rules are merged.

## Size: the largest open problem

Measured 2026-12-23, `--opt z`, without names, packed with Brotli as the web app's files are:

| | React | Blood |
|---|---|---|
| What the first page loads | 207 KB | 189 KB (shelf, book page and sign-in, **no player yet**) |
| What administration adds | 40 KB | about 160 KB (first draft) |
| Everything | 369 KB | not known; more than React at this rate |

- It is not one mistake. Compiled code is larger than JavaScript: clearing one text takes 40 to 60 bytes, and passing a
  fixed text to a function about 35. Handlers and drawing closures make up three quarters of it.
- `--opt z` is the smallest; `s` and `2` are 15% larger packed.
- **Plan:** each large area (administration, year in review, games, readers) becomes a module of its own, loaded when it
  is opened, as in React. Then short helpers for setting texts, and measuring again.
- The logic in `rules/` matches the TypeScript in all but 1 of 619,551 calls. Its deliberate differences: names sort in
  one general order for every reader, dates are always in English, and times without a zone count as UTC.
