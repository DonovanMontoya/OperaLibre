---
title: API Reference
nav_order: 9
---

# API Reference

All endpoints are served by the Rust backend on `host:port` (default `127.0.0.1:4920`). With the exception of a small public surface, every endpoint requires an authenticated session. Public deployments must expose a TLS reverse proxy rather than this raw HTTP listener.

Browser clients that authenticate with the session cookie must send an `Origin` (or `Referer`) matching the API host for `POST`, `PUT`, `PATCH`, and `DELETE` requests. Origins explicitly trusted through `allowed_origins` are also accepted. Native and other API clients should send the session with `Authorization: Bearer ...`; bearer-authenticated changes do not require browser CSRF headers.

The included React/Vite app is one client for this API. Custom web, mobile, desktop, or native frontends can use the same endpoints as long as they follow the authentication and media URL conventions below.

Catalogue responses keep their existing JSON and OPDS shapes. Generation admits at most two responses across the server and one per reader, including slow downloads. An excess request waits up to three seconds for its turn, in arrival order, and then receives `429` with `Retry-After`. At most four requests per reader and 16 across the server wait at once; any beyond that receive `429` immediately. A listing of up to 4 MiB is served from memory. A larger complete response spills to an anonymous temporary file, so a slow download does not keep the body on the heap. A response is limited to 64 MiB and any individual book's part of it to 2 MiB; oversized metadata receives `413`, without a partial catalogue. Native clients can request smaller pages with `limit` and `cursor`; Audiobookshelf-compatible listings cap explicit page and search limits at 500. Default unpaged listings remain complete when they fit the response budget.

Right after an automatic update, until the update is confirmed, every API, Audiobookshelf-compatible and OPDS request except `GET /api/health` receives `503` with `Retry-After`, sign-in included. Treat it like a server that is still starting: keep local changes and retry.

## Authentication

The web app obtains a session token and a separate scoped media token via `POST /api/auth/login`. Send the session token in `Authorization: Bearer ...` for API requests. Read-only cover, readalong, companion, sync-map, stream, download, and OPDS endpoints accept the media token as a `?token=` query parameter so plain `<audio>` and `<img>` elements work without exposing a full API bearer token in URLs. `GET /api/auth/status` returns the current session's media token when authenticated.

### Public endpoints

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/api/health` | Liveness probe. Returns `200 OK` when the server is up. `serverId` is a random value that stays the same for the life of the installation, so a client can tell when two addresses reach different servers. It is public and is not proof of identity; never use it to decide where to send credentials. |
| `GET` | `/api/auth/status` | Reports whether first-run setup is needed, whether the server requires a bootstrap token (`proxy` mode only, same for every client), and whether this client must set up locally. |
| `POST` | `/api/auth/setup` | One-time owner creation. Every `proxy` client must send the current `setupToken`; `lan` setup is open to the trusted network, and `local` mode rejects remote setup. |
| `POST` | `/api/auth/login` | Exchange username + password for session and scoped media tokens. |

### Authenticated endpoints

#### Sessions and self

| Method | Path | Description |
| --- | --- | --- |
| `POST` | `/api/auth/logout` | Invalidate the current session. |
| `GET` | `/api/auth/me` | Return the current user. |
| `GET` | `/api/profile/stats` | Listening stats for the current user. |
| `GET` | `/api/profile/wrapped` | The caller's year in review: listening time, active days and streak from the daily totals, plus top books by listening time (editions of one work counted together), `pullBooks` (the books the listener kept coming back to, ranked against their usual pace; empty when fewer than three qualify), authors, narrators, genres, genre themes (listening time split across science fiction, fantasy, horror, romance, mystery, history, comedy, adventure, literary fiction and nonfiction), hour-of-day listening, average speed, and books finished. Accepts `year` (default: the current year) and `tzOffsetMinutes`. |
| `GET` | `/api/profile/sessions` | The caller's own reading sessions, newest first. Accepts `limit` (default 200, max 1000) and `since=YYYY-MM-DD`. |
| `GET` | `/api/profile/completions` | The caller's own completion history, newest first, with a frozen snapshot of each book as it was when finished. Same query parameters. |
| `GET` | `/api/metrics` | Operational counts — books, tracks, users, sessions, database size. Owner only. |

#### Works

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/api/works` | The work index and its pending suggestions. Admin only. |
| `POST` | `/api/works/link` | Attach an edition to a work by hand with `{ "bookId": ..., "workId": ... }`. Admin only. |
| `POST` | `/api/works/reject` | Permanently reject a suggested pairing, same body. Admin only. |

#### Server updates

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/api/update` | Compare the running version with the selected stable or nightly release. Admin only. Add `?refresh=true` to bypass the 15-minute metadata cache. |
| `GET` | `/api/update/channel` | Read the saved `channel` (`"stable"` or `"nightly"`) and running `currentVersion`. Admin only; does not contact GitHub. |
| `PUT` | `/api/update/channel` | Save `{ "channel": "stable" }` or `{ "channel": "nightly" }` and clear update caches. Owner only. Refused during installation; does not install or restart. |
| `POST` | `/api/update/install` | Download, verify, and stage the platform update, then restart a release-package installation (combined or server-only). Owner only. |

The status response reports `channel`, `currentChannel`, `currentVersion`, `latestVersion`, `updateAvailable`, `canAutoUpdate`, `platform`, release details, and a message when manual installation is required. `lastUpdateResult` is a nullable human-readable result of the last completed managed update, refreshed from disk even when release metadata is cached; failures include rollback details. Automatic installation preserves user data, the audiobook library, and `server.config`; the external updater performs replacement and rollback after the server exits. Combined installations also receive the bundled web app and refreshed launchers; server-only installations (including those pointing `web_dist_dir` at a custom frontend) leave the frontend untouched and refresh their server and platform launch helpers.

Install requests may include `{ "channel": "nightly", "version": "0.5.1-nightly.20260927.123" }` to pin the selection the owner reviewed. A changed channel or target version refuses the request before staging. Requests without a body remain compatible with older clients. Switching channels can offer an older version; the server checks the signed data-compatibility declaration before installation. Incompatible targets have `canAutoUpdate: false` and an explanatory `message`.

#### Web frontend updates

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/api/frontend-update` | Compare the browser frontend with the latest standalone frontend release. Admin only. Add `?refresh=true` to bypass the 15-minute metadata cache and `currentVersion=<semver>` when the frontend is hosted separately. |
| `POST` | `/api/frontend-update/install` | Download, verify, and install the standalone frontend package without restarting the server. Owner only. |

Frontend installation is available when the server directly serves a versioned web bundle from `web_dist_dir`. The existing bundle is copied to `data/update-backups` before replacement. Separately hosted frontends still report release availability but must be deployed through their hosting provider. Combined installations are also excluded: their web bundle ships inside the server release package, so the server update replaces it and a frontend-only install would let the two versions diverge.

#### User management (admin)

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/api/users` | List accounts and their role/Libation permissions. |
| `POST` | `/api/users` | Create an account. Creating an admin or owner requires an owner. |
| `DELETE` | `/api/users/{user_id}` | Delete an account. Admin/owner targets require an owner; the final owner is protected. |
| `POST` | `/api/users/{user_id}/password` | Reset a password. Any user may change their own; admin/owner targets, and readers with direct Libation access, require an owner. |
| `PUT` | `/api/users/{user_id}/book-access` | Set a reader's allowed book IDs. Send `{ "allowedBookIds": null }` for the full library or an array for a restricted shelf. |
| `PUT` | `/api/users/{user_id}/role` | Set owner/admin/reader status. Owner only. |
| `PUT` | `/api/users/{user_id}/libation-access` | Set direct or approval-required Libation access. Admin targets require an owner. |
| `PUT` | `/api/users/{user_id}/libation-approval` | Grant or revoke an administrator's request-approval permission. Owner only. |

#### Server backup (owner)

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/api/admin/backup` | Export a portable JSON backup of database state and stable library identities. |
| `POST` | `/api/admin/backup` | Restore the exported JSON body, up to 256 MiB. Replaces server-owned state after validating the format and creating a safety backup. |

The archive includes accounts, permissions, progress, per-book settings, saved clips, ebook highlights, book ratings, listening events, reading history, metadata, work links, and Libation records. `data.clips`, `data.highlights`, `data.ratings` and `data.listeningEvents` are omitted when empty, so such archives still restore on servers from before them. It excludes audio, companion and cover files, generated sync maps, sync queue/schedule files, import credentials, and `server.config`; back up those separately. Restoring does not revive sessions from the archive. The requesting owner's live session is retained only when its user ID exists in the restored accounts; other clients must sign in again. The response reports `safetyBackup`, counts, `sessionRetained`, and any warning. See [Backups](deployment.md#backups) for the complete workflow.

#### Account settings

