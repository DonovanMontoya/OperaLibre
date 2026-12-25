# Trade-offs, weak spots and gaps in the Apple apps' Blood port

"Today" is `apps/web/ios` and `apps/macos`. On 2026-12-23 both were built on a Mac (macOS 27.2, Xcode 27.3) and
their names checked. The iPhone app was then used by hand in a simulator with today's web page. The Mac app was then used by hand too. **On a real phone
the roll call found 754 names right and 0 wrong, and the app ran for a minute; nobody has used it there yet.**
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

## Seen on a Mac

- The 118 unit tests and `support_test.c` pass on macOS.
- Roll call of the Mac app: 192 names right, 0 wrong. Of the iPhone app, in a simulator with iOS 27.1: 753 right, 0 wrong.
  `WKScriptMessageHandler` and `WKDownloadDelegate` cannot be looked into, so three methods wait for real use.
- Program sizes: Mac app 1.8 MB, iPhone app 2.2 MB, 9.7 MB with the page. Not compared with today's yet.

## The Mac app in use

On 2026-12-23, a copy with an id and a folder of its own, today's web page, a scratch server. Window, menus, sign in, covers, play, jump, media keys,
place, restart, copy and paste, second start, taken port, update to 0.5.9 and both ways back were right. Three things did nothing or the wrong thing, in
today's app too by its source, and were put right here: a file field opened no dialog, "Download ZIP" saved nothing, the window came back in the middle.

- Start to the shelf 0.42 to 0.46 s, warm. While playing 31 MB for the app and about 460 to 490 MB for WebKit's processes. Not compared with today's.
- Not tried: an update with the network off, the look for updates that a released version makes by itself at the start, and starting with the data of today's app.

## The iPhone app in use

One session of about an hour on 2026-12-23, a folding iPhone's simulator, a scratch server, made-up books. No fault was found and nothing had to be changed.

| | Seen |
|---|---|
| Signed in after a restart | yes |
| Pause, skip, chapters, speed, the next file | right; whether there is a gap between files was not listened for |
| The place after the app was ended | in front 0:56 and 0:56.8, in the background 1.2 s behind, with the server down 1 s behind. The server had the last after its return |
| Tabs, dialogs, turning, half open and flat, light and dark start | right, no flash in any recorded frame |
| Download while the app was ended | went on, and was complete after the next start |
| Downloaded book with the server out of reach | played from a cold start |
| Sleep timer, book preview, other icon, file picker, notification, gift link, both widgets | right; the event behind the notification was made up and the widgets were not tapped |
| Memory with a book loaded, not playing | 37 MB footprint, three times |
| Cold start to the page's first content | 2.9 to 3.1 s, of which about 1 s seems to come from the test tool |

Not compared with today's app side by side. Not tried: memory while playing, how loud the boost is, CarPlay, sharing, saved clips, the reader, covers,
lock screen buttons, Siri, calls, an iPad, a real phone, an update over today's app.

## Worse than today

- The iPhone app needs iOS 17; today's needs 15.
- One window on an iPad. A second one takes the page over and closes the first.
- No Intel Macs and no simulator on them: Blood 0.0.19 has no compiler for them. The launcher gets there by being
  translated on Linux; that has not been tried with an app.
- The Mac app's updates need a server with TLS 1.3. GitHub has it.
- Covers on the lock screen no longer share the system's cache.
- Some Swift stays (app, scene and CarPlay delegates, the shortcut, the widgets, the fold), and three small C files.

## Different on purpose

- The Mac app opens a file dialog, saves what the web view cannot show, and keeps the window's place. Today's does none of the three, by its source.
- Without its server, a book of several files stays where it was. AVQueuePlayer goes on by itself from a file it cannot load, and today's app notes
  the next file as the new place, one further at each start; so did this one until 2026-12-24. Seen in the simulator here, in today's app by its source.
- Capacitor and ZIPFoundation are gone from the iPhone app.
- A failed check inside Blood ends the iPhone app, as in Swift. Left alone, Blood would go on without its state, and a book
  would play while nobody notes the place.

## Not proven, in the order of the risk

- An update over today's app. Bundle ids, web origin, files, keys and formats are the same by the source, not by trial.
- Classes, blocks and records made at run time for Apple's frameworks. Their names and shapes are right, and an hour
  of use met no fault; the parts listed above as not tried are still open.
- Systems older than iOS 27.1 and macOS 27.2: names that came later are only asked for where they exist, which was not tried.
- What the App Store says to the names in `support.c` and to the keyboard focus, which replaces a private method as Capacitor does.
- The folding iPhone, and everything about speed, memory, battery and size.
- The tests of today's app that need a real web view, tab controller or picture were not carried over. The checklist covers them by
  hand, but for the two of speed.
