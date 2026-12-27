# Trade-offs, weak spots and gaps in the Android app's Blood port

"Today" is the app in `apps/web/android`. Everything below was seen on an emulator with Android 16 (2026-12-23). **No real
phone was used.**

| | Today (Java) | Blood |
|---|---|---|
| APK with the same React page | 8.03 MB | 6.08 MB |
| APK with the Blood page | | 6.98 MB |
| Java code | 9.45 MB | 8 KB |
| Cold start, middle of 4 | 2.4 s | 1.8 s |
| Memory | **92 MB** | 96 MB |

The emulator was busy and translated the ARM library, so the times are rough.

## Worse than today

- **Android 9 or newer.** Blood builds for nothing older. Today's app starts at Android 7.
- **Downloads need TLS 1.3.** Blood speaks nothing older; a server with only TLS 1.2 gets a clear message. The page itself
  goes through the web view and is not affected.
- Files are asked for uncompressed, so that every download can be counted and resumed. Ebooks travel a little larger.
- Eight Java classes stay, 148 lines: Android creates them by name or wants them as subclasses. They pass on what they hear.
- Blood asks the running system for its processor, which is wrong under translation. A small C function corrects it.
- `jni/` is a copy of Blood's own package and has to be kept in step with it.

## Different on purpose

- An answer without a length is refused, because nobody could tell whether it is whole.
- Exporting to Kobo no longer sends the sign-in to another address after a redirect.
- The page can reach the app's own files only. Removing `../files` is refused; today it deletes everything.
- **A failed check inside Blood ends the app,** as a Java error that nobody catches does. Left alone, a Blood library answers 0 and goes
  on without its state. Built with `TRIP=on` the app fails on purpose: `ends.py` sees it end with the guard, and saw it go on without.
- A damaged download queue is put aside and downloads go on.
- A finished download is announced at once, without first opening Android's alarm settings.
- A change of the system's colours does not restart the app.

## What was tested

| | Checks |
|---|---|
| `verify_downloads.py`: lies about length, cuts, redirects, full disk, kills, random faults | 154 to 184, by seed |
| `verify_boxes.py`: gifts, leases, records and bought books, 700 damaged archives | 909 |
| `same.py`: every plugin's answers beside today's app | 151 of 164 alike, 13 differ as above |
| `carry.py`: downloads behind other apps, killed, cancelled, without a network, and over an update from today's app | 27 |
| `hands.py`, `gift_phone.py`, `secure.py`, `lend.py` | 38, and 12 tricks refused |
| `libro_phone.py`: Libro.fm against a stand-in | 20 |
| `real.py`: the whole app with React's page and the Rust server | 7 |

All of the emulator's tests were repeated on 2026-12-26, after the download jobs had changed, the last change to the app. `carry.py`
ran in three parts, for want of memory. It failed twice before that, over a download job which an emulator that was cut off had
kept from an earlier installation; `emulator.sh` now leaves none behind.

`real.py` passes with the Blood page and the Blood server too, so that all three are Blood: it signs in, downloads a book, and
plays it with the network and the server gone.

## Not proven

- Any phone, any other version of Android, the makers' limits on background work, downloads of many hours.
- The real Libro.fm.
- An update signed with the key of today's app. The builds here carry a test key.
- A server that claims fewer bytes than it has. Nobody could notice that.

## Not done

- Gifts work, but stay switched off, as they are today.
- Nothing builds or ships this app yet.
- #781 (a resumed download is checked before it replaces a track) and #814 came to `main` on 2026-12-27 and were not looked at here yet.