| Method | Path | Description |
| --- | --- | --- |
| `PUT` | `/api/me/progress-sharing` | Turn shared reading activity on or off for the current user with `{ "shareProgress": bool }`. Optionally carries `announceFinishes` and `notifyFinishes` (both bool); each is left unchanged when omitted, so older clients cannot reset them. Returns the updated account. |
| `PUT` | `/api/me/avatar` | Choose the current user's picture with `{ "avatar": "owl" }`, or `{ "avatar": null }` to go back to their initial. The value is an identifier of up to 32 lowercase letters, digits, and hyphens; the pictures themselves are drawn by the apps, and one an app does not recognise is shown as the initial. Returns the updated account. Accounts carry it as `avatar`, `null` when unset. |
| `GET` | `/api/activity/finishes` | The shared "who finished what" feed, newest first, capped at 50: `{ entries, unseenCount, latestId }`. Empty unless the caller both shares progress and has `notifyFinishes` on. Excludes the caller's own finishes, anyone not currently announcing, and books the caller cannot access. |
| `POST` | `/api/activity/finishes/seen` | Mark the feed read up to `{ "eventId": string }` — normally the `latestId` from a prior read. Only ever moves forward. Returns the refreshed feed. |
| `GET` | `/api/me/agent-tokens` | The current user's connected AI agents, newest first: `[{ id, name, scopes, createdAt, lastUsedAt }]`. Secrets are never returned. |
| `POST` | `/api/me/agent-tokens` | Connect an agent with `{ "name": string, "scopes": [...] }`, where scopes are any of `library`, `progress`, `history`, `text`, and `getBooks`. Returns `{ token, agentToken }`; `token` is the secret, returned this once. At most 10 per user. |
| `DELETE` | `/api/me/agent-tokens/{token_id}` | Disconnect one of the current user's agents. Returns 204. |
| `POST` | `/api/me/listening-events` | Report a small fact about listening, kept for the year in review: `{ "bookId", "tzOffsetMinutes", "kind", ... }` where `kind` is `sleepTimerExtended` (`minutes`, 1 to 1440), `skipForward` (`fromSeconds`, `toSeconds`, `source`: `button`, `scrub`, `chapter`, `readAlong` or `other`), or `sessionEnded` (`reason`: `paused`, `sleepTimer`, `bookEnd`, `closed` or `unknown`). Returns 204. The server also records gifts sent and books requested itself. Each user keeps at most about 100,000 events, oldest dropped first. |

