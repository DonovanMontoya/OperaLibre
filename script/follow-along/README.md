# Follow-along test environments

## What runs automatically

On relevant PRs, `Follow-along regression` normally runs the corpus contract
tests, tests the sync add-on, and exercises the production EPUB reader in
Chromium and WebKit. If a PR changes only `.rs` files under `apps/server/src/`,
the job skips the add-on and browser tests and produces no
`follow-along-browser` artifact. The corpus contracts and other CI checks
still run as usual.

There are no retries that turn a failed first attempt green. Browser failures
include screenshots, traces, and JSON results. Server CI runs the synthetic
windowed aligner tests, including outages, duplicate anchors, revised wording,
EPUB-only passages, audio-only passages, invalid clocks, and repeated recovery.

Every Monday, and on manual workflow dispatch, the real-audio job synthesizes
original speech with espeak-ng and sends it through the aligner's whisper
recognizer and forced aligner. The add-on's Parakeet recognizer, which packaged
installs use for English, is not part of this job yet. Cases include clean speech, silence, noise, and simultaneous
printed/narrated edition additions. Sentence boundaries come from separately
synthesized audio segments, not from the recognizer being tested. Its onset
tolerance is 0.75 seconds for synthetic speech; this is not a claim about natural
audiobook word accuracy. A clean scope or eligible shared passage must reach 97%;
unmatched material must not receive a forced highlight.

The weekly schedule starts once this workflow reaches the default branch.

## Run locally

```sh
npm ci
npx playwright install chromium webkit
npm run test:follow
```

This runs corpus contracts, deterministic server window tests, and browsers.
For just browsers: `npm run test:follow -w @operalibre/web`.
For real speech, install ffmpeg, espeak-ng, and the pinned add-on:

```sh
npm ci --prefix addons/readalong-sync
npm run test:follow:audio -- --output output/follow-along/audio-001 \
  --cli addons/readalong-sync/node_modules/.bin/echogarden
```

Use a new output directory every time. Test servers bind loopback and the Rust
probe creates an isolated temporary application state. No production API,
account, listening progress, or sync map is modified.

## Private book corpus

Keep owned EPUB/audio and all generated excerpts outside Git and public CI.
The corpus runner is Python standard library code. Run it on the machine that
can read the library; copy the checked-out source there or use an isolated
checkout. The worker needs Rust, ffmpeg, and the pinned sync add-on.

```sh
python3 script/follow-along/corpus.py inventory \
  --library /path/to/owned-books --output /private/tests/catalog.json
python3 script/follow-along/corpus.py plan \
  --catalog /private/tests/catalog.json --output /private/tests/plan-001
python3 script/follow-along/corpus.py run \
  --plan /private/tests/plan-001/plan.json --output /private/tests/run-001 \
  --cli /path/to/echogarden --labels /private/tests/labels.json
```

Inventory pairs exact filenames first, then a sole sibling audio file. Inspect
the proposed pairs and edition metadata before marking a book `holdout` or
`development` in the private catalog. Ambiguous pairs remain blocked. Multi-file
audiobooks need an explicitly prepared single-file fixture; they are not guessed.

Planning uses a fixed seed and picks scopes across the beginning, middle, and end
before seeing alignment results. It bounds section duration to avoid transcribing
whole long books. `--books ID ...`, `--scopes N`, and `--max-seconds N` narrow the
run. A blocked chapter match is a reported failure, never silently omitted.

The frozen plan retains the source hashes and scope inventory. Each run records
current source hashes, input hashes, labels hash, raw maps, recognition output,
and logs. The plan's `attempts/` ledger preserves the first attempt even if it
fails or the process is interrupted. Reuse that plan for regressions. Once a book
has informed a fix, change its catalog role to development for future plans; a
first-recorded receipt alone does not establish that a book was truly unseen.

Exit codes: **0** all selected cases passed; **1** failure or blocked input;
**2** structurally valid but no independent accuracy labels. Missing labels must
never make a benchmark green. Reports distinguish structural validity from
verified matching accuracy. Failed or interrupted books stay in the report.

### Independent labels and edition differences

The labels file maps book ID, then scope index, to an array:

```json
{
  "book-id": {
    "3": [
      {"kind":"prose","at":125.5,"href":"chapter.xhtml","text":"An independently checked sentence.","startSeconds":123.2,"toleranceSeconds":0.5},
      {"kind":"unmatched","at":132.0,"reason":"Audio-only paragraph in the older recording; checked against both editions"},
      {"kind":"hold","at":140.0}
    ]
  }
}
```

