# OperaLibre Desktop

Run `./script/run_desktop.sh --demo` from the repository root on macOS to try the
Rune interface with sample books. Omit `--demo` to connect to a server. Use
`--build-only` to build the app bundle without opening it.

## Using the Mac app

Use Settings to switch between saved servers, Jellyfin and **On this Mac**.
Local import accepts one book at a time. Select its audio tracks together with
an optional reading file. When only one server edition matches, its book page
also offers the local reading file.

Open a private gift link or paste it under Book gifts in Settings. Preview
the sender and contents before accepting. Open the same link again to resume
an interrupted transfer. Accepted books appear in **On this Mac**.

The reader streams EPUB chapters and illustrations where the server supports
it and can follow the narration across chapters. Choose **Publisher page**
on supported fixed-layout pages to view images
and captions at their declared positions. Switch back to reflow for notes and
Follow Along. Complex style rules, nested layouts and embedded fonts can look
different from the web reader.
Video export for the year in review uses a local FFmpeg build with libx264.

## Checking web parity

The [inventory](parity.json) groups web modules and exported UI and API actions
by feature. Each group names passing Rust tests, describes missing native work,
or explains a platform difference. A partially implemented group has both
tests and a gap. Keep the gap until the remaining behavior works in Rune.

CI rejects new, removed or duplicated inventory entries that have not been
reconciled, and any listed test that did not pass. It lists known gaps and
changed web modules for review in the job summary. Device and live service
checks are listed separately. They cannot substitute for a passing test.
An edit inside a function
can change behavior without changing the inventory. Review the affected flows
and add a regression test or record the missing behavior.

Run the same checks locally from the repository root. The integration test
starts a temporary server on loopback with its own library and accounts.
Install FFmpeg with libx264 and ffprobe for the video export test.

```sh
set -eo pipefail
npm ci
cargo build --locked --manifest-path apps/server/Cargo.toml
log=$(mktemp)
cargo test --locked --manifest-path apps/desktop/Cargo.toml -- --include-ignored --format pretty | tee "$log"
node --test apps/web/lint/desktopParity.test.mjs
node apps/web/lint/desktopParity.mjs "$log"
```

Append `--strict` to the last command to fail on any known gap. A passing
inventory check alone cannot establish full behavioral parity.
