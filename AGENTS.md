# OperaLibre

Audiobook server (`apps/server`, Rust), web/Capacitor frontend (`apps/web`, iOS/Android shells under `apps/web/{ios,android}`), macOS host (`apps/macos`), launcher (`apps/launcher`), read-along add-on (`addons/readalong-sync`).

Folders ending in `-blood` are a second version of these in the Blood language, an experiment that no release contains. Changes to the originals don't have to be made there. Each has a `TRADEOFFS.md` with what differs and what is not tested.

## Safety

- Never kill processes by name/pattern (`pkill -f`, `killall`); only kill PIDs you started.
- Never modify live `data/`, `server.config`, or user libraries; use `npm run testenv` or a scratch `OPERALIBRE_SERVER_CONFIG`.
- Do not push or open PRs unless asked; keep scratch files outside the checkout.

## Sharing compute

- For browser fixture work, use `npm run test:lifecycle:browser -- <spec> --workers=2` during iteration. Run `npm run test:lifecycle` for changes that need the real server or both projects.
- When agents share a machine, assign one owner per expensive build or suite. Report the revision, local changes, command and result before handing off so others can reuse matching results. Checkpoint findings before long runs.
- For bulk CI log analysis, reuse a client, cache completed job IDs outside the checkout, and start with one request at a time when memory is tight. Resume missing jobs after an interruption.

## Checks

- Server/launcher: `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` (`--manifest-path apps/server/Cargo.toml`)
- Web: `npm run lint -w @operalibre/web`, `npm test -w @operalibre/web`, `npm run build -w @operalibre/web`
- Progress saves: also `npm run test:tear -w @operalibre/web` (needs Bun; about a minute; not in CI) after changing `useProgressSync`, `useCarPlay`, `usePlaybackRestore`, `useLibrary`, `reliability.ts` or `apps/server/src/progress.rs`. The model ports the save rules from `progress.rs` by hand, so change both together. Turn a real failure into a plain test in `progressReconciliation.test.ts`.
- Invariants: `python3 script/ci/check_repo_invariants.py`
