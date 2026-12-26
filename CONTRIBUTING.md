# Contributing to OperaLibre

Thanks for your interest in improving OperaLibre. Bug reports, fixes, docs
improvements, and features are all welcome.

## Before you start

- **Bugs:** search existing issues first. A good report includes your OperaLibre
  version, server OS, the client (web browser, iPhone, Android, macOS, or a
  third-party app), steps to reproduce, and relevant server logs.
- **Private support and beta feedback:** email
  [operalibre@agentmail.to](mailto:operalibre@agentmail.to). Use GitHub Issues
  when the report or discussion can be public.
- **Features and larger changes:** open an issue to discuss the approach before
  writing a lot of code, so your work fits the project's direction.
- **Security issues:** do not open a public issue. Report privately through
  [GitHub security advisories](https://github.com/DonovanMontoya/OperaLibre/security/advisories/new).

## Development setup

You need Node.js 22.12+, Rust 1.89 or newer installed with rustup, and a folder with a few audiobook files.

```bash
git clone https://github.com/DonovanMontoya/OperaLibre.git
cd OperaLibre
npm ci
cp server.config.example server.config
# edit server.config: set library_root to your audiobook folder
npm run dev
```

The web build compiles the device chapter reader to WebAssembly and installs the Rust target on first use.

Open <http://localhost:5173> and create the first administrator account. See the
[README](README.md#build-and-run-from-source) for native app builds and
[Configuration](docs/configuration.md) for every option.

Native app builds use rustup to compile the gift archive validator for each target architecture. Android uses NDK 27.3.13750724.

| Area | Location |
| --- | --- |
| Server (Rust/axum) | `apps/server` |
| Web app and shared mobile frontend (React/Vite/Capacitor) | `apps/web` |
| macOS host app | `apps/macos` |
| Launcher and updater | `apps/launcher` |
| Documentation site | `docs/` |
| Shared Rust crates (M4B chapter reader, gift archive validator, PDF inspector) | `crates/` |
| Follow-along sync add-on | `addons/readalong-sync` |
| Book gift broker (Cloudflare Worker) | `share-broker/` |
| Website (operalibre.com) | `com-operalibre-site/` |

### Test environment

For trying a change without your own library, `npm run testenv` runs your
checkout against a ready-made environment: about fifty generated audiobooks,
fake Audible and Libro.fm accounts under Get books, and two accounts with
fixed passwords. It opens already signed in as the owner.

| Account | Password | Role |
| --- | --- | --- |
| `owner` | `operalibre-test` | Owner |
| `reader` | `operalibre-test` | Reader who asks before getting Audible books |

The first run builds it in `~/.operalibre-testenv` (needs `ffmpeg`); later runs
reuse it, so sign-ins and anything you changed carry over. Open
<http://localhost:5197>.

- `npm run testenv -- --as reader` signs in as the reader instead.
- `npm run testenv -- --login` shows the sign-in page, for testing signing in.
- `npm run testenv -- --reset` deletes the environment and builds a fresh one.
- Set `OPERALIBRE_TESTENV_DIR` to keep it somewhere else.

Only one test environment runs at a time. Audible is unavailable on Windows.

## Making a change

1. Create a branch named with a `feat/`, `fix/`, `chore/`, or `docs/` prefix,
   for example `fix/sleep-timer-reset`.
2. Keep the change focused: one concern per PR. If the description needs
   "also", split it. Unrelated refactors and formatting belong in a separate PR.
3. Add or update tests for behavior changes.
4. Update the docs in `docs/` when you change behavior, configuration, or setup.
   New `server.config` options must have safe defaults so existing installs keep
   working.
5. Use conventional commit messages: `fix: keep sleep timer across track changes`.

Use Git for version control.

### Playback progress

Listening position is the data users care about most. If you touch playback,
progress, or sync, make sure that opening and closing a book never resets
another device's position or saves 0:00, and test what happens when the network
or server fails mid-session. [Lifecycle testing](docs/lifecycle-testing.md)
covers the automated browser checks for this.

## Checks

CI runs the jobs in [`.github/workflows/ci.yml`](.github/workflows/ci.yml). Run
the ones for the parts you changed before opening a PR:

```bash
# Server (repeat with apps/launcher/Cargo.toml for launcher changes)
cargo fmt --check --manifest-path apps/server/Cargo.toml
cargo clippy --locked --all-targets --manifest-path apps/server/Cargo.toml -- -D warnings
cargo test --locked --manifest-path apps/server/Cargo.toml

# Web
npm run lint -w @operalibre/web
npm test -w @operalibre/web
npm run build -w @operalibre/web

# Repository invariants (every PR)
python3 script/ci/check_repo_invariants.py
```

To test EPUB parsing or speech alignment without compiling the HTTP server, run
`cargo test --locked --manifest-path apps/server/Cargo.toml -p operalibre-alignment`.
Use `-p operalibre-audio` for MP4 conversion and AAC packet streaming,
`-p operalibre-sharing` for WebRTC, signaling and transfer tests, or
`-p operalibre-http-client` for outbound TLS. Omit `-p` to include the server
and its end-to-end sharing and recovery tests.

Native, packaging, lifecycle, and performance changes have their own scripts; see
[lifecycle testing](docs/lifecycle-testing.md) and the
[performance suite](script/performance/README.md). Docs-only changes don't need
client builds.

### Measuring Mac runner queues

CI uses GitHub's standard `macos-15` runners by default. To compare providers,
a maintainer can set the Actions repository variable `OPERALIBRE_CI_MAC_PROVIDER`
after approving the provider, enabling its GitHub integration for this repo
and setting a spending limit. These runners can incur charges on public repos.
Check the provider's fork and spending controls before enabling it.

| Value | Runner for Apple, simulator and BookPlayer jobs |
| --- | --- |
| `depot` | `depot-macos-15` |
| `blacksmith` | `blacksmith-12vcpu-macos-26` |
| Unset or unrecognized | GitHub `macos-15` |

Fork PRs use GitHub in this workflow. Release jobs are unchanged. Check the
available Xcode and iOS runtime together, especially on macOS 26. A recognized
label without an available runner can leave a job queued. Delete the variable
to restore GitHub for new runs.

Compare the same revision with each provider. Record the delay from check
selection finishing to each Mac job starting, execution time, total CI elapsed
time, failures and cost. Compare medians and slow runs under similar load
and separate warm and cold caches. A speedup in the Mac jobs only matters
for feedback if it moves the last required check.

## Pull requests

Fill in the pull request template. In particular:

- **Describe what changed and why**, and link the issue it addresses.
- **Say how you tested it** — which commands you ran and on which clients
  (browser, iOS simulator, Android emulator, physical device).
- **Include before and after screenshots for any visible change.** Put them side
  by side in the template's table. Capture the same screen and state in both,
  and include mobile widths or native clients if the change affects them. A
  short screen recording is better for animations, gestures, and playback
  behavior. Drag them into the PR description rather than committing them.
  Crop out or blur personal library contents, server addresses, and account
  names.
- **Check every surface the change touches.** A feature fixed in the web
  player may also appear in the mini player, on phones, or in CarPlay. Note
  which ones you checked.
- **Performance changes:** include before/after numbers from the
  [performance suite](script/performance/README.md).
- Keep the PR in draft until CI passes and you're ready for review.

PRs are merged with merge commits once CI passes and review is complete.

## AI-assisted contributions

You're welcome to use AI coding tools. [AGENTS.md](AGENTS.md) holds project
guidance for them. Human contributors are responsible for every line they
submit: review it, run the checks, and make sure the screenshots and testing
notes reflect what they actually ran.

AI assistance must be disclosed:

- **Pull requests:** every PR must include the template's "AI assistance"
  section. Name the tools and models used when known and briefly describe
  their role (for example, "Claude Opus 5.5 in Claude Code: drafted the
  migration and tests"). Write "None" if no AI tools were used. Do not include
  session links.
- **Attribution:** reserve `Co-Authored-By:` trailers for real human
  collaborators. AI agents, tools, models, and providers must not be listed as
  commit authors, committers, coauthors, or repository contributors. Commits
  carry your own name, email, and signature, even when an agent made them, and
  commits, PRs, and comments carry no tool footers such as "Generated with
  Claude Code" or agent session links. The "AI assistance" section covers it.

## License

OperaLibre is source-available under the
[PolyForm Noncommercial License 1.0.0](LICENSE.md). By submitting a
contribution, you agree that it is provided under the same license.
