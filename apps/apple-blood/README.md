# OperaLibre's Apple apps in Blood

The Mac app (`mac`) and the iPhone app's native side (`phone`). Written and tested on Linux. Both build on a Mac and
know every name they ask of Apple. The iPhone app was used for an hour in a simulator without a fault; the Mac app was used by hand for a while. **On a real phone the names were checked and the app ran for a minute; nobody has used it there yet.** [CHECKLIST.md](CHECKLIST.md) says how to do that, in order.

Each app is two layers. Everything that decides, parses, stores or transfers is ordinary Blood with tests that run anywhere. The
layer towards Apple is thin: what it hears it passes on in one line, and what it is ordered to do it does.

| Folder | What it is | Runs here |
| --- | --- | --- |
| `shared/boxes`, `shared/downloads`, `shared/links`, `shared/trust` | gift archives, download queue, network, release signatures | yes |
| `shared/kit` | Objective-C classes, blocks and queues for Blood, and the roll call | its text parts |
| `mac/rules` | page server, releases, their signatures, update and rollback | yes |
| `mac/app` | window, menu, web view | no |
| `phone/sound` | the player: queue, clock, notes of the place, adoption, sleep timer, interruptions, clips | yes |
| `phone/car` | CarPlay's library, sessions, covers, streak | yes |
| `phone/loads` | download jobs and their policy | yes |
| `phone/tabs` | tab bar, rail and fold: where everything goes | yes |
| `phone/page` | every plugin as the web page sees it, files, gifts, Libro.fm, what `capacitor://localhost` answers | yes |
| `phone/app` | AVPlayer, MediaPlayer, CarPlay, UIKit, WebKit, URLSession, Keychain | loader queue tests only |
| `phone/swift` | what iOS starts by a Swift name, and what has no Objective-C name | no; `support.c` and `held.c` yes |
| `phone/trial`, `phone/unkind`, `mac/trial` | programs and stand-ins for the tests | yes |

`names.txt` in `mac/app` and `phone/app` lists every class, message and C name asked of Apple. `[not named in Swift]` marks those that
today's Swift does not mention, so nothing but memory speaks for them. The roll call checks all of them on a real device.

## Tests on Linux

`tools/run.sh` puts one command under a memory and processor cap. Two builds of this workspace must not run at once.
Give each build tool a fresh output directory, including when upgrading from a version without output markers. Relative paths
start where the command runs. On repeat builds `objects.sh` and `library.sh` check the directory against their previous file list.
The iPhone project generator replaces its entire `App`, `ResumeWidget`, `Swift` and `OperaLibre.xcodeproj` folders and keeps `lib`.

    python3 tools/test_outputs.py
    tools/run.sh blood test                   # the whole workspace, including the phone's loader queue
    tools/run.sh blood build mac/trial -o out/mactrial && python3 mac/test/verify_mac.py out/mactrial
    tools/run.sh blood build phone/trial -o out/phonetrial && node phone/test/verify_page.mjs out/phonetrial
    python3 tools/harm.py phone/test/harm_sound.py      # breaks the code on purpose; the tests have to notice
    cc -D_GNU_SOURCE -pthread -rdynamic phone/swift/support.c phone/swift/support_test.c -ldl -o out/support && out/support
    tools/run.sh phone/test/held_test.sh                                        # the app ends when Blood refuses a call
    tools/run.sh tools/objects.sh macapp.main aarch64-apple-darwin out/mac      # translates and compiles, links nothing
    tools/run.sh tools/library.sh ios-arm64 out/library                         # the iPhone library as Xcode would get it

## Why some of it is Swift

- `AppDelegate`, `SceneDelegate`, `CarPlaySceneDelegate`: iOS finds them by name and keeps those names with every saved window.
- The shortcut: Xcode reads App Intents out of Swift sources. The widgets are SwiftUI, copied unchanged from `apps/web/ios`.
- `WidgetCenter` has no Objective-C side.
- `Fold.swift`: the folding iPhone's functions of iOS 27.1, whose Objective-C names were not known here.
- `support.c`: three functions of Apple's that Blood's runtime calls and the App Store forbids, made of public ones.
- `held.c`: everybody calls Blood through it. In a library Blood refuses a call whose check fails, answers 0 and lets the program go on. With half
  of its state gone the app would play on and note no place, so it ends there instead, as the Swift app did, and starts from the last note.
- `asserts.m`: holds every number and size that Blood was told by hand against Apple's headers. Nothing of it ends up in the app.