#### Library

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/api/library/migration` | Owner only. Returns the active `libraryRoot` and the latest move state (`idle`, `moving`, `complete`, or `failed`). Moving and complete include `destination`. Moving also includes `completedBytes` and `totalBytes` across copying and verification. Failed includes `message`. |
| `POST` | `/api/library/migration/validate` | Owner only. Send `{ "destination": "/absolute/server/path" }` to check the path and return its resolved `destination` for confirmation. |
| `POST` | `/api/library/migration` | Owner only. Send the destination and `"confirmed": true`. Returns 202 when accepted. Poll GET for progress. Streaming continues through the switch and the original files are retained. |
| `GET` | `/api/books` | List books the current user is allowed to access, cursor-paged (the next cursor is returned in the `x-next-cursor` response header, with an `ETag` for caching). Administrators always receive the full library. Listing entries are slimmer than the detail response: `tracks[].metadata` is `{}`, `tracks[].chapters` is `[]`, and `metadata` carries only `album`, `subtitle`, `publisher`, `language`, `series`, and `seriesPosition`. Fetch `/api/books/{book_id}` for the full record. |
| `GET` | `/api/books/{book_id}` | Detailed metadata, tracks, and chapters for one book. Chapters imported from a CUE sheet have `source: "cue-sheet"`. Chapter times are relative to the book in `chapters` and to each file in `tracks[].chapters`. |
| `PUT` | `/api/books/{book_id}/metadata` | Save metadata overrides for a book, including repeatable custom tags with optional positions. Admin only. Overrides win over embedded audio tags and Libation sidecar metadata. |
| `POST` | `/api/books/{book_id}/cover` | Replace cover art with one multipart `file` (JPEG, PNG, or WebP). Admin only. Maximum 8 MiB, 16 million pixels, and 8192 pixels per side; decoded and re-encoded as PNG up to 1600 pixels per side. Returns the updated book. |
| `DELETE` | `/api/books/{book_id}/cover` | Remove the uploaded override and restore embedded art, or no cover when none exists. Admin only. Returns the updated book. |
| `GET` | `/api/books/{book_id}/cover` | Uploaded cover override when present, otherwise artwork extracted from embedded tags. Add `size=thumb` for a JPEG copy up to 360 pixels per side or `size=display` for one up to 960; `width=N` picks the thumbnail at 400 or less and the display copy above that. Unsupported images fall back to the original. Send neither for the original bytes. Every version supports ETags and the current `v` revision's private immutable caching. |
| `GET` | `/api/books/{book_id}/readalong` | The book's text companion (the `book`-kind entry of `companions`), if there is one. |
| `GET` | `/api/books/{book_id}/companions/{companion_id}` | Any companion file beside the book — the text, a picture supplement, or a loose image — by the id from the book's `companions` list. |
| `GET` | `/api/books/{book_id}/companions/{companion_id}/entries/{path}` | One EPUB archive member, such as `META-INF/container.xml` or `OEBPS/chapter1.xhtml`. Supports media tokens, private ETag revalidation, and compression. Members are limited to 32 MiB uncompressed. The server sends eight members at a time, at most four of them to one account: further requests wait their turn, and a transfer the client leaves unread for 30 seconds is closed. |
| `GET` | `/api/books/{book_id}/sync` | The readalong sync map (`.sync.json`). Serves an aligned sidecar or generated map when one exists; otherwise returns 404. Outdated maps remain available until replaced. Optional `?href=<chapter>` filters fragments (and overlapping `recoveryGaps`) to one EPUB document; optional `?words=0` omits word-level timing arrays. Supports ETag revalidation. |
| `GET` | `/api/books/{book_id}/sync/index` | Lightweight chapter index of the book's sync map (`version`, `precision`, `generatedAt`, `totalFragments`, and per-`href` `startSeconds`, `endSeconds`, `fragmentCount`). Supports ETag revalidation. |
| `GET` | `/api/books/{book_id}/tracks/{track_id}/stream` | Stream one track with HTTP byte-range support for seeking. Returns the original bytes by default. `?compact=1` requests a smaller MP4 sample index where supported, preserving encoded audio and timing while omitting embedded cover art; fetch artwork from the cover endpoint. Byte ranges refer to that returned representation. Unsupported layouts return the original bytes. If active streams fill the 32 MiB compact-header budget, new uncached compact streams receive 429 and should retry shortly. Accepts the scoped media token. |
| `GET` | `/api/books/{book_id}/tracks/{track_id}/packet-stream` | Optional native AAC streaming transport. `op=bootstrap` returns gzip JSON with virtual MP4 `length`, source `revision`, and base64 opening `data`. `op=range&offset=N&count=N&revision=...` returns a gzip binary window, up to 65,536 decoded bytes. Offsets address this virtual representation, not the source file. Accepts the scoped media token and the `/abs/api` prefix. Source changes return 409; unsupported files or platforms return 404. Fall back to the ordinary stream. Audio packets and their timing stay intact; embedded artwork and chapter tracks are replaced by the cover and book metadata APIs. |
| `POST` | `/api/books/{book_id}/sync/generate` | Start a background job that force-aligns the audio against the EPUB companion and writes a sentence- and word-level sync map. Admin only; requires an enabled add-on or manually configured alignment CLI. With no body the whole book is synced; the optional body `{ "chapters": [index, ...] }` re-runs only those chapters (see [Re-running chapters](#re-running-chapters)). Jobs are durably queued and deduplicated by book; queued and interrupted jobs resume after restart with the same job IDs. Interrupted books resume from the last completed chapter or track; unfinished sections are repeated. Changed inputs, alignment runtime, or server alignment code invalidate saved sections. Paused jobs remain paused across restarts. Returns `{ "jobId": "..." }`. |
| `GET` | `/api/books/{book_id}/sync/report` | Chapter-by-chapter grades for the served sync map. Admin only. Returns 404 until the current map has been graded. See [Sync grades](#sync-grades). |
| `PUT` | `/api/books/{book_id}/sync/language` | Set the language sync recognizes this book's narration in, overriding the EPUB's label, with `{ "language": "en" }`; `{ "language": null }` goes back to the EPUB's label. Admin only. Takes effect at the book's next sync. Returns `{ "languageOverride": "en", "previousLanguageOverride": null }`. Optional `expectedLanguage` applies the change only if the saved override still matches; otherwise returns 409. See [Diagnoses](#diagnoses). |
| `GET` | `/api/alignment/status` | Whether sync generation and sentence following are enabled: `{ "enabled": bool, "cliPath": string \| null }`. Signed-in users; `cliPath` is only shown to administrators. |
| `GET` | `/api/experimental-features/readalong-sync` | Installed, enabled, version, package availability, size, and management status for the optional generator. Admin only. Add `?refresh=true` to refresh release metadata. |
| `POST` | `/api/experimental-features/readalong-sync/install` | Download, verify, and install or update the official platform package. Owner only; managed release installations only. |
| `PUT` | `/api/experimental-features/readalong-sync/enabled` | Enable or disable an installed managed add-on or a generator found on the server's `PATH` with `{ "enabled": bool }`. Owner only. An explicit `alignment_cli_path` remains always enabled. |
| `GET` | `/api/experimental-features/readalong-sync/gpu` | `{ "supported": bool, "enabled": bool }`: whether this server has a graphics card the managed add-on could use, and whether the owner has turned it on for speech recognition. Admin only. |
| `PUT` | `/api/experimental-features/readalong-sync/gpu` | Turn recognition on the graphics card on or off with `{ "enabled": bool }`. Owner only. Refused while a sync is queued or running; it applies from the next sync. |
| `GET` | `/api/experimental-features/readalong-sync/quick` | `{ "supported": bool, "enabled": bool }`: whether the installed add-on can align English books by listening to parts of them, and whether the owner has turned that on. Admin only. |
| `PUT` | `/api/experimental-features/readalong-sync/quick` | Turn quick alignment on or off with `{ "enabled": bool }`. Owner only. Refused while a sync is queued or running; it applies from the next sync. |
| `GET` | `/api/experimental-features/readalong-sync/cloud-recognition` | `{ "enabled": bool }`: whether sync transcribes with OpenAI instead of on the server. Admin only. The key is never returned. |
| `PUT` | `/api/experimental-features/readalong-sync/cloud-recognition` | Transcribe with OpenAI using `{ "apiKey": string, "acknowledgePrivacy": true }`. Without `acknowledgePrivacy`, nothing is saved. Owner only. |
| `DELETE` | `/api/experimental-features/readalong-sync/cloud-recognition` | Delete the saved key and return to on-server transcription. Running syncs stop at their next recognition window. Owner only. |
| `DELETE` | `/api/experimental-features/readalong-sync` | Disable the managed add-on and move its installed files into recoverable update storage. Existing sync maps are retained. Owner only. |
| `GET` | `/api/experimental-features/agent-access` | Whether [agent access](#agent-access-mcp) is on, and how many agents are connected by how many users: `{ enabled, assistants, listeners }`. Admin only. |
| `PUT` | `/api/experimental-features/agent-access/enabled` | Turn agent access on or off with `{ "enabled": bool }`. Owner only. Turning it off keeps connected agents' tokens but refuses them until it is turned back on. |
| `GET` | `/api/experimental-features/book-gifts` | Whether [book gifts](book-gifts.md) are on and whether the caller may send one: `{ enabled, configured, canSend }`. Signed-in users. |
| `PUT` | `/api/experimental-features/book-gifts/enabled` | Turn book gifts on or off with `{ "enabled": bool }`. Owner only. Turning them off stops transfers in progress and keeps the saved broker settings. Not available on Windows servers. |
| `GET` | `/api/experimental-features/chapter-notes` | Whether chapter notes are on: `{ enabled, transcriptionAvailable, canGenerate, provider? }`. Signed-in users; `provider` (`{ kind, model, baseUrl, hasApiKey }`) is only shown to administrators and never includes the key. |
| `PUT` | `/api/experimental-features/chapter-notes/enabled` | Turn chapter notes on or off with `{ "enabled": bool }`. Owner only. Turning them off stops notes being made and keeps saved notes. |
| `PUT` | `/api/experimental-features/chapter-notes/provider` | Choose the model that writes notes: `{ kind: "anthropic" \| "openAiCompatible", model?, baseUrl?, apiKey? }`. `baseUrl` is required for `openAiCompatible`; an Anthropic key is required. Leaving `apiKey` out keeps the saved key, and `""` removes it. A saved key is not carried to a `baseUrl` with a different scheme, host, or port: that save is refused until the key is given again (or `""`). `DELETE` removes the model, so notes stop at transcripts. Owner only. |
| `GET` | `/api/experimental-features/chapter-notes/books` | Which books have chapter notes: `{ books: [{ id, title, author, total, written, saved, missing, canMake, generation }] }`. `total` and `written` count chapters and chapters with a summary, `saved` also counts chapters with only their text, and `missing` lists the chapters without a summary as `[first, last]` index pairs. Notes for a chapter since renamed or moved do not count. `canMake` is whether the server has the book's text or can transcribe it. Admin only. |
| `GET`, `PUT` | `/api/experimental-features/chapter-notes/schedule` | Owner only. Read or save the host's daily rule with `{ enabled, localTime, timeZone, booksPerRun }` (`HH:MM`, IANA zone, 1–100 books). Before the first save, `timeZone` is empty. The response includes `nextRunAt` (Unix milliseconds), `lastQueued`, and `lastError`. An enabled rule requires a model and queues books with usable text sources and chapters missing written summaries. The server skips a run it misses by more than 15 minutes. Disabling the rule stops future batches. |
| `GET` | `/api/books/{book_id}/chapter-notes` | The book's chapter notes, spoilers included, and any generation in progress: `{ bookId, chapters, updatedAt, generation }`. Each chapter has `index`, `title`, `startSeconds`, `endSeconds`, `source` (`ebook` or `transcript`), and, once a model has written them, `synopsis`, `summary`, `people`, `terms`, and `model`. Notes may also have a `dictionary` of `{ name, person, intro, known }`: `intro` is safe to show inside the chapter, `known` once it is over. Either can be an empty string. Returns 404 while chapter notes are off, as do the other chapter-note routes. |
| `POST` | `/api/books/{book_id}/chapter-notes` | Start making the book's notes. Admin only. Chapters with a sentence-level sync map use its text; others are transcribed with the follow-along add-on. Chapters whose text and model have not changed are skipped. One book is worked on at a time. |
| `POST` | `/api/books/{book_id}/chapter-notes/{mode}` | Admin only. `missing` fills gaps while keeping summaries for matching chapters even after a model or text change. `regenerate` rewrites all available summaries, replacing each only after its new summary succeeds. Both reuse saved transcripts. |
| `DELETE` | `/api/books/{book_id}/chapter-notes` | Stop making the book's notes and remove them and its transcripts. Admin only. |
| `POST` | `/api/admin/shares/config/cloudflare` | Install or reinstall the broker with fresh keys using `{ apiToken, accountId? }`. For an existing setup, include `relayOnly: true` to add Cloudflare TURN or `updateOnly: true` to update the configured OperaLibre Worker while preserving its bindings. The two flags are mutually exclusive. Both preserve waiting links and return redacted settings including `connectivity.cloudflareTurnConfigured`. The token is used once and discarded. Owner only, over HTTPS in proxy deployment mode. |
| `POST` | `/api/admin/shares/config/check` | Check the saved gift setup. Returns `broker` (`ready`, `secretRejected`, `unexpected` or `unreachable`), `brokerMaxGiftSeconds` (advertised maximum or `null` when unknown), the TURN check (`relay`) and the STUN check (`publicAddress`). Each route is `working`, `notConfigured`, `refused`, `noAnswer` or `notChecked`. Creates no gift or broker room and returns no addresses or credentials. Owner only. |
| `GET` | `/api/books/{book_id}/gift-inventory` | Files, sizes, default selection and `relayConfigured` when the server has saved settings. Optional `pendingGifts` lists the caller’s own outstanding gifts across accessible books, with `id`, `title` and `expiresAt`. Returns 404 while book gifts are off, as do the other gift routes. |
| `POST` | `/api/shares/selected` | Create a gift from `{ bookId, selectedAssetIds, personalMessage?, expiresInSeconds? }`. Lifetime defaults to 900 seconds and is bounded to 60–86400 seconds (24 hours). Returns `{ giftUrl, expiresAt, managementToken, relayConfigured }`. A rejected reservation returns 409. Capacity limits return 429. The owner, or a reader when the owner allows it. |
| `DELETE` | `/api/shares/{managementToken}` | Revoke a gift that has not been received. |
| `DELETE` | `/api/shares/sent/{id}` | Revoke one of the signed-in sender’s pending gifts using its inventory ID. The ID cannot open the gift. |
| `GET` | `/api/books/{book_id}/download` | Zip download of all the book's audio files, sent as it is read. `Content-Length` is exact; ranges are not supported. If a file changes during the download, the connection closes before the declared length. Subject to `max_book_download_gib` and `max_concurrent_book_downloads`. |
| `GET` | `/api/books/{book_id}/readalong.epub` | Download the paired EPUB with embedded audio and EPUB 3 SMIL sentence timings. Uses the same book access, media-token authentication, and archive limits as the ZIP download. Requires a paired EPUB, a compatible sync map, and known track durations. The sync file advertises the endpoint as `readalongExportUrl`. |
| `DELETE` | `/api/books/{book_id}/download` | Delete the server's local copy. Admin only; Libation catalog state, progress, metadata overrides, and access grants are retained for later redownload. |
| `GET` | `/api/books/{book_id}/progress` | Playback progress for the current user and book. |
| `PUT` | `/api/books/{book_id}/progress` | Save playback progress for the current user and book. |
| `PUT` | `/api/books/{book_id}/progress/resend` | Save a place the server never answered, sent again without the listener doing anything. Same body and response as `PUT .../progress`, but `baseUpdatedAt` is required, and `intentionalSeek` or `intentionalRegression` returns `400`. Older servers return `404` and store nothing; do not fall back to `PUT .../progress`, which on some of them would replace a newer place. |
| `PUT` | `/api/books/{book_id}/completion` | Mark the book finished or unfinished for the current user. Manual changes use `{ "finished": true }`, preserve position, and do not invent a dated reading-history event. Natural completion also sends `trackId`, `positionSeconds`, `bookPositionSeconds`, and `durationSeconds` so the final position, status, and actual completion are stored atomically. |
| `PUT` | `/api/books/{book_id}/volume` | Set the current user's playback gain for the book. Body `{ "volumeGain": number }`, a linear multiplier clamped to `0.5`–`16.0`. Returns the updated book. |
| `GET` | `/api/books/{book_id}/clips` | The current user's clips for the book, in listening order: `{ "clips": [...], "canExportAudio": bool }`. `canExportAudio` is false when the server has no ffmpeg. |
| `POST` | `/api/books/{book_id}/clips` | Save a clip. Body `{ "startSeconds": number, "endSeconds": number, "title": string \| null, "note": string \| null, "id": string }`. Positions are whole-book seconds; the range is fitted to the book and must be 1–300 seconds long. `id` is optional: 32 lowercase hex characters chosen by the client make the request safe to repeat, and a repeat returns the clip as first stored. Returns the clip. |
| `PUT` | `/api/books/{book_id}/clips/{clip_id}` | Replace a clip's range, title, and note. Same body as saving, without `id`. Returns the clip. |
| `DELETE` | `/api/books/{book_id}/clips/{clip_id}` | Remove a clip. Returns 204, including when it is already gone. |
| `GET` | `/api/books/{book_id}/clips/{clip_id}/audio` | The clip as an AAC `.m4a` attachment, encoded on request and joined across tracks when it spans them. Requires ffmpeg; 404 otherwise. One export runs at a time. |
| `GET` | `/api/books/{book_id}/highlights` | The current user's ebook highlights for the book: `{ "highlights": [...] }`. Supports `ETag`. |
| `PUT` | `/api/books/{book_id}/highlights/{highlight_id}` | Save or replace a highlight. The id is 32 lowercase hex characters chosen by the client, so a repeat is safe. Body `{ "companionId": string \| null, "cfi": string, "text": string, "chapter": string \| null, "note": string \| null, "editedAt": string }`. Returns the stored highlight, which is a later change if there was one. Returns 410 if the highlight was removed at or after `editedAt`, and 409 when the book is full or the id is used in another book. |
| `DELETE` | `/api/books/{book_id}/highlights/{highlight_id}` | Remove a highlight. Takes an optional `?editedAt=`. Returns 204, including when it is already gone or was changed later and so is kept. |
| `GET` | `/api/books/{book_id}/rating` | The current user's rating of the book: `{ "rating": "loved" \| "liked" \| "fine" \| null }`. |
| `PUT` | `/api/books/{book_id}/rating` | Rate the book with `{ "rating": "loved" }` (or `liked`, `fine`), or `{ "rating": null }` to clear it. Returns the stored rating. The year in review lists loved books first and books rated `fine` last. |
| `PUT` | `/api/books/{book_id}/auto-volume` | Turn the suggested gain on or off for the current user's copy of the book. Body `{ "enabled": boolean }`. Turning it on also clears the user's own level for the book. Returns the updated book. |
| `POST` | `/api/library/rescan` | Re-scan `library_root` for changes. Admin only. |
| `POST` | `/api/library/upload` | Upload audio as a new library folder. Administrators send `bookName` and repeated multipart `files` fields with at least one audio file and optional matching UTF-8 `.cue` sheets (up to 1 MiB each). Subject to `max_upload_gib`. |
| `POST` | `/api/books/{book_id}/ebook` | Pair one validated, unencrypted EPUB with an existing book. Admin only; multipart field `file`. Limited to 64 MiB or `max_upload_gib`, whichever is lower. Does not overwrite files; refuses books with an existing paired EPUB or sync map. Returns the refreshed book list. |
| `GET` | `/api/library/faststart` | Report which MP4/M4B files still keep their `moov` index behind the audio. Admin only. |
| `POST` | `/api/library/faststart` | Start a faststart conversion job. Admin only; body `{ "bookId": string \| null, "includeActive": bool }`. Returns `{ "jobId": ... }` to poll on `/api/jobs/{job_id}`. |

Generator status includes `canToggle`, indicating whether the owner can enable or disable the runtime independently of `managed` package management. A generator found on `PATH` reports `managed: false` and `canToggle: true`. It stays enabled by default, including when upgrading with an older experimental settings file. Disabling it stops new sync jobs, scheduled generation, and sentence following without deleting maps or listening progress. Re-enabling restores availability. An explicit `alignment_cli_path` reports `canToggle: false` and stays enabled.

Book responses include `hasCoverOverride`, `coverArtContentType`, and a versioned `coverArtUrl`; use the returned URL after changes. Cover reads retain book-access restrictions and ETag validation. Uploads never rewrite audio: a managed hidden image sidecar lives in the writable book folder and the metadata store records its selection. Both are needed to preserve an override in a backup or move. Invalid uploads leave the current cover unchanged.

A clip is `{ "id", "bookId", "startSeconds", "endSeconds", "title", "note", "createdAt", "updatedAt" }`. Clips belong to the reader who saved them, follow the same book-access rules as the book, are removed with the account, and are included in server backups. Saving, changing, or exporting a clip never reads or writes playback progress.

A highlight is `{ "id", "bookId", "companionId", "cfi", "text", "chapter", "note", "createdAt", "updatedAt" }`. `cfi` is an EPUB canonical fragment identifier for the passage, and `companionId` names the extra file it is in, or is null for the book's own ebook. The id follows the file's path, so renaming or moving an extra file leaves its highlights without a file to show them in; highlights in the book's own ebook are not affected. Text is limited to 10,000 characters, a note to 5,000, and a book to 2,000 highlights per user. Highlights follow the same ownership, access, account removal, and backup rules as clips.

The last change made to a highlight wins, in whatever order changes arrive. `editedAt` is when the change was made, an RFC 3339 time with milliseconds; it becomes `updatedAt`. Without it the change counts as made now, a time in the future is taken as now, and one that cannot be read returns 400. The server remembers each user's latest 5,000 removals, without their text, so that an older save cannot bring a highlight back. A save made after the removal does. Lists and backups leave removals out.

#### Faststart conversion

MP4-family files (`.m4a`, `.m4b`, `.mp4`) written without `-movflags +faststart` store their `moov` index after the media data, so a player must fetch the end of the file before it can start. The status response reports `enabled` (whether ffmpeg was found), `ffmpegPath`, `ffprobePath`, `verificationLimited` (ffprobe missing), the `mp4Files`/`optimizedFiles`/`pendingFiles`/`unreadableFiles` counts, `pendingBytes`, an `activeJobId`, and a `books` array of `{ bookId, title, pendingFiles, pendingBytes, inUse }`.

Conversion is deliberately conservative and never edits a file in place:

- Only files whose top-level boxes parse cleanly and put `mdat` ahead of `moov` are candidates. Anything unreadable, truncated, or already faststart is left alone, as is a file that is no longer a regular file inside the library (for example, one replaced by a link) when the job reaches it.
- Each file is remuxed with `-c copy` to a temporary file beside the original. Audio and cover art are copied verbatim and tags and chapters are carried across. The QuickTime `bin_data` chapter *text track* that Audible-derived M4Bs carry is deliberately not copied — the mp4/ipod muxer cannot write it back — and is regenerated from the chapter list instead.
- The result must parse as faststart, keep at least half the original's size, and — when ffprobe is available — match the original's duration and audio stream count and keep at least as many chapters and cover-art streams. A failed check, or a remux that runs far longer than a file of its size should, discards the copy and leaves the original in place.
- The verified copy replaces the original with a single atomic rename, with a hard link held until the rename lands so an interrupted conversion cannot lose a book. Book and track identity is keyed on library paths, so listening progress survives.
- Books whose saved position moved within the last 15 minutes are skipped, since somebody is likely listening; `includeActive: true` converts them anyway.
- Only one conversion job runs at a time, and free space is checked before each file. The library is rescanned when the job finishes.

Requires ffmpeg on `PATH` or `ffmpeg_path` in `server.config`; the control reports itself as unavailable otherwise.

Audio tracks are streamed with HTTP range requests for seeking. The exact track URL is included in the book detail response.

Book responses carry a `sharedProgress` array describing what the *other* accounts on the server have done with the book — `userId`, `username`, `status` (`inProgress` or `finished`), `percentComplete`, and `updatedAt`, plus `rating` (`loved`, `liked`, or `fine`) when that reader has rated the book or another edition of its work. Sharing is reciprocal and controlled by each account's `shareProgress` flag, which defaults to on: an account that has turned sharing off is omitted from everyone else's `sharedProgress` and receives an empty array itself. Books nobody else has started omit the field entirely.

If a reader finished another edition linked to the same work, a book listing or detail response shows this edition as `finished` even when it has no saved playback position of its own. The inherited summary starts at position zero; `GET /api/books/{book_id}/progress` remains `null` until this edition has its own checkpoint. A completion choice or listening progress on this edition takes priority. Shared progress follows the same rule for readers who have opted into sharing.

#### Companions

Every document and picture found beside a book's audio is listed in the book's `companions` array, each classified by what it holds rather than by its extension:

```json
{
  "id": "3f9c…",
  "fileName": "The Hobbit - Maps.pdf",
  "extension": "pdf",
  "contentType": "application/pdf",
  "url": "/api/books/{book_id}/companions/3f9c…",
  "kind": "supplement",
  "sizeBytes": 8123456,
  "pageCount": 12,
  "imageCount": 14,
  "textCharacters": 380
}
```

`kind` is `book` for the text the narrator reads, `supplement` for a supporting document such as a PDF of maps, illustrations, or track listings, or `image` for a loose picture file. The judgement compares the document's text against the amount a narration of the book's length implies, so a picture book's short EPUB is still the book and a captioned atlas beside a ten-hour audiobook is not. `unreadable: true` marks a document that could not be opened or exceeded the analysis limits; it is offered as the book rather than hidden. EPUB analysis stops after processing 100,000 markup tags in a spine document; exceeding this limit also rejects EPUB uploads and automatic alignment. The counts are present for documents only; PDF counts are sampled and scaled. `readingFile` remains the primary `book`-kind companion (EPUB preferred) for older clients.

The scanner starts document analysis on the same open file it used to record `sizeBytes`. If another file takes its place during the scan, the counts and `kind` can still describe the original file. In-place edits can affect the analysis, and a retry with a larger memory allowance opens the path again.

The EPUB reader requests package metadata, stylesheets, and the current chapter through the entry route. Images and fonts load when their chapter uses them, so opening a large illustrated book does not require downloading the entire archive. Complete downloaded copies still open locally; older servers fall back to the whole-file route. Audio continues to use byte ranges. On iOS, AVPlayer alone fetches the audio; native metadata and position drive a source-free web control clock. Volume boost loads track metadata only for the active queue item. M4B files with their index at the end can also benefit from the existing faststart maintenance operation.

#### Sync maps

Sync administration endpoints (administrator only):

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/api/sync-schedules` | List persisted individual schedules and their outcomes. |
| `PUT` | `/api/sync-schedules/{book_id}` | Schedule with `{ "runAt": <Unix milliseconds> }`. |
| `DELETE` | `/api/sync-jobs/{job_id}` | Remove a queued or paused sync and its saved sections, or dismiss a completed, failed, or cancelled result. Returns 204; running jobs return 409. Dismissal persists across restarts and leaves maps, chapter reports, and listening progress unchanged. Admin only. |
| `PATCH` | `/api/sync-jobs/{job_id}` | Send `{ "action": "up" }`, `down`, `pause`, or `resume`. Up/down moves a queued job one place. Pause interrupts the current section and retains completed chapters or tracks; queued jobs pause immediately. Resume appends a paused job to the queue and repeats the unfinished section. Returns the job; incompatible states return 409. Admin only. |
| `DELETE` | `/api/sync-schedules/{book_id}` | Cancel a schedule before it joins the queue, or dismiss a finished schedule result. |
| `GET` | `/api/sync-sweep` | Nightly rule, `pendingCount` (missing or outdated maps), and `eligibleCount`. |
| `PUT` | `/api/sync-sweep` | Save `{ "enabled": true, "localTime": "01:00", "timeZone": "America/New_York", "booksPerNight": 2 }`. Limit: 1–100, default 2 when omitted. |
| `POST` | `/api/sync-sweep/run` | Queue all missing and outdated maps immediately; skips active jobs and individual schedules. Returns `queued`, `skipped`, and `error`. |

