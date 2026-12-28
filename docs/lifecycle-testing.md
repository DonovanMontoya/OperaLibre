# Everyday lifecycle testing

Use six simultaneous listeners as a realistic homelab test baseline, not a product limit or a declaration that larger workloads are unsupported. Use small, disposable libraries; this suite is not a hardware stress test or throughput benchmark.

Prioritize real web-client lifecycle validation on Linux. Android APK builds are checked in CI, but builds alone do not validate mobile playback behavior. Native device scenarios below remain separate acceptance checks until an emulator or physical device is available.

## Automated browser checks

Install FFmpeg for the native packet-stream fixture, then run these commands from the repository root:

```sh
npm ci
npx playwright install chromium
npm run test:lifecycle
```

The command builds the Rust server and production web client, then runs the Chromium tests in parallel: Playwright's default of half the CPU cores locally, and 4 workers in CI. Each real-server test creates an isolated server, database and two-book WAV library in a temporary directory, binds to loopback, and removes its fixtures afterwards. It never uses your configured library or data directory. `CARGO_TARGET_DIR` is supported.

For browser-only changes, run the Vite fixture project after installing dependencies and Chromium. It checks the chapter reader and lifecycle types, then skips the native server and production web builds. Limit workers when sharing memory with other tasks. Pass a spec name to focus on one feature.

```sh
npm run test:lifecycle:browser -- --workers=2
npm run test:lifecycle:browser -- privacy-policy.spec.ts --workers=2
```

Use the full command above for playback, queue, preview, layout and library migration tests that launch the real server.

Coverage:

- Library migration from Administration, including path errors, confirmation, uninterrupted audio, native AAC packet ranges, uploaded covers and restart from the new location. On Linux the suite uses a separate filesystem when available.
- First-run owner creation, real audio playback, seek, pause and reload.
- Abrupt termination of the fixture server: saved progress, account sessions and book/track identities survive restart.
- Network loss during buffered playback: an offline pause survives closing the tab and synchronizes after reconnection.
- A pause made while the network or the server is down reaches the server once it answers, with the app left alone, in a hidden tab, or reopened later. A newer place or finished mark from another device wins, and a waiting place is never sent under the next account.
- Signing out stops playback; another account starts with its own listening position.
- Six signed-in listeners play real audio concurrently and save independent positions, without throughput or hardware saturation targets.
- Every web screen at nine window sizes, from a phone in either orientation to an ultrawide desktop: no text or control is drawn over another, cut off by its own box, or pushes the page wider than the window. A failing size leaves a screenshot of each failing screen and an `issues.txt` listing what collided.

Failure screenshots, traces and server logs are under `output/lifecycle`. The server unit/HTTP suite separately checks malformed backups, restore rollback and request cancellation. These browser tests check completed writes surviving process termination; they do not establish power-loss durability or recovery from termination halfway through a multi-file restore.

## Device acceptance checks

These require physical devices and are not covered by Chromium. Use disposable accounts and books, then verify both the displayed position and the server's saved position.

| Scenario | Expected result |
| --- | --- |
| Lock screen / background / foreground | Audio follows the platform's playback policy; returning does not jump backwards or start a second player. |
| Call or audio interruption; headphone disconnect | Playback pauses or ducks appropriately; resume uses the same book and position. |
| Bluetooth / CarPlay controls | Play, pause, seek and chapter controls affect one active player and persist progress. |
| Rewind in CarPlay while offline with storage full, then free space and resume on the phone as it reconnects | The phone continues from the rewind and saves subsequent listening. A newer save from another device still takes precedence. |
| Android Auto | Not supported yet. |
| Wi-Fi to cellular to airplane mode and back | Buffered/downloaded audio behaves predictably; reconnect preserves the newest position. |
| Close or terminate app, then relaunch | Account and downloads survive; playback resumes from the latest recoverable checkpoint. |
| Pause, resume or cancel a download; run out of storage | Incomplete downloads are not presented as playable; existing downloads and library files remain intact. |
| Switch accounts or servers | Downloads and progress remain scoped to the correct account/server. |
| Two devices use the same account | A paused device adopts newer progress without overwriting it with stale state. |
| One through six listeners, ordinary playback and seeking | Listeners retain independent progress; no runaway retries or duplicate players. |

For data recovery, test update rollback, backup export/restore, malformed input, disk-full writes and interruption during restore against disposable copies. Validate account access, book identity, bookmarks, reading history and progress after recovery; a successful HTTP response alone is insufficient.
