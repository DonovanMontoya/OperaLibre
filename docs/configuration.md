---
title: Configuration
nav_order: 4
---

# Configuration

The server is configured by a plain text file named `server.config` in the installation folder. Edit this file to change the settings below. Moving the library from Administration also updates the library path here. Some keys also have an environment-variable fallback (listed [below](#environment-variables)); the config file always wins when both are set. Other features, such as update channels, nightly sync schedules, and watched-folder imports, have their own controls in Administration.

## File location

By default the server reads `./server.config` (relative to the working directory the server is launched from). To point at a different file, set the `OPERALIBRE_SERVER_CONFIG` environment variable:

```bash
OPERALIBRE_SERVER_CONFIG=/etc/operalibre/server.config \
  ./apps/server/target/release/operalibre-server
```

Relative paths inside the config (like `data_dir = data`) are resolved against the **directory containing the config file**, not the current working directory. This means you can drop a config file anywhere and its data paths follow it.

## File format

A simple `key = value` format. One key per line. Blank lines and `#` comments are ignored.

```config
# This is a comment.
deployment_mode = local
host =
port = 4920
max_upload_gib = 20
max_book_download_gib = 25
max_concurrent_book_downloads = 1
download_temp_dir = data/download-temp
min_download_free_gib = 2
library_root = /path/to/audiobooks
```

Whitespace around keys and values is trimmed, and a value wrapped in matching single or double quotes has the quotes stripped. Keys are case-insensitive and accept `-` in place of `_` (`max-upload-gib` works). An empty value is treated as unset, so `host =` falls back to the profile default.

An unknown key is a **startup error**, not a warning — a typo or a setting from a different version stops the server with a message naming the line.

## Full example

```config
# Deployment profile and optional advanced bind override.
deployment_mode = local
host =
port = 4920

# Transfer resource limits.
max_upload_gib = 20
max_book_download_gib = 25
max_concurrent_book_downloads = 1
download_temp_dir = data/download-temp
min_download_free_gib = 2

# Extra trusted cross-origin frontends (comma-separated).
allowed_origins =

# Folder containing your audiobook files.
library_root = /path/to/audiobooks

# Server data directory and legacy JSON import paths.
data_dir = data
progress_file = data/progress.json
users_file = data/users.json

# Serve the web app and API from the same address after `npm run build`.
web_dist_dir = apps/web/dist

# Optional Libation / Audible import.
libation_cli_path =
libation_files_dir =
libation_auto_refresh_hours = 24
libation_reader_refreshes_per_hour = 3

# Optional EPUB narration alignment.
alignment_cli_path =

# Optional ffmpeg and ffprobe (faststart, loudness, clips, Kobo exports,
# follow-along and chapter-note audio). Blank searches PATH.
ffmpeg_path =
ffprobe_path =
```

## Reference

### Network

| Key | Default | Description |
| --- | --- | --- |
| `deployment_mode` | `local` | `local` binds to loopback with HTTPS-grade cookies; `lan` listens on all interfaces and permits plain-HTTP cookies for a trusted LAN/VPN; `proxy` binds to loopback and expects a same-machine HTTPS reverse proxy. |
| `require_setup_token` | `false` | When `true`, creating the first owner account asks for a one-time code that the server prints in its log at startup. The code lasts 30 minutes; restart the server for a new one. `proxy` mode always asks for it. Turn it on for a `local` or `lan` server that someone else could reach before you create the owner, such as a rented cloud machine. It has no effect once an owner exists. |
| `host` | chosen by profile | Optional advanced bind override. Must be a numeric IPv4 or IPv6 address, not a hostname; on Linux and macOS `::` normally takes IPv4 connections too. The launchers and the installer check the server at `127.0.0.1`, so with them choose an address that includes it. `local` and `proxy` require a loopback address; `lan` defaults to `0.0.0.0`. When upgrading an older config without `deployment_mode`, a non-loopback `host` is inferred as `lan` for compatibility. |
| `port` | `4920` | TCP port the API listens on. |
| `allowed_origins` | *(empty)* | Comma-separated list of trusted custom frontend origins, e.g. `https://reader.example.com`. These origins receive credentialed CORS access and may make cookie-authenticated changes, so do not list sites you do not control. Same-origin requests and the official app origins need no configuration. |

### Transfer limits

| Key | Default | Description |
| --- | --- | --- |
| `max_upload_gib` | `20` | Maximum total size of one web-uploaded audiobook or Libation title (including its temporary files). Set to `0` only to delegate storage-exhaustion control to another trusted layer. |
| `max_book_download_gib` | `25` | Maximum source size of one book ZIP or read-along EPUB download. Set to `0` for no limit, only when disk usage is constrained externally. |
| `max_concurrent_book_downloads` | `1` | Simultaneous book ZIP and read-along EPUB downloads, from `1` to `32`. Each account can use up to half the slots, rounded up. Requests wait in order for up to five seconds for a server slot. Gift senders have a separate pool of the same size. ZIPs stream directly. An active read-along EPUB or gift can use temporary disk space up to its book size. |
| `download_temp_dir` | `data/download-temp` | Private staging directory for read-along EPUB downloads, gifts, and clip exports. Put this on a data volume rather than a small operating-system temporary filesystem. Incomplete and completed archives are removed when their response ends. |
| `min_download_free_gib` | `2` | Free space that must remain on the staging volume after a read-along EPUB or gift is prepared; also protects the library volume during Libation imports. Set to `0` only when the volume is constrained and monitored elsewhere. |

When the account limit is reached or the queue wait expires, the server returns HTTP 429 with `Retry-After`. A ZIP or read-along EPUB transfer allows five minutes for interruptions plus one second per 64 KiB of archive data, up to 24 hours total. A single stall of five minutes also ends the transfer. A client that receives an incomplete archive must start the download again.

When nginx is used, its `client_max_body_size` is an additional upload ceiling. Increase both that directive and `max_upload_gib` when deliberately supporting larger uploads.

### Library

| Key | Default | Description |
| --- | --- | --- |
| `library_root` | `library` | Path to the folder containing your audiobook files; a relative path resolves against the folder holding `server.config`, and the default is a `library` folder in the server's working directory. Set it explicitly in any real installation. The scanner reads from this folder; the web uploader writes new books into it. See [Library Layout](library-layout.md). The key `audiobook_library` is accepted as a legacy alias. |

#### Move your library to another folder or drive

As the server owner, open **Settings → Administration → Overview → Library location**. Enter the full path to a new or empty folder on the server, including the drive if it is on another disk. The parent folder must already exist. Pause any other programs writing to the library and make sure the server account can write to the destination and the configuration folder. For a systemd service with `ReadWritePaths`, grant access to the destination first.

Choose **Move library**, then **Confirm move**. OperaLibre checks the destination before confirmation, then shows progress as it copies and verifies your files. You can keep listening and saving your place throughout the move. Library writes wait while the copy runs. Once verification finishes, the server switches to the new folder. You can close the page during the move. Check a book and your listening position before removing the original folder.

**From the command line**

1. Stop OperaLibre, including its service if you run one. Pause any other program that writes to the library.
2. From the installation folder, run the command below as the account that runs the server. Use the same `OPERALIBRE_SERVER_CONFIG` setting you use to start it. Choose a new or empty folder on a mounted drive with room for the whole library. Its parent folder must exist. The server account needs write access there and in the folder containing `server.config`.

   **Linux or macOS**

   ```sh
   ./operalibre-server --migrate-library "/mnt/new drive/Audiobooks"
   ```

   **Windows PowerShell**

   ```powershell
   .\operalibre-server.exe --migrate-library "E:\Audiobooks"
   ```

3. When the command reports success, restart OperaLibre and resume a book to check your saved position. If you use a systemd service with `ReadWritePaths`, grant it write access to the new folder before restarting. Once you have checked the new library, you can remove the old copy to free space.

The command copies the whole folder, including companions, hidden covers, and empty directories. It verifies the files byte for byte before updating `library_root` in `server.config`. Accounts, book identities, and listening progress stay in the existing data directory. Companion file URLs change with the library path. Reopen the book to get its current links.

If the copy fails, the original library stays active. You can retry with the same destination. The command checks previously copied files and stops if it finds different contents, extra entries, symbolic links, or special files. If an interruption leaves a temporary file, move the reported extra file out of the destination before retrying.

### Data directory

The server keeps its state — accounts, sessions, listening progress, the reading log, completions, the work index, metadata overrides, and Libation requests — in one SQLite database, `operalibre.db`, inside `data_dir`. The directory also holds generated sync maps (`sync/`), the durable sync queue and schedules (`sync-jobs.json`, `sync-schedules.json`, and `sync-sweep.json`; a queue the server cannot read at startup is renamed to `sync-jobs.json.unreadable` (or `.unreadable.1`, `.unreadable.2`, and so on if that name is taken) and the server starts with an empty one), cached cover art (`covers/`), remembered audio tags (`parsed-tracks.cache`, safe to delete), remembered sync map and ebook checks (`scan-cache.json`, safe to delete), chapter-note transcripts (`chapter-transcripts/`) and the chapter-notes schedule (`chapter-notes-schedule.json`), optional import-account credentials, the server log and PID file written by the launcher, and `update-backups/` from in-app updates. The release launchers and the installer read `data_dir` from `server.config` too, so moving it relocates all of those files together. On Unix, everything in it is kept readable only by the account running the server.

| Key | Default | Description |
| --- | --- | --- |
| `data_dir` | `data` | Directory holding the database and the server's working files. Created if missing. |
| `progress_file` | `data/progress.json` | Legacy JSON path for playback positions, used once to import an older installation. |
| `users_file` | `data/users.json` | Legacy JSON path for accounts, used once to import an older installation. |
| `activity_file` | `data/activity.json` | Legacy JSON path for daily listening totals, used once to import an older installation. |
| `metadata_overrides_file` | `data/metadata-overrides.json` | Legacy JSON path for saved metadata edits, used once to import an older installation. |

The four legacy `*_file` keys matter only when upgrading an installation that predates the database. On first start the server copies the JSON files into `backup-pre-sqlite/` inside `data_dir`, imports them into `operalibre.db` in a single transaction, and never reads them again. The originals are left in place as the rollback path.

Running the binary with `--export-json` writes the original JSON layout for older releases and exits. It omits saved clips, ebook highlights, book ratings, and listening events. For account recovery, see [Resetting a forgotten admin password](users.md#resetting-a-forgotten-admin-password).

Back up `data_dir` to preserve progress, reading history, and accounts; see [Backups](deployment.md#backups) for a safe copy and the portable export option. The completion records in the database are the only history of a book that has since been deleted from the library.

### Web app

| Key | Default | Description |
| --- | --- | --- |
| `web_dist_dir` | *(empty)* | Path to a built web bundle (the `apps/web/dist` folder produced by `npm run build`). When set, the server serves the frontend itself: any path that is not an `/api/...` route returns the bundle's files, with unknown paths falling back to `index.html` for client-side routing. This gives a single-origin deployment with no reverse proxy and no CORS concerns. |

### Optional Libation integration

Libation is available when the server finds its CLI at the configured path or on `PATH`. See [Libation / Audible Import](libation.md) for the full integration guide.

| Key | Default | Description |
| --- | --- | --- |
| `libation_cli_path` | *(empty)* | Absolute path to the Libation CLI binary (`libationcli`, `LibationCli`, or `libationcli.exe`). If blank, the server searches `PATH`. |
| `libation_files_dir` | *(empty)* | Libation files directory containing `AccountsSettings.json` and `Settings.json`. Existing managed accounts and accounts added through the managed-account API use isolated profiles under `data_dir/libation-accounts`. |
| `libation_auto_refresh_hours` | `24` | How often the server asks Libation to scan Audible automatically. The first scan runs at startup when no previous successful scan is recorded. Set to `0` to disable scheduled scans. |
| `libation_reader_refreshes_per_hour` | `3` | Maximum reader-triggered Audible scans per account in a rolling hour. Administrators are not limited. Set to `0` to remove the reader rate limit. |

### Optional readalong alignment

Sync generation takes a private snapshot of the EPUB and audio under `download_temp_dir`. Allow enough space there for one copy of the book plus `min_download_free_gib`. Input preparation allows up to 128 GiB per book and one hour for the copy. Copies are removed when the job ends or pauses. If the source files change during alignment, rescan the book and start the job again.

Owners of managed release installations can install and enable the generator under **Administration → Experiments**; no configuration entry is needed. Sentence following requires an aligned map, the experiment to be enabled, and the reader to press Follow in the ebook, including for user-provided and previously generated `.sync.json` maps. Disabling it keeps those maps and listening progress; EPUBs stay readable beside the audio. Development and manually managed installations can configure an existing echogarden executable here instead; that explicit configuration takes priority over the managed add-on. See [Library Layout](library-layout.md#sync-maps-following-the-narration) for the sync-map workflow.

| Key | Default | Description |
| --- | --- | --- |
| `alignment_cli_path` | *(empty)* | Optional path to a manually managed echogarden CLI. It is treated as installed and enabled and is not changed from the Administration panel. When blank, OperaLibre searches the server's `PATH` for echogarden before using an enabled managed add-on. A PATH installation is enabled by default, including after upgrades, and the owner can disable or re-enable it under **Administration → Experiments**. |

### Optional MP4 faststart conversion

MP4-family files written without a leading `moov` index can start slowly over a network. Administrators can remux them from **Administration → Downloaded books**. Leave both tool paths blank to search `PATH`. Conversion requires ffmpeg and checks the replacement's layout and size. When ffprobe is available, OperaLibre also checks duration, streams, and chapters before replacing the original.

The same ffmpeg measures each book's loudness in the background after a scan, so badly mastered books can play at a corrected level. It reads a few minutes of each book at low priority and never changes the files. Without ffmpeg this is skipped.

| Key | Default | Description |
| --- | --- | --- |
| `ffmpeg_path` | *(empty)* | Path to the ffmpeg binary used for faststart conversion, loudness analysis, sharing clips as audio, converting audio formats other than MP3 and MPEG-4 for Kobo read-along exports, and cutting audio for follow-along sync and chapter-note transcripts. If blank, the server searches `PATH`. |
| `ffprobe_path` | *(empty)* | Path to the ffprobe binary used to verify converted files. If blank, the server looks beside ffmpeg, then on `PATH`. |

## Environment variables

Only the config keys listed here have environment-variable fallbacks. Transfer size limits, download concurrency, and the two Libation refresh limits must be set in `server.config`. A value in the file always takes precedence; the variable is read only when the key is absent or empty.

| Variable | Description |
| --- | --- |
| `OPERALIBRE_SERVER_CONFIG` | Path to the config file itself. When set, a missing file is a startup error (the default `./server.config` is allowed to be absent). |
| `OPERALIBRE_DEPLOYMENT_MODE` | Fallback for `deployment_mode`. |
| `OPERALIBRE_REQUIRE_SETUP_TOKEN` | Fallback for `require_setup_token`. |
| `HOST`, `PORT` | Fallbacks for `host` and `port`. |
| `OPERALIBRE_LIBRARY` | Fallback for `library_root`. |
| `OPERALIBRE_DATA_DIR` | Fallback for `data_dir`. |
| `OPERALIBRE_PROGRESS_FILE`, `OPERALIBRE_USERS_FILE`, `OPERALIBRE_ACTIVITY_FILE`, `OPERALIBRE_METADATA_OVERRIDES_FILE` | Fallbacks for the legacy import paths. |
| `OPERALIBRE_DOWNLOAD_TEMP_DIR` | Fallback for `download_temp_dir`. |
| `OPERALIBRE_ALLOWED_ORIGINS` | Fallback for `allowed_origins`. |
| `OPERALIBRE_WEB_DIST_DIR` | Fallback for `web_dist_dir`. |
| `OPERALIBRE_ALIGNMENT_CLI_PATH` | Fallback for `alignment_cli_path`. |
| `OPERALIBRE_FFMPEG_PATH`, `OPERALIBRE_FFPROBE_PATH` | Fallbacks for `ffmpeg_path` and `ffprobe_path`. |
| `LIBATION_CLI_PATH`, `LIBATION_FILES_DIR` | Fallbacks for `libation_cli_path` and `libation_files_dir` (note: no `OPERALIBRE_` prefix). |
| `RUST_LOG` | Log filter; defaults to `operalibre_server=info,tower_http=info`. |

The web app has one build-time variable:

| Variable | Description |
| --- | --- |
| `VITE_API_BASE` | Optional default server address for a deliberately separate browser frontend. A saved address chosen in the app takes precedence. |

Leave `VITE_API_BASE` **unset** for development, same-origin deployments, and packaged iOS, Android, and macOS builds. Vite proxies development requests, and installed apps let the reader choose a server at runtime. A baked-in loopback address points at the reader's own device and can prevent it from reaching the server.

For a browser frontend intentionally hosted at a different address, `VITE_API_BASE` is read at **build time** by Vite:

```bash
VITE_API_BASE=https://books.example.com npm run build -w @operalibre/web
```

Also add the frontend's full origin to the server's `allowed_origins` setting.

## Reloading config

The config is read at server startup. Edit the file, then restart the server. There is no SIGHUP reload yet.
