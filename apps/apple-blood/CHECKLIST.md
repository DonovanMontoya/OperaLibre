# What to do on a Mac and on a phone

In this order: each part leans on the one before it. Write down what you saw where it differs. Steps 1, 2, 3 and 12 passed on 2026-12-23, and most of
14 to 22 in a simulator; TRADEOFFS.md says what was left out. **The books make sound on the Mac's speakers: turn it down first.**

**Keep today's listening places safe.** Until part 6 use the simulator, a test server and a phone nobody listens with. Never put this
app on a phone in daily use first: going back is possible, since both apps read the same files, but that too is only tested on Linux.

You need: a Mac with Apple's processor, Xcode (26 or newer; 27.1 for the fold), Blood on the PATH, Python 3, Node, and a checkout of
OperaLibre, called `$REPO` here. For a phone also the team's account in Xcode. All commands start in this folder.

    export REPO=/path/to/OperaLibre
    (cd $REPO && npm ci && OPERALIBRE_PACKAGED_BUILD=1 npm run build -w @operalibre/web)   # the pages, for both apps
    cp -R $REPO/apps/web/dist /tmp/web
    (cd $REPO && npm run testenv)                                                 # a test server, in a window of its own

Start with these pages, which are known to work. The pages in Blood (`apps/web-blood`) come afterwards, one change at a time.

## 1. The tests, on the Mac

1. `python3 tools/test_outputs.py`, then `for d in shared/kit shared/boxes shared/downloads shared/links shared/trust mac/rules phone/sound phone/car phone/loads phone/tabs phone/page phone/unkind phone/app; do blood test $d; done`
   **See:** every last line ends in `failed=0 skipped=0 refused=0`, perhaps with `cached=`.
2. `cc -pthread phone/swift/support.c phone/swift/support_test.c -o /tmp/support && /tmp/support`. **See:** `ok` within seconds. Anything
   else, or no end: stop, the iPhone app would lose wakes. This is the first time that code runs on Apple's system.

## 2. The Mac app: names

3. `SWIFT=$REPO/apps/macos mac/build.sh /tmp/mac /tmp/web 1.3.3 roll-call`
   **See:** it links, `codesign` says `valid on disk`, and the roll call finds nothing missing and nothing with another shape
   (two methods `cannot be checked`).
   Every line `is missing` or `has another shape` is a wrong declaration in `mac/app/apple.blood`: correct it, run
   `python3 tools/names.py mac/app $REPO/apps/macos`, build again. Do not go on before it is clean: a wrong shape can
   crash far away from its cause.

## 3. The Mac app: use

Quit today's app. Copy `~/Library/Application Support/OperaLibre` and `~/Library/WebKit/com.operalibre.desktop` somewhere safe.

4. `mac/build.sh /tmp/mac /tmp/web 1.3.3 run`. **See:** a window with the app, the menu bar with its usual entries, the same size
   and place as last time after quitting and opening again.
5. Is the account still signed in that today's app had? **See:** yes, same theme and settings. The pages' address
   (`http://127.0.0.1:49201`) is the same, so their storage is too.
6. Play a book, jump, pause, close the window, click the Dock icon. **See:** sound from the right place, media keys work, the window returns.
7. Copy and paste in a text field with the keyboard, choose a file to upload, download one, open a link to another site.
   **See:** each works; the link opens in the browser.
8. Start the app a second time while it runs. Then, with it closed, `python3 -m http.server 49201 --bind 127.0.0.1` and start it.
   **See:** no second server and no blank window; with the port taken a message says so.
9. Update: build with VERSION `1.0.0` and choose "Check for Updates…" in the app's menu. **See:** the newest release is offered, brought, and
   shown. Once more with the network off after "Update": a message, and the old pages stay.
10. Going back: quit. In `~/Library/Application Support/OperaLibre/Web` empty `index.html` and write `1.0.1 test` into a file
    `.unconfirmed-frontend`, which is how a release looks that never started. Start the app and wait 15 seconds. **See:** "Update rolled back", and
    the pages from before.
11. Open today's app again. **See:** everything as before. Both read the same files.

## 4. The iPhone app: names, in the simulator

Start an iPhone simulator with the newest iOS.

12. `phone/build.sh /tmp/phone $REPO /tmp/web simulator roll-call`
    - It stops in `asserts.m`: a number or size in `phone/app` is wrong. The line names it. Correct both.
    - It stops in a Swift file: those files have never met a compiler. They only pass on; keep them that way.
    - It stops while linking, `Undefined symbols`: a framework is missing in `phone/tools/project.py`, or a C name is wrong.
    - Xcode cannot open the project: `phone/tools/project.py`. Its result was compared with today's project, but never read by Xcode.
    **See:** `Roll call: 0 wrong. Blood's timed waits are ours.` `cannot be checked` is no fault: Apple keeps some protocols to itself. Wrong names are corrected as in step 3, in `phone/app/ui.blood` and the
    files beside it. `find the system's function` means waits may last a second too long; look at how the app was linked.