Nightly sweeps queue at most `booksPerNight` missing or outdated maps per run; the immediate run endpoint is not limited by that setting. Changing the rule to `enabled: false` stops future batches without cancelling queued work. Scheduled starts more than 15 minutes late are skipped; nightly rules advance to their next local occurrence. Job summaries include optional `queuePosition` (ascending queue order) and `pauseRequested`. The status `paused` retains saved sections; a running job with `pauseRequested: true` is stopping its current section. Completed sections remain saved; resuming repeats the unfinished section. Accepted jobs and the latest finished result per book survive restarts. A new finished sync replaces older completed, failed, or cancelled results for that book; queued, running, paused, and other job kinds are retained. Previously saved duplicate results are consolidated during startup. Dismissing a result does not change book eligibility or its saved grade. Submitted schedules record their completed, failed, or cancelled outcome before the job result is removed. Interrupted books resume from the last completed section after the library and generator become available. Paused books remain paused. Before a server update launches its updater, sync workers stop and the queue is saved for automatic recovery. Updates repeat unfinished sections rather than waiting for them to finish; manually paused jobs are left paused. Failed or cancelled update preparation releases the queue on the current server.

Books that can be followed expose a `syncFile` object (`fileName`, `source`, `url`, `readalongExportUrl`, `outdated`, and, once graded, `quality`). `source` is `sidecar` for an aligned `.sync.json` beside the book or `generated` for one produced by the alignment job. Books without an aligned map have `syncFile: null`. `outdated` recommends remapping an older OperaLibre-generated map but does not prevent playback. Generated maps include `mappingRevision`, advanced only for improvements that warrant remapping, independently of the map schema or application release. A missing `mappingRevision` is treated as 0; a lower revision marks a generated map outdated, while equal or higher revisions remain current. Third-party maps without this provenance are not marked outdated. The sync map itself is JSON:

