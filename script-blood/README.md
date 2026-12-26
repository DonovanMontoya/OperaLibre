# The repository's tools in Blood

`tools` is one program for what `script/` does with Node and Python: it starts a server with the web app, makes the test
environment, checks the repository's rules, and plans, packs, signs and publishes releases. Everyday work and the workflows
still use `script/`; nothing here is wired into them.

```sh
cd script-blood
blood build tools.main --release -o tools-program     # about a minute
./tools-program                                       # lists every command
```

Each command is run from anywhere in a checkout. It needs no Node or Python, except where it starts something that does (Vite,
TypeScript, Playwright).

| Command | Instead of |
| --- | --- |
| `serve`, `testenv` | `script/dev.mjs`, `script/testenv/run.mjs` |
| `invariants`, `select`, `retry`, `settings` | `script/ci/check_repo_invariants.py`, `select_checks.py`, `retry_lost_runners.py`, `check_actions_settings.py` |
| `version` | `script/version.mjs` |
| `resolve-release`, `previous-release`, `release-notes` | `script/resolve_release.mjs`, `previous_release.mjs`, `generate_release_notes.mjs` |
| `package`, `manifest`, `signing`, `publish` | `script/package_release.mjs`, `release_manifest.mjs`, `release_signing.mjs`, `publish_release.mjs` |
| `installer` | nothing: writes `install.sh` for the installer in `apps/server-blood/installer` |
| `package-addon` | `addons/readalong-sync-blood/tools/package_addon.py` |
| `stage-apk`, `packaged-web`, `chapter-reader`, `gift-broker`, `gift-android`, `file-picker` | `script/stage_android_release.mjs`, `build_packaged_web.mjs`, `build_chapter_reader.mjs`, `gift_broker_modules.mjs`, `build_gift_android.mjs`, `file-picker/patch.mjs` |
| `performance run`, `performance compare`, `performance ios` | `script/performance/run.mjs`, `compare.mjs`, `ios.py` |
| `app android`, `app ios`, `app mac` | `script/build_android.sh`, `build_ios.sh`, `build_and_run.sh` |
| `ios-tests native`, `tabs`, `artwork`, `downloads` | `script/test_ios_native.py`, `test_native_tabs.py`, `test_car_artwork.py`, `test_background_download_manager.py`, and what they share |
| `gift-ios`, `export-compliance` | `script/build_gift_ios.sh`, `check_ios_export_compliance.sh` |
| `site build`, `site serve` | `com-operalibre-site/scripts/build.mjs`, `serve.mjs` |
| `site map`, `site library` | `com-operalibre-site/demo-source/create-map.py`, `screenshot-library.sh` |

## What stays as it is

- `Dockerfile`, `compose.yaml` and the workflows: Docker and GitHub read those. `apps/server-blood` has a `Dockerfile` of its own.
- `release/start.sh` and `start.cmd`, 11 and 14 lines that a person double-clicks and may want to read.
- `apps/web/lint/`: rules for TypeScript and React code. `blood check` and `blood lint` look after the Blood code.
- The stylesheets, fonts and pictures of `apps/web`, which the web app in Blood uses unchanged, and the pages in `docs/`.
- The originals' own tests. The Blood code has unit tests in Blood, and comparisons in Python and JavaScript that ask both
  versions from outside, so that no fault of Blood's own hides itself.
- What `TRADEOFFS.md` names: `app.js` and `capture-desktop.mjs` of the website, and `script/ci/link_blood.py`.

## Checking it

`probe` asks single rules, for the tests. Every comparison runs the original and the Blood version on the same input:

```sh
blood build probe.main --release -o probe-program
python3 verify_checks.py ./tools-program ./probe-program [MUTATIONS] [SEED]
python3 verify_release_tools.py ./tools-program ./probe-program [CASES] [SEED]
INSTALLED=SERVER_PROBE python3 verify_release_tools.py ...              # asks what an installation takes as well
python3 verify_dev.py ./tools-program ./probe-program SERVER WEB     # a built server and web app
python3 verify_site.py ./tools-program [CASES] [SEED]
```

The originals' own tests run as well, against the Blood version. `standin/` holds modules with the originals' names and exports
that ask `tools`. A test that answers `gh` or `git` with a function of its own gets each question once: the run is played again
with the answers so far.

`SERVER_PROBE` is `probe` in `apps/server-blood`. With it every signed manifest that `signing verify-manifest` lets through is
also shown to the code that installations run, which has to take it.

See [TRADEOFFS.md](TRADEOFFS.md) for what is better, what is worse and what is not tested.