Create labels from listening and EPUB inspection, or independently constructed
synthetic audio. Do not derive expected timestamps from the map under test.
Every eligible prose label counts in the denominator, including missing matches.
`unmatched` requires a reason and asserts no fragment covers that audio; it covers
genuine edition differences. `hold` additionally requires recovery metadata and
tests recognized uncertainty. Neither category is a timing success. Wrong matches
in these intervals fail the run. Image visibility is checked in the browser layer,
not inferred from a map's structural validity.

For anthologies and revised editions, label shared passages on both sides of each
addition, deletion, changed paragraph, or reordered section. Reordered text must
not pull the reader backward to an already consumed passage. Where no trustworthy
forward match exists, holding is the correct result. Never add title-specific
production offsets or waive a mismatched passage without independently checking it.

## Device and long-session environment

Start Vite and open `/test/follow-along/reader.html?recovery` in simulator Safari
or a device browser. The same generated EPUB and production reader are used by
the automated suite. Buttons expose the uncertain interval and recovered sentence.
Without `?recovery`, the fixture has two consecutive narrated image pages.

Chromium/WebKit tests cover all Follow modes, two outages, backward seeks, manual
Follow, map replacement, reopening, viewport changes, and a real HTML media clock
with pause/resume and speed changes. They do not replace a packaged-client run.

For a release candidate, use an isolated test account/library in the packaged app
and record results for: screen locking, background/foreground, Bluetooth changes,
offline reopening, repeated app termination, 0.75x–3x speed, and a long listening
session. Assert the correct shared passage resumes, manual Follow stays off,
and listening progress survives. Hardware Bluetooth/audio interruptions require
a physical device; do not mark them passed from simulator or browser results.

Server CI also interrupts and fails generation, verifies the old map remains
intact, and retries successfully. Offline persistence tests preserve recovery
metadata and reject stale asynchronous writes. Existing lifecycle tests cover
progress persistence; run `npm run test:lifecycle` for the isolated server/crash
environment. Complete packaged-device verification separately before making
release-level claims.

## Whole-library audit

To include long chapters, freeze a bounded audio window inside each selected
scope. The full chapter text is retained, so starting midway must locate itself
from speech. Windows are selected before generation, including beginning,
middle, and end strata; failure never causes replacement with an easier sample.

```sh
python3 script/follow-along/corpus.py plan \
  --catalog /private/tests/catalog.json --output /private/tests/library-plan \
  --seed library-baseline --scopes 3 --sample-seconds 480
npm run test:follow:library -- \
  --plan /private/tests/library-plan/plan.json \
  --output /private/tests/library-run-001 --cli /path/to/echogarden
```

The library runner generates an independent `small.en` transcription of a frozen
minute in each sample before generating that book's production map. The reference
never reads production recognition or maps. Unique eight-word phrases locate
reference words in the EPUB. Every word proved by a unique phrase is checked
once; overlapping phrases with conflicting locations remain unverified. Timing
errors are measured even when the expected sentence is not currently active,
so late highlights cannot hide their worst clocks by losing timing coverage.
The audit invokes the production reader selector
under Node 22+ with no anticipatory lead, including its pause and recovery rules.
It reports exact reader agreement and raw sentence overlap separately from a
bounded score allowing 150 ms of sentence-boundary disagreement. This budget is
explicit because reference ASR word clocks are estimates, not human ground truth.
A sample requires 20 reference checks, 50% unique-phrase reference coverage,
97% bounded reader agreement, timing evidence for 90% of checks, word-onset p95
at most 500 ms, and no wrong-chapter checks. Recovery gaps cannot receive timing
tolerance. The regression suite explicitly rejects a half-second opening delay. Exact scores remain in every report; the bounded score must never be
presented as exact-timestamp accuracy. Missing planned scopes, invalid maps,
changed reference data, and interrupted jobs remain failures or need review.

This is automated ASR agreement, not human ground truth: the reference and
production recognizers share a model family. Small boundary disagreements can
come from either recognizer. Unrecognized audio remains unverified; it is never
silently declared an edition mismatch. Inspect the saved checks when a scope
fails, and use independently labeled audio for recovery and edition tests.

For a source regression, reuse the frozen reference without regenerating it:

```sh
npm run test:follow:library -- \
  --plan /private/tests/library-plan/plan.json \
  --reference /private/tests/library-run-001/reference \
  --output /private/tests/library-run-002 --cli /path/to/echogarden
```

