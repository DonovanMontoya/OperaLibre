# Security model

This page is for people changing OperaLibre. It lists what the project must protect, who it defends against, and the rules that keep those protections in place. Each rule names the code that holds it and, where one exists, the test that fails when it breaks.

To report a vulnerability, use the private process in [the security policy](https://github.com/DonovanMontoya/OperaLibre/blob/main/.github/SECURITY.md). For hardening a server you run, see [Deployment](deployment.md).

## What we protect

In rough order of how bad a loss would be:

1. **The host machine.** The server runs with access to the library, its data folder, and whatever else its account can reach. Nothing a client sends, and no file in the library, may run code on it or write outside the folders the server owns.
2. **The update channel.** A release reaches every install. Only a manifest signed with the release key may cause a server binary, web app or add-on to be installed.
3. **Accounts and credentials.** Passwords, session tokens, media tokens, agent tokens, the first-run setup token, and the third-party secrets an owner stores: Audible (Libation) and Libro.fm sign-ins, the chapter notes and recognition provider keys, the gift broker secret and TURN key.
4. **The owner role.** Owner is above administrator. Only an owner may change roles, reset an administrator, export or restore a backup, install updates, read metrics, or configure providers and gifts.
5. **Per-reader book access.** A reader limited to some books must not learn that the others exist on the server: not their audio, text, covers, metadata, sync maps, notes, clips, highlights, or presence in feeds and listings.
6. **Each reader's own data.** Progress, listening history, clips, highlights, ratings, linked store accounts and agent tokens belong to one account. Listening progress is also the data users care most about not losing.
7. **Availability for the household.** One signed-in reader, one crafted file, or one anonymous caller must not be able to stop sign-in, playback or downloads for everyone else.
8. **Privacy.** No telemetry. Outbound connections happen only for features the owner turned on, to hosts the owner chose or that are fixed in the code.
9. **People who receive a gift.** A gift link must give its holder one book and nothing else, and the broker in the middle must never be able to read it.

## Who we defend against

| Attacker | What they start with |
| --- | --- |
| Anonymous network client | Can reach the port, or the reverse proxy in front of it. |
| Signed-in reader | A normal account, possibly restricted to some books. |
| Administrator who is not the owner | Can manage readers and the library, but not the server. |
| Hostile file | A crafted audiobook, EPUB, PDF, cover, CUE sheet, sync map or archive that ends up in the library, by upload or by download. |
| Hostile web page | Open in the same browser as a signed-in session, or on the same machine as a local server. |
| Hostile server | A phone or desktop app pointed at a server its user does not control. |
| Hostile app on the same phone | Can open the app's URL scheme. |
| Network or release-host attacker | Can tamper with downloads, or holds the GitHub release page, but not the signing key. |
| Gift link holder, gift broker, gift peer | Holds a link, runs or watches the Cloudflare Worker, or sits on the WebRTC path. |
| Pull request from a fork | Can run code in CI for a pull request. |

The owner, the machine's own administrator, and anyone with write access to `server.config` or the data folder are trusted. So is the release signing key.

## Trust boundaries

- **HTTP API** (`apps/server/src/app.rs`, `build_router`). Every route is registered in one place. A handful are public: health, auth status, first-run setup, sign-in, the Audiobookshelf status and sign-in routes, and the update-trial commit. Everything else sits behind `auth_middleware` or `agent_auth_middleware`.
- **Three credentials, three scopes.** A session token (header or cookie) is full account access. A media token (the `?token=` query value) is derived one way from the session token and is accepted only on `GET` and `HEAD` for the read-only media paths listed in `query_token_allowed`. An agent token reaches only `/api/agent/mcp`, with the scopes its creator chose and never more than that creator can see.
- **Deployment mode** (`config.rs`). `local` and `proxy` refuse to bind anything but loopback. `proxy` requires a one-time setup token for first-run setup and sets `Secure` cookies and HSTS. `lan` trusts the network it is on: it listens on every interface and leaves first-run setup open until an owner exists, unless the operator sets `require_setup_token`. The Docker image runs in `lan` mode.
- **Client address.** `request_client_ip` trusts `X-Forwarded-For` only from a loopback peer, and only its last value. A reverse proxy must overwrite the header with the address it saw, as the sample nginx config does.
- **The library folder.** Files in it are data from outside. They are parsed with size and count limits, opened without following links, and never trusted for a path.
- **Subprocesses.** ffmpeg, ffprobe, Libation and the read-along runtime are started with argument lists, never a shell. Their paths come from `server.config` or the environment, never from a request.
- **Outbound requests.** Fixed hosts for updates and store APIs. The only owner-chosen hosts are the chapter notes endpoint and the gift broker origin.
- **The apps.** The phone and desktop shells load the web app from their own origin, where the server's Content-Security-Policy does not apply. They treat the server they connect to as untrusted for anything that touches the device's files.

## Rules that must keep holding

### Sign-in and sessions

- Passwords are stored as Argon2 hashes. Session and agent tokens are 256 random bits and are stored only as a digest, so a copied database or backup holds nothing a client could present (`auth.rs`, `agent.rs`).
- Sign-in is throttled per address, per username and per address-and-account, and the attempt is charged before any password work starts. The Audiobookshelf sign-in calls the same function, so the two cannot drift (`authenticate_and_open_session`).
- An unknown username costs the same time as a wrong password.
- Cookie-authenticated requests that change anything must come from the server's own origin or an origin the owner configured (`enforce_cookie_csrf`). The official app origins never get cookie access, because the apps sign in with a bearer token.
- CORS allows only the official app origins and `allowed_origins`.
- The request log records the path and never the query string, because media tokens travel there.
- First-run setup creates the owner. In `local` mode it works only from the machine itself. In `proxy` mode, and in any mode with `require_setup_token` on, it needs the setup token, which is stored as a digest, compared in constant time, and expires.
- A password change ends the account's other sessions. Deleting an account or an administrator's reset also disconnects its agent tokens.

### Roles and book access

- Handlers take `AdminUser` or `OwnerUser` as an argument when the route needs the role, so the check happens before the body is read. Test: `every_privileged_route_is_refused_before_its_body_is_read`, `owner_only_routes_refuse_a_plain_administrator`.
- Every handler that takes a book id calls `require_book_access`, and a hidden book answers exactly like a missing one. Track, companion and clip ids must belong to that book.
- Every listing filters by the caller's allow-list: `/api/books`, OPDS, the Audiobookshelf items, search, authors and collections, the finish feed, stats and Wrapped. Tests: `a_page_only_contains_books_the_listener_may_see`, `the_opds_catalogue_lists_only_what_the_reader_may_hear`.
- Per-reader data is keyed by the session's account id. No handler accepts a user id for progress, clips, highlights, sessions, stats or linked store accounts.
- Role and allow-list are read fresh on every request, for sessions and agent tokens alike. Test: `an_agent_sees_what_its_listener_sees_now_and_no_more`.
- Anything an approver decides must be described by the server, not by the person asking. A Libation download request stores the title from the Audible library for that product id and refuses ids the library does not list. Test: `approvers_see_the_audible_title_not_the_one_a_requester_sends`.
- API responses never carry a password hash or a stored secret. Provider and store settings report only whether a secret is set.
- Backup export and restore are owner-only, and a restore clears agent tokens and every session but the caller's.
- Restore rejects invalid or duplicate library book and track IDs before changing any state. Sync jobs accept only letters, digits, hyphens and underscores in book IDs and write generated maps directly inside the server's sync folder.

### Files and archives

- A path sent by a client is never joined onto a folder. Files are found by id in the catalogue the scanner built, then opened through `open_contained_file`, which refuses links, checks the real path against the library roots, and checks the open handle again.
- The scanner opens each path component without following links and keeps regular files only (`scan_input.rs`, `library/scan.rs`).
- Sync generation opens the EPUB and audio under the same library root, hashes the bytes it copies, and gives alignment tools private job files. It checks the original file identities and versions again before publishing a map.
- Uploaded names go through `sanitize_filename`. Uploads are staged and renamed into place, never overwrite, and are limited in size.
- EPUBs are read one entry at a time with caps on entry count, entry size and total size. Entry names containing `..`, a backslash or a leading slash are refused.
- Book text and images from an EPUB are served with `Content-Security-Policy: sandbox; default-src 'none'` and `nosniff`, and the reader shows them in an iframe that cannot run scripts. A book must never be able to run code in the app's origin.
- Covers are decoded with pixel and memory limits and re-encoded to PNG before they are stored, so no SVG or mixed-format file reaches a browser.
- Anything read whole into memory from the library has a size cap. This includes sync maps on the scan path.
- SQL uses bound parameters. The only formatted SQL uses constants.
- Update and add-on archives are unpacked with links, special files, absolute paths and `..` refused. Test: `tar_packages_cannot_escape_or_link_out_of_staging`.
- Data files are created `0600` and data folders `0700`.

### Subprocesses and outbound requests

- Every ffmpeg and ffprobe call the server makes on a library file passes `FFMPEG_TRACK_INPUT_OPTIONS`, which limits it to local files and known audio formats. `script/ci/check_repo_invariants.py` fails the build on a call without it.
- Values that reach a command line are validated first: Audible product ids by `normalize_asin`, account ids by a check that refuses a leading `-` and control characters.
- Subprocess output and upstream error bodies can name server paths and accounts, so they belong in the log. Internal errors are always replaced with a generic message (`error.rs`), and job output is hidden from readers (`jobs.rs`). New code must not return command output or an upstream body under another status.
- Outbound clients verify TLS with bundled roots and cap the response size. The store, broker and Cloudflare clients follow no redirects; Libro.fm downloads follow them by hand, checking each hop against its host list and a public address.
- There is no fetch-by-URL feature. A reader cannot make the server request an address they choose.

### Updates and releases

- The updater acts only on a manifest whose Ed25519 signature verifies against the pinned root keys, checked before any field is used (`update_manifest.rs`). A key rotation is trusted only when signed by both the old and new keys. Tests: `tampering_and_wrong_types_are_refused`, `a_rotated_root_is_trusted_only_through_its_signed_rotation`.
- A package is installed only if its size and SHA-256 match the manifest, checked on the bytes that will be unpacked.
- The manifest URL is a constant. No request field or config key changes where updates come from.
- Installing an update, changing the channel and installing the add-on are owner-only.
- The update-trial commit route accepts only a loopback caller that knows the launcher's one-time token.
- Before opening a browser, the combined launcher checks the packaged executable and a signed health response bound to a fresh challenge, the process and both TCP ports. The server publishes its public key in the installation's private data directory after binding. Its signing key lives only for the running process.
- The signing key lives only in the GitHub `release` environment. Workflows pin every action to a commit, use read-only permissions by default, never use `pull_request_target`, and pass event data to scripts through environment variables. `check_repo_invariants.py` and `check_actions_settings.py` enforce the parts that can be checked.
- Releases are built and signed by CI, never from a developer machine.

### Gifts

- The feature is off until the owner turns it on, and readers can send only if the owner allows it. Every gift route answers 404 while it is off.
- A gift contains only the files the scanner resolved for that one book, opened without following links.
- The keys that decrypt a gift travel only in the link's fragment, which is never sent to a server. The broker stores only ciphertext and signalling.
- The sender proves itself with a signature the recipient checks against a key pinned in the link, and the recipient proves it holds the link before any book data is sent.
- Broker claims are bound to one room and role, expire, and are single-use. Lifetime is capped at 24 hours.
- Deleting an account, or removing a book from its allow-list, revokes that account's gifts of the book and stops their senders (`revoke_sender_gifts`). Tests: `deleting_a_reader_revokes_their_gifts_and_stops_the_sender`, `removing_the_gifted_book_from_a_reader_revokes_the_gift`.
- Archives from a peer are parsed with entry-count and size caps, checked arithmetic, and an exact list of allowed names.

### Apps

- The web app never builds HTML from server or book data. There is no `dangerouslySetInnerHTML`, `innerHTML` or `eval` in `apps/web/src`, and it must stay that way: the native shells have no Content-Security-Policy to fall back on.
- A file path on the device built from a server-supplied id goes through `safePathSegment` (`apps/web/src/storagePath.ts`), which cannot produce an empty name, `.` or `..`. Test: `apps/web/test/storagePath.test.ts`.
- Native downloads accept only URLs under the signed-in server's origin and base path, re-check every redirect, and keep the destination inside the app's download folder.
- Tokens are stored per server address. A token is never sent to a different address, and a server whose id changed loses its saved sign-in.
- The phone apps refuse plain HTTP to a public address.

### Availability

- Every route has a body limit, and every route that is not a long transfer has a request timeout.
- EPUB entries and archive downloads have per-account limits and release their slots after a stall. ZIP and read-along EPUB downloads share an ordered queue and a total transfer deadline based on archive size. The tests include `a_waiting_reader_gets_the_next_archive_slot`, `a_book_download_has_a_total_time_limit` and `a_stalled_epub_entry_gives_up_its_slot_and_fails_when_the_reader_returns`.
- Password hashing runs on a bounded worker pool with a bounded queue.
- Sessions, sign-in throttle entries, pending download requests and gift invitations all have hard caps.

## Known trade-offs

These are deliberate. Change them only on purpose.

- **`lan` mode trusts the network.** Sign-in and first-run setup travel over plain HTTP, and until an owner exists anyone who can reach the port can create one. Create the owner account straight after first start, or set `require_setup_token` so that only someone who can read the server log can create it. Do not publish a `lan` server to the internet.
- **Media tokens appear in URLs.** Native media players cannot send headers. The token is read-only and limited to media paths, but it lasts as long as its session, so treat a copied stream URL as a copied key to that reader's books.
- **Administrators can reset a reader's password** and then act as that reader.
- **A reader with direct Libation access** can add any book from the connected Audible accounts to their own shelf. Grant it only to people who should see everything those accounts own.
- **An owner's backup contains stored third-party secrets** in clear text. Keep backup files as private as the data folder.
- **Agent tokens outlive a password change by their own account.** Revoke them from the account screen.

## When you change something

- A new route: decide its role, add it to `docs/api.md` (the invariants check requires it), and if it takes a book id, call `require_book_access` and add a test with a restricted reader.
- A new place a library file is read: open it through `open_contained_file`, cap what you read, and never pass a client string as a path.
- A new subprocess: argument list only, validated values, a timeout, and `FFMPEG_TRACK_INPUT_OPTIONS` for media.
- A new outbound request: fixed or owner-chosen host, HTTPS, response cap, no blind redirects, and no secret in the log or the error text.
- A new thing shown to an approver or administrator for a decision: take it from server state, not from the request.
- A new long-lived response or queue: give it a per-account limit and a stall limit.
- A security fix: add the test that fails without it. Recurring mistakes become checks in `script/ci/check_repo_invariants.py`.