```json
{
  "version": 2,
  "mappingRevision": 1,
  "generator": "echogarden",
  "precision": "sentence",
  "fragments": [
    {
      "startSeconds": 1.15,
      "endSeconds": 2.74,
      "href": "text/ch1.xhtml",
      "text": "The meadow was quiet in the early morning light.",
      "words": [[1.15, 1.31, 0, 3], [1.31, 1.72, 4, 6]]
    }
  ]
}
```

`startSeconds`/`endSeconds` are book-absolute positions (across all tracks), `href` is the EPUB spine document as written in the OPF manifest, and `text` is the sentence to locate and highlight inside that document. `words` (optional) times each word as `[startSeconds, endSeconds, offsetUtf16, lengthUtf16]` inside `text`. `precision` is `sentence` for a forced alignment. Legacy estimated maps are not served as sentence alignments. Version 1 maps, which carried sentences only, are still accepted.

#### Sync grades

`quality` summarizes the served map's grade as `{ "grade": "poor", "flagged": 2 }`, where `grade` is `good`, `review`, `poor`, or `failed` and `flagged` counts chapters graded below `good`. It is absent until the map is graded: maps written by the alignment job are graded as they are saved, and other maps are graded in the background after a library scan. Grading never changes the map. Administrators can fetch the chapter detail from `/api/books/{book_id}/sync/report`:

```json
{
  "mapGeneratedAt": "1791504810",
  "mapSize": 4937055,
  "graded": "run",
  "grade": "poor",
  "chapters": [
    {
      "index": 7,
      "label": "Chapter 7",
      "startSeconds": 10500.0,
      "endSeconds": 12000.0,
      "textCoverage": 0.62,
      "gapSeconds": 412.0,
      "skippedText": 0,
      "status": "aligned",
      "diagnosis": {
        "cause": "noisy-audio",
        "evidence": { "recognizedWords": 1210, "wordsInText": 0.57, "windows": 9, "unanchoredWindows": 5, "recognitionRetries": 7 },
        "fix": { "kind": "auto", "action": "larger-model", "attempted": true }
      },
      "grade": "poor"
    }
  ],
  "languageOverride": null
}
```

`graded` is `run` when the alignment job graded its own result and `estimate` when an existing map was graded without realigning. Chapters are the stretches the book is aligned in, in book order, with book-absolute times. `textCoverage` is the share of the chapter's text (ignoring whitespace) covered by sentences, not counting `skippedText`, the UTF-16 units of edition-only text a run deliberately left unmatched. `gapSeconds` is the audio in the chapter that holds the reader's place without a sentence. A chapter is `good` with at least 95% coverage and no more than 5% of its audio unmatched, `review` with at least 80% and no more than 20%, and `poor` otherwise. A chapter with `status: "empty"` has no text and `grade: null`. A chapter whose last run could not align it has `status: "kept-previous"` when it kept an earlier map's sentences or `"failed"` when it has none (the map holds the reader's place with a recovery gap instead); both are graded `failed`, the worst grade, and carry `error`, the error's first line, and, when the error runs longer, the whole text as `errorDetail`. The book's `grade` is the worst grade among chapters of at least two minutes, or among all chapters when none is that long. `languageOverride` is the language set with `PUT /api/books/{book_id}/sync/language`, or null.

A whole-book sync whose chapters partly fail still completes and publishes its map; it fails, leaving the served map untouched, only when its first three chapters or all of its chapters fail, or when no chapter produced a single sentence. Sync jobs listed by `/api/jobs` add `failedChapters`, `[{ "index": 12, "label": "Chapter 12", "cause": "runtime-crash" }]`, when a completed sync could not align some chapters, and `chapters` in the same shape, without `cause`, for a job that re-runs only those chapters. Both are omitted when empty. A failed sync job adds `cause`, and for `language-mismatch`, `heardLanguage`, the language its narration was heard in.

#### Diagnoses

