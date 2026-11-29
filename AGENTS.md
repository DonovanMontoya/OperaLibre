# OperaLibre

Guidance for coding agents and automated tools working in this repository.
Human contributors should start with [CONTRIBUTING.md](CONTRIBUTING.md); the same
expectations apply to agent-authored changes.

OperaLibre is a private, self-hosted audiobook server: a Rust `axum` API, a
React/Vite web frontend, and native clients that package that frontend. Read the
code and docs relevant to the requested change; a full repository tour is
unnecessary.

## What we never compromise on

1. **Listening progress is sacred.** A lost or reset position is the worst bug
   this project can ship. See [Playback progress](#playback-progress).
2. **Private and self-hosted.** Readers' libraries, accounts, and listening
   history stay on their own server. No telemetry or analytics, no new
   outbound connections without a reason the owner can see, and optional
   integrations (Audible and Libro.fm) stay optional.
3. **Runs on modest hardware.** Home servers are often a NAS, a Raspberry Pi, or
   an old laptop. Watch payload sizes, scan cost, memory, and needless
   re-renders; UI animations must not repaint continuously.
4. **Works from anywhere the owner allows.** Loopback, plain HTTP on a home LAN,
   Tailscale, and HTTPS behind a reverse proxy are all real deployments, and the
   phone apps keep working offline with downloaded books.
5. **Every surface.** Web, iPhone (including CarPlay), Android, macOS, and
   third-party clients using the Audiobookshelf-compatible API or OPDS all
   depend on this server.

## Approach

Prefer simple systems and the smallest change that makes the correct behavior
unsurprising. Do not keep complexity just because it exists, and do not add
machinery because it looks architecturally impressive. Measure twice, cut once,
and fight scope creep: honor the requester's intent minimally and realistically.

Treat this file as good defaults, not scripture; the developer directing you can
override it. If a rule here fights the task in front of you, say so plainly and
get a human decision before breaking it.

## Glossary

- **Owner / administrator / reader** — account roles; see `docs/users.md`.
- **Library** — the audiobook folder at `library_root`.
- **Book** — one title on disk; **work** — the same book across editions, rips,
  and ISBNs, which carries reading history between copies.
- **Companion** — an EPUB, PDF, or text file read alongside the audio.
- **Sync map** — sentence timings for follow-along reading.
- **Data dir** — server state: SQLite database, users, progress, and Audible
  account data (`data/` by default).

## The three ways to hurt yourself

1. **Killing by pattern.** Never `pkill -f`, `killall`, or kill a PID found by
   matching a name or path. Other checkouts, worktrees, and the developer's own
   OperaLibre may be running on this machine. Kill only a PID you captured when
   you started the process, or the owner of your port after confirming it runs
   from your checkout.
2. **Touching real data.** The developer's `data/`, `server.config`, and library
   are live user data, and the data dir can hold Audible credentials. Read or
   copy from them; never delete, rewrite, restore, or migrate them in place, and
   never point an experimental server at a real library with write features
   (uploads, deletions, imports, MP4 conversion). Use a scratch data dir and
   library instead — see [Test data](#test-data).
3. **Baking in origins.** Leave `VITE_API_BASE` unset for development and
   packaged builds. Development is single-origin through the Vite proxy, and the
   native apps choose their server at runtime; a baked-in `localhost` address
   silently breaks every other device.

## Repository map

| Area | Start here |
| --- | --- |
| API, streaming, scanning, progress sync | `apps/server` (Rust) |
| Web UI and shared Capacitor frontend | `apps/web` (React/Vite) |
| iOS and Android shells | `apps/web/ios`, `apps/web/android` |
| macOS host app | `apps/macos`, `Package.swift` |
| Background launcher and updater | `apps/launcher` (Rust) |
| Follow-along sync add-on | `addons/readalong-sync`, `script/follow-along` |
| Build, packaging, and test scripts | `script/`, `release/` |
| Documentation site | `docs/` (Jekyll) |
| CI and release automation | `.github/workflows/` |

## Setup

Requires Node.js 22.12+ and Rust 1.89 or newer. Install with `npm ci` from the
checked-in lockfile.

`server.config` is local and gitignored. If it is missing, copy
`server.config.example` and set `library_root`; never overwrite an existing one.
To run a server against scratch state, write a separate config outside the
checkout that sets `library_root`, `data_dir`, and a free `port`, and point
`OPERALIBRE_SERVER_CONFIG` at it. Values in a config file take precedence over
`OPERALIBRE_LIBRARY` and `OPERALIBRE_DATA_DIR`, so those variables alone do not
isolate a server started beside an existing `server.config`.

- `npm run dev` — server and web dev server together.
- `npm run testenv` — the same against a ready-made test library and accounts.
- `npm run typecheck` — Rust and TypeScript type checks.
- `npm run build` — release server, launcher, and web build.
- `npm run build:android`, `npm run build:ios`, `./script/build_and_run.sh` —
  native builds. Run `npm run sync:android` / `npm run sync:ios` after frontend
  changes that must reach a native build.

Stop what you started, by the PID you tracked.

## Cursor Cloud specific instructions

Cloud Agent images ship Rust 1.83. This repository needs Rust 1.89 or newer
(`edition = "2024"`). Environment install selects the rustup stable toolchain
with rustfmt and clippy, runs `npm ci`, fetches the server and launcher
crates, and builds the debug server. Node.js 22 and ffmpeg are already on
the image; `npm run testenv` uses ffmpeg to generate its library.

Boot runs `npm run testenv` when that environment is not already answering.
The web app is <http://localhost:5197>, signed in as the owner. The API is
<http://127.0.0.1:4957>. Accounts, the generated library, and `server.config`
live in `~/.operalibre-testenv`, outside the checkout. A second `npm run
testenv` exits while one is up. `npm run dev` is a separate pair (server port
4920, web port 5173) and reads a checkout `server.config` when one exists.
Test account passwords are in [CONTRIBUTING.md](CONTRIBUTING.md).

## Hit every surface

The most common defect is a change that works on the path you tested and is
missing everywhere else. Before calling work done, walk this list and say which
entries applied:

- **Entry points.** Behavior reachable from the player is often also reachable
  from the library, book details, administration, the mini player, the
  companion reader, and lock-screen or CarPlay controls.
- **Clients.** Web, iPhone, Android, and macOS share the React frontend but have
  native code for downloads, background audio, media sessions, and CarPlay.
- **Library modes.** The apps also run an offline demo and use a device-only
  library. Decide per mode, even if the answer is "not supported".
- **External APIs.** Server changes can affect the Audiobookshelf-compatible
  API, OPDS, and `docs/api.md` consumers.
- **Roles.** Check owner, administrator, and reader permissions, including what
  a reader must not see.
- **Reverse states.** If you added a way in, add the way out and a way to see
  it: download and remove, request and cancel, hide and unhide.
- **Connection modes.** Loopback, LAN HTTP, Tailscale, HTTPS proxy, offline, and
  a server that disappears mid-session behave differently.
- **Docs.** Check whether the change makes existing guidance inaccurate.

## Test data

An empty library is a weak test. Build a scratch copy instead of using live state:

- For checking a change by hand, or showing it to the developer, use
  `npm run testenv` (see the Test environment section of CONTRIBUTING.md)
  instead of building a new server. It keeps one environment with fixed
  accounts between runs; reuse it, and `--reset` only when its state gets in
  the way.
- Decide whether the change touches signing in: the sign-in page, sessions,
  setup, passwords, or sign-out. If it does not, hand over an environment that
  opens already signed in (the default, or `--as reader` for reader
  permissions) and do not ask the developer to sign in. Use `--login` and share
  the test credentials only when signing in is part of what is being tested.
  A frontend you start yourself, such as one shared over Tailscale, gets the
  same treatment by passing a test session in `OPERALIBRE_DEV_SESSION_TOKEN`.
- Use a small folder of real or generated audio as the library; the lifecycle
  suite in `apps/web/test/lifecycle` shows how disposable fixtures are built.
- To start from real state, snapshot the database with SQLite's `VACUUM INTO`,
  which is safe while a server has it open:

  ```bash
  mkdir -p /tmp/ol-scratch/data
  sqlite3 "file:data/operalibre.db?mode=ro" "VACUUM INTO '/tmp/ol-scratch/data/operalibre.db'"
  ```

  A plain `cp` of a live WAL database is a corrupt copy.
- Copy the JSON state files you need alongside it. Leave out Audible account
  data unless the flow under test needs it.
- Copy in, never symlink. Data flows one way: into your scratch space, never back.

## Audio while testing

Nobody should have to listen to the demo audiobook. Unless the sound itself is
under test (output routing, ducking, interruptions, a sound-only bug), keep
playback silent but real: audio still goes to an output, so position, progress
sync, and media-session behavior are exercised, and you verify them from the
player clock and the server, not by ear.

- **Browsers you drive:** launch with `--mute-audio`
  (`chromium.launch({ args: ['--mute-audio'] })`). Media elements keep playing
  and advancing while muted.
- **Android emulator:** start it with `-no-audio`, which gives the guest a
  dummy audio device.
- **iOS Simulator and physical devices:** the simulator plays through the Mac's
  output. Send that to a silent virtual output device if one is installed;
  otherwise mute the Mac before starting playback, and mute a physical device.
  Read the prior state first (`osascript -e 'output muted of (get volume
  settings)'`) and put it back when you finish.
- If a screen can be checked paused, do not start playback at all.

## Validation

`.github/workflows/ci.yml` is the source of truth for required checks. Start with
the smallest proof that the change works, then run the checks for the areas you
changed, fix failures your change caused, and rerun them.

- Rust (`apps/server`, `apps/launcher`): `cargo fmt --check`,
  `cargo clippy --locked --all-targets -- -D warnings`, and
  `cargo test --locked`, each with `--manifest-path` for the affected crate.
- Web: `npm run lint -w @operalibre/web`, `npm test -w @operalibre/web`, and
  `npm run build -w @operalibre/web`.
- Packaging, launcher handoff, native, lifecycle, follow-along, and performance:
  use the matching scripts and CI jobs when those behaviors change. See
  `docs/lifecycle-testing.md` and `script/performance/README.md`.
- Documentation-only changes do not require rebuilding clients.

Test meaningful logic and observable behavior. Do not add tests that only mirror
the implementation or assert that a callback was wired. Wait on real conditions,
not sleeps; a test that needs a longer timeout to pass is wrong.

When reporting results, say which checks ran and where: local command, browser,
simulator, physical device, or remote CI. Do not describe a change as ready to
merge based on a passing subset of checks.

## Code Review Rules

When reviewing a pull request, read and follow `REVIEW.md`.

## Project invariants

### Playback progress

When changing playback, progress, or sync, preserve:

- restoration of position from book-list summaries;
- retries after a failed progress fetch;
- pending-seek targets in persisted state;
- the guard against writing progress before playback is touched.

Opening and closing a book must never reset another device's position or write an
uninitialized 0:00. Exercise the affected failure path, not only the happy path.

### Read-along mapping revisions and recovery

When changing alignment or preparing a release, decide whether existing maps
would benefit enough from regeneration to recommend remapping. The decision is
explicit; a release or dependency version bump alone is not a reason to remap.

- `MAPPING_REVISION` in `apps/server/src/alignment/mod.rs` is the remapping threshold.
  Increment it only for an intentional remapping recommendation, and explain
  the improvement in the release notes. Do not reset it or derive it from an
  application or add-on version. Ordinary releases leave it unchanged.
- New maps carry that value as `mappingRevision`. Older generated maps (missing
  revision means 0) show **Outdated map** and become eligible for an enabled
  nightly sweep. Existing maps remain usable; current maps and external maps
  without OperaLibre's generator provenance are not expired.
- `SYNC_MAP_VERSION` describes the JSON format, not mapping quality. The version
  in `addons/readalong-sync/package.json` controls publishing the separate
  runtime package. Neither replaces `MAPPING_REVISION`; a server-side alignment
  improvement can warrant remapping without changing the add-on package.
- Preserve the durable `sync-jobs.json`, `sync-schedules.json`, and
  `sync-sweep.json` stores across upgrades. Queue recovery retains job IDs and
  resumes interrupted books from the last completed chapter or track after the
  library and runtime are ready. An unfinished section repeats; paused jobs
  stay paused. Preserve `sync-checkpoints/` alongside the queue. Changed inputs
  or alignment settings invalidate checkpoints; recognition windows are not saved.
  Server updates stop workers before launching the updater, save the queue for
  automatic recovery, and preserve manual pauses. Failed/cancelled preparations
  release update exclusion and resume interrupted work on the current server.
- For a revision change, verify that older generated maps become outdated,
  current maps stay current, remapping clears the badge, and nightly batches
  include outdated maps while respecting the saved limit. Keep
  `docs/using-operalibre.md` and `docs/api.md` accurate when these contracts change.

### Versions

There are two version lines, and they are independent of each other:

- **Server line**: the server and launcher crates (and their lockfiles). It
  follows the stable release tags, such as `0.5.6`; nightlies between releases
  are `0.5.7-nightly.<date>.<run>`. Release builds take their version from the
  tag (`OPERALIBRE_VERSION`), which also stamps the web bundle, so the crate
  version only shows in source builds. Keep it at the latest stable release.
  The macOS app is on this line too: `script/build_and_run.sh` stamps the
  server crate's version into its bundle.
- **App line**: the iOS and Android apps, versioned for the stores (iOS 1.3.1
  is the confirmed App Store release; the in-tree app line is 1.3.2). iOS and Android share
  one build number. Android's `versionCode` is
  `major·1000000 + minor·10000 + patch·100 + build`, so it rises across builds
  and versions.

The read-along add-on is published separately and keeps its own version.

Change versions only with `node script/version.mjs`, never by editing
`Cargo.toml`, `build.gradle`, or the Xcode project by hand:

- `set server X.Y.Z` after a stable release, so source builds report it. It is
  not needed before a release, and it doesn't block one.
- `set app X.Y.Z` for the next app release. It only accepts a version above the
  current one and restarts the build at 1.
- `build` raises the app build number for another upload of the same app
  version (`build 4` sets it to 4). It works on any branch, including test
  builds for TestFlight. The stores need each upload's number above the last
  one, so if a build was uploaded from a branch that isn't merged, pass the
  next number explicitly.
- `check` verifies each line agrees with itself; CI runs it.

Record each shipped app build as **version (build)** in `docs/ios-changelog.md`.

### Configuration compatibility

New `server.config` keys need safe defaults so existing installs keep working.
Document them in `docs/configuration.md` and update the packaged defaults in
`release/combined.config` when relevant.

### API compatibility

Third-party clients build against the server API and its
Audiobookshelf-compatible and OPDS endpoints. Avoid breaking response shapes;
update `docs/api.md` and `docs/client-compatibility.md` when behavior changes.

## Code conventions

- Match the style, naming, and comment density of the surrounding code.
  Comments explain how something is used or why it is unusual, not what each
  line does.
- Keep changes scoped to the task; do not reformat or refactor unrelated code.
- Behavior changes ship with focused tests for that behavior.
- Do not commit secrets, local config, libraries, or generated output
  (`server.config`, `data/`, `output/`, `dist/`).

## Documentation

`docs/` is the published user site. Write it for people running and using
OperaLibre, in the product's voice, without contributor tooling or
implementation detail.

- Update the relevant section when how to use, configure, or install something
  changes. A small UI tweak does not need a docs entry, and a new control does
  not need its own page.
- Explain what a feature does, how to start, and anything unintuitive; do not
  describe every button or UI state.
- When behavior changes, rewrite the affected text; do not append a second
  account of the new behavior.
- Implementation reasoning belongs in a code comment near the code. Readers of
  the source do not need a narrated tour of it.

## Plans and work artifacts

Do not commit implementation plans, research notes, scratch scripts, or PR-only
screenshots. Keep temporary material outside the checkout. The merged PR is the
record of the work.

## Version control and pull requests

Use Git for all version-control operations, including staging, commits, branches,
worktrees, fetches, and merges.

- Do not push branches or open PRs unless the developer asks you to.
- Branch names use a `feat/`, `fix/`, `chore/`, or `docs/` prefix and a short
  description.
- Commit messages and PR titles use the same conventional prefix, in plain
  language: `fix: sleep timer survives track changes`.
- One concern per PR. If the description needs "also", split it.
- PR body: the problem in a sentence or two, how you fixed it, and how you
  tested it, following the pull request template.
- Visible changes need before/after screenshots; motion, gestures, and playback
  timing need a short recording. Upload them to the PR, not the repository. If
  you cannot capture them, say so in the PR.
- Disclose AI assistance in every PR's "AI assistance" section. Name the tools
  and models used when known and briefly describe their role, or write "None"
  if no AI tools were used. Do not add session links. Human contributors remain
  responsible for reviewing and testing every change they submit.
- Reserve `Co-Authored-By:` trailers for real human collaborators. AI agents,
  tools, models, and providers must not be listed as commit authors, committers,
  coauthors, or repository contributors.
- Commit as the developer you are working for, using the checkout's configured
  Git name, email, and signing key. Never commit as an agent identity such as
  `Claude <noreply@anthropic.com>`, Codex, or a model name. Some hosted agents
  commit under their own identity by default; before you push, check
  `git log --format='%an <%ae> / %cn <%ce>'` and redo any commit that shows one.
- Leave tool footers and session links out of commits, PR bodies, and PR or
  review comments: no "Generated with Claude Code", "Generated by Claude
  Code", Codex task links, or similar. The "AI assistance" section is the only
  place AI involvement is recorded.
- Never disable commit signing or change the configured author to get past a
  prompt; report the blocker instead.
- When addressing review: verify each finding against the source, fix real ones,
  and reply with a reason when dismissing one.

## Maintainers

These apply only to maintainers with write access.

- Merge PRs with merge commits (`gh pr merge N --merge`).
- Before version bumps or releases, apply [Read-along mapping revisions and
  recovery](#read-along-mapping-revisions-and-recovery); state any remapping
  recommendation in the release notes.
- Releases: dispatch `.github/workflows/release.yml` from `main` with a blank
  `tag` (the workflow picks the next patch) and notes written from the actual
  diff since the previous release, passed as a file or structured input. Use an
  explicit tag only for a rebuild or deliberate version jump. The source commit
  must be in `origin/main`. The release stamps its tag into the server and web
  builds; the native apps are versioned separately (see [Versions](#versions)).
  Follow the run to completion and verify the published release and assets.
  Afterward, run `node script/version.mjs set server <tag>` in a follow-up PR
  to main. A
  `docs/**` push to `main` redeploys the docs site.

## Agent skills

### Animatic

The animatic skill's voice, renderer, style and stitcher. See `docs/agents/animatic.md`.

### Verify progress replay

Model-check offline progress replay with TLA+ when changing it. See `docs/agents/verify-progress-replay.md`.
