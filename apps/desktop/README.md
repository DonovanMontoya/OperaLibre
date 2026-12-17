# OperaLibre Desktop

Run `./script/run_desktop.sh --demo` from the repository root on macOS to try the
Rune interface with sample books. Omit `--demo` to connect to a server. Use
`--build-only` to build the app bundle without opening it.

## Checking web parity

The [inventory](parity.json) groups web modules and exported UI and API actions
by feature. Each group names passing Rust tests, describes missing native work,
or explains a platform difference. A partially implemented group has both
tests and a gap. Keep the gap until the remaining behavior works in Rune.

CI rejects new, removed or duplicated inventory entries that have not been
reconciled, and any listed test that did not pass. It lists known gaps and
changed web modules for review in the job summary. An edit inside a function
can change behavior without changing the inventory. Review the affected flows
and add a regression test or record the missing behavior.

Run the same checks locally from the repository root. The integration test
starts a temporary server on loopback with its own library and accounts.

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