Chapters graded `poor` or `failed` by a run carry a `diagnosis`, as does any chapter whose timing came from an automatic fix. Estimated reports have none. `cause` is a stable code, also used for a failed job's `cause` and a failed chapter's `cause` in `failedChapters`; clients should treat an unrecognized code like `unknown`:

| `cause` | Meaning | `fix.kind` / `fix.action` |
| --- | --- | --- |
| `runtime-crash` | The alignment runtime exited without a result or was killed. | `auto` / `retry-other-model` |
| `noisy-audio` | Recognition heard little speech, or windows found no clear match in the text. | `auto` / `larger-model` |
| `chapter-mismatch` | The chapter's opening speech matches another chapter's text clearly better than its own. | `auto` / `match-other-chapter` |
| `language-mismatch` | A sample of the audio was detected as a language other than the one recognition used. | `suggested` / `resync-language` |
| `edition-mismatch` | Plenty of clear speech, but few of its three-word runs are in the chapter's text. | `none` |
| `runtime-missing` | The alignment runtime or ffmpeg could not be started. | `none` |
| `audio-unreadable` | ffmpeg could not extract the audio. | `none` |
| `timeout` | A step exceeded its time limit. | `none` |
| `language-guess` | The aligner guessed an unsupported language for the text. | `none` |
| `unknown` | Anything else; see `error` and `errorDetail`. | `none` |

