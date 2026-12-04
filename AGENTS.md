# OperaLibre

Audiobook server (`apps/server`, Rust), web/Capacitor frontend (`apps/web`, iOS/Android shells under `apps/web/{ios,android}`), macOS host (`apps/macos`), launcher (`apps/launcher`), read-along add-on (`addons/readalong-sync`).

## Safety

- Never kill processes by name/pattern (`pkill -f`, `killall`); only kill PIDs you started.
- Never modify live `data/`, `server.config`, or user libraries; use `npm run testenv` or a scratch `OPERALIBRE_SERVER_CONFIG`.
- Do not push or open PRs unless asked; keep scratch files outside the checkout.

## Checks

- Server/launcher: `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` (`--manifest-path apps/server/Cargo.toml`)
- Web: `npm run lint -w @operalibre/web`, `npm test -w @operalibre/web`, `npm run build -w @operalibre/web`
- Invariants: `python3 script/ci/check_repo_invariants.py`