13. The same on the oldest simulator Xcode offers from iOS 17 on. **See:** 0 wrong there too: names that came later are only asked for where they exist.

## 5. The iPhone app: use, in the simulator

If the app ends with `OperaLibre ends: trap: ...` in the console, one of Blood's own checks failed. The line names file and line.

`DEBUG=1 phone/build.sh /tmp/phone $REPO /tmp/web simulator run`. Safari's Develop menu can look into the page.

14. The start. **See:** the launch screen turns into the page without a white or black flash, first in light, then in dark appearance.
15. Connect to the test server, sign in. **See:** the shelf with covers. Close the app and start it again: still signed in.
16. The tabs. Tap each, scroll, open a book, go back, open a dialog. **See:** the bar as in today's app beside it, dimmed under a
    dialog, gone in the reader. Turn the simulator, and use an iPad too. **See:** no jump and no stretched picture during the turn.
17. Play. Pause, skip, change speed and volume boost, change chapters, wait for the end of a file. **See:** the next file follows without a gap.
18. The place. Play for a minute, note the time shown, kill the app from the app switcher. Start it. **See:** within a second or two of that
    time. Again with `xcrun simctl terminate booted com.donovanmontoya.operalibre`, and again with the server stopped before the kill.
19. The sleep timer, by minutes and by the end of a chapter. Save a clip and play its preview, close it. **See:** the book is where it was.
20. Download a book, close the app during it, wait, open it. **See:** it went on or goes on. Stop the server. **See:** the book plays and the reader opens.
21. Settings: another icon, a gift file made and opened again, a file added to the device library, sharing, a notification.
    `xcrun simctl openurl booted "operalibre://gift#..."` with the part after `#` of a real gift address, `operalibre://gift#...`. **See:** the gift screen, also when the app was not running.
22. The widgets: put both on the home screen. **See:** the book and its cover; a tap plays it. The streak counts after 30 seconds of listening.
23. CarPlay: in the simulator I/O, External Displays, CarPlay. **See:** three lists with covers, a tap plays and shows what is playing once, chapters
    and speed work, no server gives a message. Unplug and plug the display while it plays. **See:** the phone app shows the car's place.

## 6. A phone

24. `DEVICE=<name> phone/build.sh /tmp/phone $REPO /tmp/web phone roll-call`. **See:** 0 wrong.
25. Over today's app: install the store's version on this test phone, sign in to the test server, download two books, listen to
    different places in three, start a download and leave it unfinished, put both widgets on the screen, change the icon. Then `... phone run`.
    **See:** signed in, same places, same downloads playable without network, the unfinished one goes on, same icon, same widgets.
    This is the most important step of all. Then install the store's version over it: the same again.
26. Listen with the phone locked. The lock screen shows cover, title, place and works. Call the phone during a book. **See:** it pauses and
    goes on after the call. Pull the headphones out. **See:** it pauses. Another app plays. **See:** it pauses and stays so.
27. Listen locked for two hours, and once overnight with a sleep timer. **See:** no stop between files, no lost place, usual battery use.
28. "Resume my audiobook in OperaLibre" to Siri with the app closed. **See:** it plays without opening. With no book ever started: the sentence that says so.
29. A big download on Wi-Fi with the phone locked. Turn Wi-Fi off and on. Restart the phone in the middle. **See:** it completes after the app is opened.
30. A real car or a CarPlay unit, first with the app closed. **See:** step 23, and the place is right on the phone afterwards.
31. VoiceOver on the tab bar and the player, the largest text size, reduced motion. **See:** the same as in today's app.
32. A folding iPhone or its simulator with iOS 27.1 and Xcode 27.1: closed, half open, flat, turned, with the bar on either side.
    **See:** the rail clear of the camera and the fold, nothing under either. Without such a phone this stays unproven.

## 7. Before the store

33. `BUILD=<higher than the last one> phone/build.sh /tmp/phone $REPO /tmp/web archive`. **See:** no private names. Check the archive
    in Xcode's Organizer ("Validate App"). **See:** no complaint about private functions, the privacy file or the CarPlay right.
34. Xcode, Instruments: Leaks and Allocations while playing for ten minutes and opening the car's lists twenty times. **See:** a line that stays level.
35. The Mac app signed with `IDENTITY="Developer ID Application: ..."` and sent to Apple's notary. **See:** accepted.
