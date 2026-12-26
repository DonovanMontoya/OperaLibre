# Trade-offs of the tools in Blood

## Measured

On the same machine, two processors, middle of 9 to 31 runs.

| | Node or Python | Blood |
| --- | --- | --- |
| `version check` | 37 ms, 46 MB | 1.4 ms, 4 MB |
| Laying out a package with 400 web files | 238 ms, 70 MB | 88 ms, 16 MB |
| Signing four packages, 240 MB | 659 ms, 89 MB | 617 ms, 5 MB |
| The test environment from nothing | 89 s | 64 s |
| The website: a small part of a 3 MB file | 1.4 ms, 106 MB | 0.3 ms, 13 MB |
| What has to be installed | Node, Python | one file of 3.6 MB, nearly half of it for HTTPS |
| Source | 4,570 lines, 204 KB | 5,000 lines, 302 KB |

## Worse

- **More source.** Every function says which parts of the system it touches and how it can fail.
- The program has to be built, which takes a minute, and Blood has no compiler for Windows or Macs. `script/` runs as it is.
- **`com-operalibre-site/public/app.js` stays JavaScript.** Its 61 lines only call the browser. Blood reaches a browser through
  JavaScript, and that would be longer than the script. `demo-source/capture-desktop.mjs` stays as well: it drives Playwright.
- **`script/ci/link_blood.py` stays Python.** It makes the Blood programs for the machines Blood has no compiler on, so it has to
  run where there is none.
- Archives (`package-addon`) are the same for the same files, but a little larger than Python's.

## Different on purpose

- `version set server` also works when the version in the source is not X.Y.Z. The original stops with an error of its own.
- `version build` refuses `+9`, `1e1` and `0x10`, and a project whose build is no whole number. The original reads them as numbers.
- Texts that are cut to a length never end in half a sign, such as half an emoji.
- A package is refused before the folder is emptied when an option is missing or `--web` is no folder, and it never holds links.
- `publish` looks for the packages before it puts a tag on GitHub, not after.
- `signing` takes base64 only as it is defined, and refuses a manifest with anything but whole signatures among the signatures, as installations do. A change
  of keys that is not JSON is passed over, as installations do; the original stops there.
  It does not sign a root whose version is `5.0` or `-1`: the original does, and no installation can read it.
- `performance run` leaves no empty folder behind when the commit is unknown, and always ends with 1 when a step failed.
- `release-notes` sends its key to the API over HTTPS only. For tests, `ANTHROPIC_BASE_URL` can name a server on 127.0.0.1.
- `gift-android` takes a relative path to the Android kit.
- `gift-broker` refuses a `wrangler.toml` where the quotes of the name are closed in a later line. That is no TOML; the original reads on.
- `site map` leaves out a word that ends before it begins; the original gives it a length below nothing.
- `site library` fetches a recording again when the last download was cut off. The original takes the half for the whole.
- `ios-tests` and `performance ios` also take their simulator away when they are ended from outside, not only after Ctrl-C.
- `performance ios` reads the results after its simulator is gone.
- What is said when a file or program is missing is worded differently.

## Faults in the originals that were left as they are

- `package_release.mjs` empties the output folder and only then notices that `--launcher` is missing.
- `package_release.mjs` keeps the rights of the folders it copies, so a package made on a machine with loose settings has folders
  that a group may write to. The Blood version makes them with the usual rights.

## Not tested well

- **Never on GitHub.** `gh`, `git push` and the API are stand-ins in every test. HTTPS was tried with a server and certificates of
  our own.
- Never with the real signing key, and never in a workflow.
- Windows and Macs: only Linux has run it. The paths for the other two are written and not tried.
- **`app`, `ios-tests`, `performance ios`, `gift-ios` and `export-compliance` never ran on a Mac.** They were compared with
  stand-ins for Apple's programs: these got the same orders, and the Xcode projects and the app's Info.plist are the same to
  the byte.
- The website's browser test passes against `site serve` in Chromium, at the size of a desktop and of a phone. WebKit does not
  start on the machine it was tried on, with either server.
- `gift-android`, `chapter-reader` and `packaged-web` were compared with stand-ins for `cargo`, `rustup` and `npm`.
- **One refusal that was never explained.** In one run of `verify_dev.py`, on a busy machine, at least one of 240 requests sent 120 at a
  time through `tools testenv` was not answered with 200; the check did not say which status it was. It did not happen again
  in three more ways of asking and two whole runs, over 50,000 requests. The server itself refuses a listing that has waited 30
  seconds, and `tools` gives up on a server that takes 5 seconds to accept; which one it was is not known. The check now
  prints the status and the words.