`evidence` holds only the measures that informed the diagnosis: `heardLanguage` and `labelledLanguage` (the language recognition used, from the EPUB or `languageOverride`), `matchingChapter` (`{ "index", "label" }`), `recognizedWords`, `wordsInText` (the share, 0 to 1, of recognized three-word runs found in the chapter's text), `windows`, `unanchoredWindows`, and `recognitionRetries`. An `auto` fix runs in the same job, after the first pass over the chapters, at most once per chapter and cause; `attempted` says it ran, and `applied` that the chapter's timing now comes from it, which happens only when it improved the chapter's grade. A `suggested` fix is never applied by the server: for `resync-language`, set the book's language to `evidence.heardLanguage` with `PUT /api/books/{book_id}/sync/language` and sync again.

#### Re-running chapters

`POST /api/books/{book_id}/sync/generate` with `{ "chapters": [12, 13] }` aligns only those chapters, by their report `index`, then splices them into the served map: their old sentences and the recovery gaps inside them are replaced, the rest of the map is unchanged, the map gets a new `generatedAt`, and those report entries are regraded. A re-run chapter that fails keeps its previous sentences and records the new error; if every requested chapter fails, the map is unchanged and the job fails. The request needs a generated map that is not outdated, a report that is current for it, and a book that still divides into the same chapters (same labels and times) as the report; otherwise it returns 409 with a message saying to re-sync the whole book. An empty list returns 400. A request already covered by a queued whole-book sync, or by a queued re-run of the same chapters, returns that job; any other request for a book with a queued re-run returns 409.

Reports include `mapDigest`, the SHA-256 digest of the map they describe. Replacing a map invalidates its report even when its size and generation time stay the same. Estimated coverage only credits sentences whose document and text match the chapter's EPUB sections.

#### Playback progress

Progress updates use JSON with the current track and timing fields:

```json
{
  "trackId": "track-id",
  "positionSeconds": 123.4,
  "bookPositionSeconds": 456.7,
  "durationSeconds": 36000.0,
  "updatedAtMs": 1753200000000,
  "sentAtMs": 1753200000500,
  "baseUpdatedAt": "1753199999000",
  "recording": { "id": "a9c120344f815dad286c9a983057fed2", "sequence": 1 },
  "intentionalRegression": false,
  "intentionalSeek": false
}
```

`updatedAtMs` is the optional client-side epoch-millisecond timestamp of when the position was recorded. `sentAtMs` is the optional client clock reading when the request was sent; together they let the server correct clock skew while retaining the age of an offline checkpoint. For writes without `baseUpdatedAt` or a confirmed continuation of the same recording, a recorded timestamp meaningfully older than the stored copy causes the write to be refused and the stored progress returned unchanged. Accepted writes receive a server-issued, monotonically increasing `updatedAt` revision.

`baseUpdatedAt` is the optional exact `updatedAt` string last observed from the server before recording this checkpoint. When a stored checkpoint exists and its revision differs, the write is refused unless its recording identity proves that it continues the same local recording. An intentional seek from a different recording still requires the current revision. When the base matches, recording age does not reject the write: a later checkpoint recorded offline can safely follow an acknowledged earlier save from the same device. Position and reset guards still apply. Revision rejection prevents a delayed automatic save from undoing a rewind received first from another device. Send an empty string when no server checkpoint has been observed. A missing server record can be initialized regardless of the base; omitting both revision and recording metadata retains legacy timestamp and position guards. Keep the original base with offline checkpoints: if another device changes the server revision meanwhile, the server copy wins. Adopt the returned server position and revision before recording subsequent checkpoints rather than retrying the same old position with a new base.

`recording` is optional and identifies an ordered sequence of local checkpoints. Create a random 32-character hexadecimal `id`, persist it before sending, and increment `sequence` for each new checkpoint (a positive integer no greater than 9007199254740991). Retain this ID across your local edits, offline retries, and your own acknowledgments; start a new ID after adopting another client's position. Never inherit a fetched ID without a matching locally recorded receipt. A later checkpoint in the same line of edits can continue after a lost response, even with the original older base revision. A different client's write, completion change, or backup restore ends that lineage. Reordered sequences are refused; position and reset guards still apply. Exact retries with the same ID, sequence, and normalized position return the existing revision without another save. These fields are stored durably and returned by GET and PUT progress. Clients that omit them retain the previous contract.

An active player should base automatic ticks on the position it actually restored, adopted or saved. Reading another window’s journal entry cannot establish that the active audio clock moved there. Clients that share a journal across windows should give each new edit a random 32-character hexadecimal `recording.editId`. When continuing a recording, set `parentEditId` to the preceding edit ID (use the recording ID for a legacy parent). Preserve these values on retry. Two automatic edits with the same recording, sequence and parent can arrive in either order. The server keeps the furthest book position. A sibling cannot supersede a deliberate seek. To continue across skipped edits, include a 32-character hexadecimal `branchId`. Use the first edit ID for a new branch. Keep it only while editing the last checkpoint this writer issued. When continuing from another writer, a stale local copy or a reload, start a fresh branch and include the observed branch ID and its sequence in `priorBranches` (an object mapping IDs to numbers). Carry these entries through pending edits. An accepted response establishes a new base and omits this history. Automatic edits on different branches can also arrive with different sequences when a window skips an intermediate save. The server keeps the furthest position if both branches share the recording and the incoming edit observed the last deliberate seek. Its base revision or its branch history can establish this, including when a player restored a pending seek before its reply arrived. The server maintains this boundary in `recording.forkBase`. A request with an older base can still continue by naming the stored edit as its parent, continuing its branch, or covering its sequence in the observed branch history. Legacy recordings without branch IDs retain their original sequence ordering. The server records seek intent itself and returns it as `recording.deliberate` when applicable.

The native progress PUT response includes an `accepted` boolean alongside the resulting progress fields. `true` means this write was saved or recognized as an exact retry of an already-saved checkpoint; `false` means a guard rejected it and the existing server checkpoint is being returned. Matching positions alone do not imply acceptance. Clients should use this explicit outcome when advancing the base revision of their queued changes. GET progress responses do not include `accepted`. Lost-confirmation recovery requires both an updated app and server, and applies to checkpoints sent with recording metadata.

`intentionalRegression` (optional, default `false`) marks a deliberate backwards jump — the listener restarting a book, scrubbing, or picking an earlier chapter. Without it, a write within the first 60 seconds of a book that would erase more than 5 minutes of stored progress is refused: a near-zero write with a fresh timestamp is the signature of a client that failed to restore its position, which the timestamp check cannot catch. The server acknowledges up to 2 seconds of backward clock drift on the same track while retaining the saved position. Larger automatic rewinds are refused. An intentional seek or regression can move backwards, subject to the revision, staleness, and near-zero guards; large accepted drops preserve the previous checkpoint for recovery.

`intentionalSeek` (optional, default `false`) marks any user-initiated jump, forward or backward. An accepted checkpoint's position difference is excluded from listening-time and streak statistics.

Progress responses may include `finishedOverride`. `true` or `false` records the reader's explicit completion choice; when absent, completion continues to be inferred from playback position. The choice is carried onto later checkpoints, with one exception: an `intentionalSeek` write that lands within the first 60 seconds of a book marked finished clears the override, because that is a listener starting the book over. Automatic position reports never clear it.

#### Per-book volume

Audiobooks are mastered at very different levels, so `volumeGain` is a per-listener, per-book correction rather than a device setting: it is stored beside progress (keyed by user and book) and follows the listener to every client they sign in from. Every book in `/api/books` carries the gain the caller should play it at as `volumeGain`; `1.0` means the file's own level.

`volumeGainSource` says where that gain came from: `manual` (the listener set it, including setting it back to `1.0`), `auto` (the suggested gain below), or `default`. A level the listener sets always wins. `autoVolume` is the listener's switch for the suggested gain on that book, `true` unless they turned it off.

When ffmpeg is available, the server measures each book in the background after a scan, by decoding about six minutes of short samples spread across its tracks. Files are only read. Books are measured again only when their audio changes. A measured book carries `audioAnalysis`:

| Field | Meaning |
| --- | --- |
| `integratedLufs` | Integrated loudness (EBU R128) of the samples. |
| `truePeakDbtp` | Highest true peak found in the samples. |
| `trackSpreadLu` | Loudest minus quietest track, for books with two or more tracks over a minute long. |
| `channelImbalanceDb`, `louderChannel` | Left/right RMS difference and the louder side, for stereo files. `60` means one channel is silent. |
| `flags` | Any of `quiet` (below -24 LUFS), `inconsistent` (tracks differ by more than 5 LU), and `lopsided` (channels differ by more than 3 dB). |
| `suggestedGain` | Linear gain toward -18 LUFS, or `1.0` for books within 3 LU of it. Boosts stop where the sampled true peak would pass -1 dBTP, and the gain stays within `0.5`–`16.0`. |

Without ffmpeg there is no analysis: books carry no `audioAnalysis` and play at the listener's own level or `1.0`. Channel balance is reported but not corrected.

Applying it is the client's job, and above unity it needs an engine that can exceed the media element's ceiling — a Web Audio gain node, or the platform's own mixer. A client that cannot do that should still honour gains below `1.0`.

#### The reading log

Playback progress answers "where am I in this book" and is overwritten on every checkpoint. The reading log answers "what did this reader actually do" and keeps one current row per listening session.

SQLite holds one row per **session** — a continuous stretch of listening, coalesced in memory from the client's checkpoints and closed after a ten-minute gap. Each row carries the book, the work, start and end timestamps, seconds actually listened, the whole-book positions at either end, and the reported playback speed, client, and UTC offset. Open sessions are written through once a minute, when they become idle, and during graceful shutdown. A hard crash can lose only the unflushed tail of an in-progress sitting.

Seconds listened come from the same validated forward position movement the daily activity totals use: deliberate seeks contribute nothing, and movement is capped against elapsed wall-clock time. Scrubbing to the end of a book is not listening to it.

SQLite also holds one immutable row per book that playback carries across the **crossing** into finished, so a client re-sending the same state cannot log a book twice while a genuine re-read logs a second time. Merely marking a book finished changes its library status without assigning today's date to an older or unknown reading. Each row carries an `EditionSnapshot` — title, author, narrator, runtime, ASIN, ISBN, publisher, series, genres — copied out of the library at the moment of completion. That snapshot is what makes a completion durable: it stays readable after the audio is deleted, re-downloaded in another encoding, or replaced by a different edition.

`speed` and `client` are optional on `PUT /api/books/{book_id}/progress` and, when valid, are retained with the session that reported them.

#### Works

Book identity is byte identity: a re-encode, a different rip, or another edition is a different book, which is the right answer for playback and the wrong one for a reading history. A **work** sits above those editions and collects them, so a history follows the reader across re-downloads and replacements. Progress stays keyed by book; a work is a view, never a replacement.

Editions are matched to works in tiers: an administrator's manual link, then an exact ASIN, then an exact ISBN, then a normalized title and author whose runtimes agree within 15%. A title and author that agree while the runtimes do not — an abridgement, a dramatization, a missing duration — becomes a **suggestion** for an administrator rather than a silent merge. Manual links and rejections are permanent and survive rescans.

#### Libro.fm accounts and imports

These routes operate only on the authenticated user's Libro.fm accounts. A user can connect multiple accounts, with cached purchases carrying their `accountEmail`.

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/api/me/libro` | Account summaries (email, nickname, last refresh), cached purchases, accessible local book IDs, and the user's jobs. Tokens are never returned. |
| `POST` | `/api/me/libro` | Connect with `{ "email": "…", "password": "…" }`; save the returned token and queue library refresh. Password is not retained. |
| `PATCH` | `/api/me/libro` | Rename one account with `{ "email": "…", "nickname": "…" }`. Nickname: at most 80 characters, with no control characters. Returns `204`. |
| `DELETE` | `/api/me/libro` | Remove the selected account and its cached purchases; keep imported audio. Use `?email=...` when multiple accounts are connected. |
| `POST` | `/api/me/libro/refresh` | Queue refresh of all connected accounts; returns `{ "jobId": "…" }`. |
| `POST` | `/api/me/libro/books/{isbn}/import` | Queue one owned purchase for import; `?email=...` selects its account. Grants the importing user access after indexing. |

Jobs use `libro-refresh` and `libro-download`. Imported ISBNs have stable folders
and `.libro-book.json` metadata sidecars. Library updates preserve manual metadata
overrides. No account token or signed download URL is returned to the frontend.

The optional watched-folder routes remain administrator tools:

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/api/libro` | Watched server folder, latest import items, last check, error, and latest job. Admin only. |
| `PUT` | `/api/libro` | Save `{ "folder": "/absolute/server/path" }`, or `null` to stop watching. Owner only. Existing imports are kept. |
| `POST` | `/api/libro/scan` | Queue a deduplicated import check; returns `{ "jobId": "…" }`. Admin only. |

Imports use the normal upload limits and access rules. Settings and receipts
are host-local; see [Libro.fm Import](libro.md) for supported layouts and status
semantics. Job kind is `libro-import` and uses the standard jobs endpoints.

#### Libation (optional)

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/api/libation/status` | Configured accounts, auth state, last successful refresh, automatic-import account IDs, and any pending sign-in. Admin only. |
| `GET` | `/api/libation/setup` | Installation, browser sign-in capability, settings readability, storage checks, and busy state. Admin only. |
| `PUT` | `/api/libation/accounts/{profile_id}/auto-import` | Enable or disable future automatic imports with `{ "enabled": true }`. Admin with direct-download access only. |
| `POST` | `/api/libation/accounts/login/start` | Start an external-browser Audible sign-in for a new account or reconnect a managed or existing shared-profile account. Admin only. |
| `POST` | `/api/libation/accounts/login/{session_id}/complete` | Submit the final Amazon/Audible response URL and finish sign-in. Only the administrator who started it, or an owner. |
| `DELETE` | `/api/libation/accounts/login/{session_id}` | Cancel a pending account sign-in. Only the administrator who started it, or an owner. |
| `PUT` | `/api/libation/accounts/{profile_id}` | Rename a managed Audible account. Admin only. |
| `DELETE` | `/api/libation/accounts/{profile_id}` | Remove a managed account and its isolated Libation profile. Owner only. |
| `GET` | `/api/libation/books` | Audible library known to Libation. While a download, refresh, or sign-in is using Libation, this is the last list it exported and the response has `x-operalibre-stale: true`; ownership and access are still current. Returns `503` with `Retry-After` when there is no list yet. |
| `GET` | `/api/libation/covers/{picture_id}` | Audible cover-art proxy. Accepts the media token. `size=thumb` prefers Libation's 300-pixel copy. |
| `POST` | `/api/libation/sync` | Refresh Libation's library scan. Authenticated readers may call it; non-administrators are subject to the configured per-account hourly limit. |
| `POST` | `/api/libation/books/{asin}/liberate` | Download one title. Admin or directly permitted reader. Returns `429` at 100 unfinished downloads per user or 1,000 saved downloads overall. |
| `POST` | `/api/libation/accounts/{profile_id}/books/{asin}/liberate` | Download one title through the selected Audible account. Admin or directly permitted reader, with the same unfinished-download limits. Duplicate requests reuse the existing job; a concurrent retry during registration returns `409`. |
| `POST` | `/api/libation/liberate-all` | Download all eligible titles. Admin only. |
| `GET` | `/api/libation/access` | Libation availability and the signed-in reader's direct/approval policy. |
| `GET` | `/api/libation/requests` | The account's own requests; authorized approvers receive all requests. |
| `POST` | `/api/libation/requests/{asin}` | Submit a per-title approval request. Body `{ "profileId": string \| null }`. The stored title is the one the selected Audible library lists; a `title` in the body is ignored. Returns `404` when that library does not list the title. |
| `PUT` | `/api/libation/requests/{request_id}/decision` | Approve or decline another account's request. Approval permission required. |
| `GET` | `/api/jobs` | List background jobs, newest first (the server keeps the most recent 50). |
| `GET` | `/api/jobs/{job_id}` | Poll a background job (e.g., liberation download). |

Libation status, setup checks, account changes, download-all, and the job listing require an administrator. Refresh is also available to authenticated readers with the configured rate limit. Account removal requires an owner. Download-all also requires direct-download access, while request decisions require the separate approval permission. Authenticated accounts can browse the catalog in installed apps; one-title downloads require direct access or an approved request. Account-aware requests include `profileId` so duplicate ASINs owned by multiple Audible accounts remain distinct. A requester cannot approve their own request. If Libation is not configured, acquisition endpoints respond with an explanatory error.

Libation download jobs enforce `max_upload_gib` per title, including temporary files, and monitor `min_download_free_gib` on the library volume. Budget failures set the job to `failed` and discard staged files. Accepted single-title and bulk download intent persists across server restarts. Approved requests retain their decision; retrying a failed approved request reuses that approval. Recovered jobs receive new job IDs, so clients should reload requests and jobs after a restart. The same checks apply to approved requests and each title in download-all. Existing local titles are reused.

`autoImportAccountIds` and `lastSuccessfulRefresh` are additional status fields. `pendingLogin`, when present, has the same `sessionId`, `profileId`, `loginUrl`, and `expiresAt` fields returned by sign-in start. It appears only for the administrator who started the sign-in and for owners; other administrators see the account's `connectionState` as `signing_in`. Automatic imports baseline the account catalog when enabled, exclude Audible Plus titles, and run after a successful account refresh. They never grant additional reader access. Existing clients can ignore these added fields.

## OPDS

The server publishes an [OPDS](https://opds.io/) catalog so generic reading apps can browse and download the library:

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/api/opds` | Navigation-feed root. |
| `GET` | `/api/opds/books` | Acquisition feed, one entry per book with per-track download links. |

Both feeds authenticate with the media token as a `?token=` query parameter (HTTP Basic is not supported), so the catalog URL to paste into an OPDS client is `http://server:4920/api/opds?token=...`. Bearer authentication is also accepted. The feed supplies separate track acquisitions; a client must support audio downloads and multiple tracks to import a complete audiobook. OPDS does not synchronize playback progress. BookPlayer currently has no OPDS connector; use its Audiobookshelf connection below.

## Audiobookshelf-compatible API (`/abs`)

The server implements a subset of the [Audiobookshelf](https://www.audiobookshelf.org/) API under the `/abs` prefix. In BookPlayer, choose an Audiobookshelf connection, enter `http://server:4920/abs` (or your HTTPS address ending in `/abs`), and sign in with a normal OperaLibre account. The server root and the OPDS URL are not the Audiobookshelf base URL.

Compatibility is client-specific. BookPlayer response decoding and its browse/download HTTP contracts have been tested against a temporary server; the full iOS app and physical-device playback have not been verified. The official Audiobookshelf app requires additional endpoints, including authorization and playback-session synchronization, which are not implemented. See the [compatibility audit](client-compatibility.md) for exact coverage and remaining gaps.

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/abs/status` | Server status for client validation. Public. |
| `GET` | `/abs/ping` | Connectivity check. Public. |
| `POST` | `/abs/login` | Sign in; returns an Audiobookshelf-shaped user object and the default library id. Public. |
| `POST` | `/abs/logout` | Revoke the caller's session token. |
| `GET` | `/abs/api/me` | The current user with media progress and token. |
| `GET` | `/abs/api/libraries` | The single synthetic library. |
| `GET` | `/abs/api/libraries/{library_id}/items` | Paged, filterable library items (author, series, narrator, genre, and tag filters are supported). |
| `GET` | `/abs/api/libraries/{library_id}/filterdata` | Author, series, narrator, genre, and tag facets. |
| `GET` | `/abs/api/libraries/{library_id}/search` | Search books. |
| `GET` | `/abs/api/libraries/{library_id}/collections` | Always empty; collections are not supported. |
| `GET` | `/abs/api/collections/{collection_id}` | Returns 404; collections are not supported. |
| `GET` | `/abs/api/authors/{author_id}` | An author with their items. |
| `GET` | `/abs/api/items/{item_id}` | One library item. |
| `GET` | `/abs/api/items/{item_id}/cover` | Cover art. |
| `GET` | `/abs/api/books/{book_id}/cover` | Media-token-compatible cover alias for clients resolving URLs against `/abs`. |
| `GET` | `/abs/api/books/{book_id}/tracks/{track_id}/stream` | Media-token-compatible byte-range audio alias for those clients. |
| `GET`/`POST` | `/abs/api/items/{item_id}/play` | Open a playback session with the resume position. |
| `GET`/`PATCH` | `/abs/api/me/progress/{item_id}` | Read or write media progress; synced with native OperaLibre progress. |
| `GET` | `/abs/api/items/{item_id}/download` | Download the item archive. |

Author IDs advertised by item metadata and filter data are safe to append as one URL path component, including for names such as `AC/DC`. Use the advertised ID for author details and author filters; the display name remains unchanged. Ordinary names retain their existing IDs. Properly URL-escaped legacy names remain accepted unless they begin with the reserved `~` prefix; refresh those cached IDs from filter data.

Audiobookshelf clients do not send OperaLibre's seek flags. Fresh backwards progress updates of less than 30 minutes are treated as rewinds, including small jumps into the first minute. Stale updates and near-zero writes that erase more than 5 minutes of progress are still refused.

Cover and stream URLs are also mirrored at `/abs/api/books/{book_id}/cover` and `/abs/api/books/{book_id}/tracks/{track_id}/stream` (media token accepted), because some clients resolve content URLs against the `/abs` base while others resolve against the origin. Book-access restrictions apply exactly as on the native API.

## Agent access (MCP)

`POST /api/agent/mcp` is a [Model Context Protocol](https://modelcontextprotocol.io/) server using the Streamable HTTP transport. It answers each JSON-RPC message with a plain JSON response, keeps no MCP session, and returns 405 to a `GET` event stream. It supports `initialize`, `ping`, `tools/list`, and `tools/call`.

It accepts only an agent token from `POST /api/me/agent-tokens`, sent as `Authorization: Bearer olagent_...`; session tokens, cookies, and `?token=` are refused with 401. Agent tokens are refused everywhere else. A token acts for the user who created it with that user's current permissions and book access, narrowed further by its scopes. It reads only that user's own data; other users' progress and the finish feed are never exposed. All agent tools are read-only. `get_book_onto_server` returns `requiresUserAction` for an owned book that needs importing; the listener must add or request it through **Get books** using their normal session. Agent tokens cannot authorize this step.

| Tool | Scope | Returns |
| --- | --- | --- |
| `search_library` | `library` | Books the user can open, filtered by `query`, `author`, `series`, `genre`, and, with `progress`, `status`. Paged with `limit` and `offset`. |
| `get_book` | `library` | One book's details. Chapter titles are listed only up to the user's position, and only with `progress`. |
| `get_series_progress` | `library` | Each series with its books in order and the whole-number positions the server lacks. With `progress`, also the user's finished count and next book. Accepts `series` and `limit`. |
| `get_currently_listening` | `progress` | Started, unfinished books, most recently played first. |
| `get_listening_sessions` | `history` | The user's reading sessions, newest first. Accepts `since` and `limit`. |
| `get_finished_books` | `history` | The user's completions with their edition snapshots. Accepts `since` and `limit`. |
| `get_listening_stats` | `history` | The listening statistics from `/api/profile/stats`, without cover links. Accepts `tzOffsetMinutes`. |
| `get_achievements` | `history` | The profile's achievements, each with `current`, `target`, and `earned`. Accepts `tzOffsetMinutes`. |
| `get_text_so_far` | `text` | Recaps are prepared one at a time, with a 16 MiB limit on the source sync map. Retry a busy response shortly. A book's sync-map sentences that end at or before the user's position, grouped by audio chapter. Finished books return all of them. Accepts `chapter` and `maxCharacters`; a longer chapter keeps its latest text. Books without an aligned sync map use their chapter-note transcripts when chapter notes are on, and otherwise return a tool error. |
| `get_chapter_notes` | `text` | A book's chapter notes. Chapters the user has heard in full return `synopsis`, `summary`, `people`, and `terms`; the current chapter returns only its `synopsis`; later chapters are counted in `chaptersAhead` and left out. `includeSpoilers: true` returns later chapters too, marked `spoiler`. Accepts `chapter`. A tool error while chapter notes are off or the book has none. |
| `find_store_books` | `getBooks` | The user's Audible titles (from `/api/libation/books`) and Libro.fm purchases with short plain-text descriptions, without account emails, and whether they can add Audible titles directly or must request them. Books the user can already open are left out unless `includeOnServer` is set. Accepts `query`, `limit`, and `offset`. |
| `get_book_onto_server` | `getBooks` | Takes `store` (`audible` or `libroFm`), `id`, and for Audible `accountId`. Returns `requiresUserAction` with instructions to add or request the title on Get books, or `alreadyOnServer` with the accessible book's id. It never starts imports or files requests. |

Agent access is an experiment, off until an owner turns it on. While it is off, `GET` and `POST /api/me/agent-tokens` answer 404 and this endpoint answers 403. Successful tool results carry the JSON both as `structuredContent` and as text. `tools/list` includes only the tools the token's scopes allow, and calling any other tool is a JSON-RPC `-32602` error. Removing a token, deleting its user, an administrator resetting its user's password, and a backup restore all revoke it. `lastUsedAt` is updated at most every ten minutes.

## Conventions

- Request and response bodies are JSON unless otherwise noted.
- Errors return JSON of the shape `{ "message": "..." }` with an appropriate 4xx/5xx status.
- Stream bodies (cover art, audio, readalong, zip download) return their native MIME types.

## CORS

Same-origin requests need no CORS configuration. The server allows the official OperaLibre iOS, Android, and macOS app origins by default. For a custom frontend served from a different origin than the API, add its full origin to `allowed_origins` in `server.config` (or put both behind one reverse proxy).
