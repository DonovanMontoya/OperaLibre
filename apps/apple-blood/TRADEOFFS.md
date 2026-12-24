# Trade-offs, weak spots and gaps in the Apple apps' Blood port

"Today" is `apps/web/ios` and `apps/macos`. **Neither app has ever been linked, started or seen on an Apple machine** (2026-12-23).
What decides, parses, stores or transfers was tested on Linux. The layer that talks to Apple only compiles.
[CHECKLIST.md](CHECKLIST.md) has the 35 steps for a Mac and a phone.

## Tested on Linux

| | Checks |
|---|---|
| Unit tests of all 12 packages | 118 |
| of them the player and CarPlay with a phone that misbehaves, partly at random | 34 |
| `verify_mac.py`: the Mac app's page server and updater, attacked from outside | 147 |
| `verify_page.mjs`: every plugin that needs no screen, asked as the web page asks | 236 |
| `verify_boxes.py`: gift archives | 909 |
| `harm.py`: code broken on purpose in 45 places | all noticed |

## Worse than today

- The iPhone app needs iOS 17; today's needs 15.
- One window on an iPad. A second one takes the page over and closes the first.
- No Intel Macs and no simulator on them: Blood 0.0.19 does not compile for them.
- The Mac app's updates need a server with TLS 1.3. GitHub has it.
- Covers on the lock screen no longer share the system's cache.
- Some Swift stays (app, scene and CarPlay delegates, the shortcut, the widgets, the fold), and three small C files.

## Different on purpose

- Capacitor and ZIPFoundation are gone from the iPhone app.
- A failed check inside Blood ends the iPhone app, as in Swift. Left alone, Blood would go on without its state, and a book
  would play while nobody notes the place.

## Not proven, in the order of the risk

- An update over today's app. Bundle ids, web origin, files, keys and formats are the same by the source, not by trial.
- Classes, blocks and records made at run time for Apple's frameworks. A wrong one can crash far from its cause, so
  `--roll-call` checks all names first. 202 of the iPhone's names and 67 of the Mac's are not in today's Swift and rest on memory.
- The Swift files and `asserts.m` never met a compiler, and Xcode never opened the project.
- What the App Store says to the names in `support.c` and to the keyboard focus, which replaces a private method as Capacitor does.
- The folding iPhone, and everything about speed, memory, battery and size.
- The tests of today's app that need a real web view, tab controller or picture were not carried over. The checklist covers them by
  hand, but for the two of speed.