`--workers 1` through `4` controls private worker concurrency. Outputs are new
on every run and include source fingerprints, progress, per-book receipts, maps,
and `audit.json`, plus a readable `audit.md` with per-book and per-sample results.
Keep these files private. A weekly local scheduler can invoke
this command against an isolated checkout; update that checkout and retain the
same plan when testing a new implementation. Re-plan deliberately when the
library grows, preserving the previous plan and its failed first attempts.

The real-speech suite also includes repeated mid-chapter noise interruptions and
an audio-only chapter marker inside an edition addition. Browser tests include
separate narration tracks for two pictures embedded in one prose document. Open
`/test/follow-along/reader.html?inline` for that simulator fixture.

### Replay a private EPUB through the reader

The test page accepts `?private=/@fs/absolute/path/to/manifest.json` only on a
loopback Vite development server. Both the manifest and EPUB must be within
ignored `output/follow-along/private`; external URLs and API paths are rejected.
It contains `epubUrl` (a local Vite URL), `title`, `map` (generated sync map),
`chapters` (client Chapter objects), initial `position` in book seconds, and
`stops` (`[{"label":"Picture","at":123}]`). Controls replay positions through
the production reader; they do not prove audio playback or native lifecycle.
Use generated source maps and independently chosen chapter markers. Private
content is neither embedded in the checked-in fixture nor uploaded by public CI.

### Private weekly worker

`worker.py --config /private/tests/worker.json` runs a complete library check,
prevents overlapping scheduled runs with a file lock, retains dated outputs,
and updates `latest-scheduled.json` with the exit status and evidence path.
Settings are `source` (isolated checkout), `plan`, `cli`, optional `reference`,
`node`, `ffmpeg`, `cargoTarget`, and `workers` (default 1). No production credentials
are needed. By default the source stays pinned. To test future merged code,
set `sourceTracking` to `{"repository":"<trusted Git URL>","ref":"main",
"minimumRevision":"<full verified commit SHA>"}`. Until that commit reaches
the tracked branch, the worker records `awaiting-merge` and uses its bootstrap
source. Afterward it archives each fetched revision into a private immutable
source directory, installs and tests that revision's locked add-on runtime,
and records the exact revision tested. Fetch/install failures fail the run;
they do not silently test an older revision. This does not change a checkout,
push Git changes, update a production server, or change listening progress.
For alternate editions, add `additionalSuites: [{"name":"alternate-edition",
"plan":"/private/variant/plan.json","reference":"/private/variant/reference"}]`.
Every suite runs even if an earlier one fails; the overall status preserves any
failure. Results are retained in separate named directories under the dated run.

The supplied user service/timer templates run Mondays at 03:30 local time with
up to 15 minutes of jitter, low scheduling priority, and a four-core CPU ceiling.
They expect an owner-only launcher at
`~/.local/share/operalibre-follow-tests/run-library` which invokes the configured
source's worker. Install under `~/.config/systemd/user/`, run
`systemctl --user daemon-reload`, then
`systemctl --user enable --now operalibre-follow-library.timer`. Check
`systemctl --user status operalibre-follow-library.service` and `latest-scheduled.json` after
a scheduled run. The private worker complements public generated-content CI.

### Replaying recognition when comparing generator changes

`recognition_cache.py --cli /private/real-echogarden --identity /private/runtime.json
--cache /private/recognition --mode record -- <echogarden arguments>` always runs
fresh recognition and preserves its first successful output. Use this mode for
weekly audits. The identity file must fingerprint the pinned Node runtime,
package lock, and model files; regenerate it when those dependencies change.

`--mode replay` can isolate an alignment/recovery change against that recorded
recognition. A hit requires identical audio bytes, model/language arguments,
CLI launcher, and runtime identity. New inputs run normally; forced alignment
always runs afresh. Reports using replay are generator regressions against
recorded recognition, not fresh recognizer validation. Failed commands are not
cached, and the first output is never replaced by a later successful attempt.

### Moving the frozen corpus to another private worker

`bundle.py export --plan /private/plan.json --output /private/portable` copies the
EPUBs and full chapter metadata, and extracts only the already-selected windows
as lossless 16 kHz mono FLAC. It preserves source audio hashes, each clip's hash,
and the original absolute book times. It never chooses replacement samples.
Transfer that directory privately, then run
`bundle.py relocate --plan /private/portable/plan.json --output /private/portable/local.json`
on the receiving worker. Use the relocated plan with `verify.py` normally.
The isolated Rust probe still parses the complete EPUB and scopes chapters from
the original metadata. Only audio file offsets change; emitted map times remain
absolute book times. Changed clip bytes or sample bounds fail validation.
