---
title: Deployment
nav_order: 10
---

# Deployment

The dev stack runs Vite and Rust side-by-side. In production you typically want a single port, supervised process, and the server fronted by either nothing (LAN only) or a reverse proxy (TLS, remote access).

For a release package rather than a source build, the [one-line installer](installing-a-release.md#one-line-install-on-macos-and-linux) sets up a combined or `--server-only` installation with background start/stop helpers; this page covers running your own build and the system-service and reverse-proxy layers on top.

## Build artifacts

```bash
npm run build
```

Produces:

| Artifact | Path |
| --- | --- |
| Server binary | `apps/server/target/release/operalibre-server` |
| Web bundle | `apps/web/dist/` |

The web bundle is plain static files — `index.html`, JS, CSS, the PWA manifest, assets, and a `VERSION.txt` marker. It can be served by the Rust server, a reverse proxy, or any static host that points API calls back at the server.

You can also omit the bundled web app and run OperaLibre as a headless API/media server for a custom frontend. In that setup, keep the server binary, `server.config`, `data/`, and your audiobook library on the machine that performs scanning and streaming. The custom frontend only needs network access to the server API.

## Recommended layout on a home server

```text
/opt/operalibre/
  operalibre-server          # the release binary
  web/                       # contents of apps/web/dist/
  server.config             # your config
  data/                     # operalibre.db, sync maps, cover cache
```

After building, create that layout by copying the release binary and the *contents* of `apps/web/dist/` into `web/`. Keep `server.config` and `data/` outside the source checkout so updates do not touch your accounts or progress. Release packages include compressed `.br` and `.gz` copies of hashed frontend assets. A custom build has them only if you set `OPERALIBRE_PRECOMPRESS=1` for `npm run build` or run `npm run compress:dist -w @operalibre/web` afterwards. In that case, replace `web/` as a whole when updating so fixed-name files and their compressed copies stay in sync.

When the Rust server serves this versioned `web/` directory directly, an owner can install verified frontend-only updates from Administration without restarting the server. OperaLibre saves the prior bundle under `data/update-backups`. Frontends deployed to a separate static host must still be updated through that host.

Start with:

```bash
OPERALIBRE_SERVER_CONFIG=/opt/operalibre/server.config \
  /opt/operalibre/operalibre-server
```

In `/opt/operalibre/server.config`, point the server at the copied web bundle:

```config
deployment_mode = local
host =
web_dist_dir = web
```

Then open `http://localhost:4920` on the server itself. For another device on a trusted LAN or VPN, select `deployment_mode = lan`; for public access, select `deployment_mode = proxy` and use the TLS reverse proxy below. Leaving `host` blank lets the profile choose the correct interface.

## systemd unit (Linux)

```ini
# /etc/systemd/system/operalibre.service
[Unit]
Description=OperaLibre
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=operalibre
Group=operalibre
Environment=OPERALIBRE_SERVER_CONFIG=/opt/operalibre/server.config
ExecStart=/opt/operalibre/operalibre-server
Restart=on-failure
RestartSec=5
WorkingDirectory=/opt/operalibre
UMask=0077
NoNewPrivileges=true
PrivateTmp=true
PrivateDevices=true
ProtectSystem=strict
ProtectHome=true
ProtectKernelTunables=true
ProtectKernelModules=true
ProtectControlGroups=true
RestrictSUIDSGID=true
CapabilityBoundingSet=
RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6
# Only the state and library folders are writable; add download_temp_dir
# here if server.config moves it outside the data folder.
ReadWritePaths=/opt/operalibre/data /opt/operalibre/audiobooks

[Install]
WantedBy=multi-user.target
```

```bash
sudo useradd --system --home /nonexistent --shell /usr/sbin/nologin operalibre
sudo chown -R operalibre:operalibre /opt/operalibre
sudo chmod 700 /opt/operalibre/data
sudo chmod 600 /opt/operalibre/server.config
sudo systemctl daemon-reload
sudo systemctl enable --now operalibre.service
sudo journalctl -u operalibre -f
```

The checked-in `operalibre.service` applies the same hardening to the repository's `/srv/OperaLibre` layout. Adjust `WorkingDirectory`, `ExecStart`, `ReadWritePaths`, and the config path together if your installation lives elsewhere. `ReadWritePaths` names only the data directory and the audiobook library — the binary, `server.config`, and the web bundle stay read-only to the service, which is what stops an exploited server from rewriting its own program. Both listed folders must exist before the first start, and a `download_temp_dir` outside the data directory has to be added to the list. `library_root` must be one of the listed folders: the server's default is `library` under the working directory, so either set `library_root` to the audiobooks folder in `server.config` or add that default to the list, as the checked-in unit does with `-/srv/OperaLibre/library`. Uploads, Libation downloads, and remuxes fail with a read-only error otherwise. Optional Libation files must be placed somewhere readable by the dedicated account; do not grant the service access to a personal home directory.

The same read-only install folder disables the in-app updater: **Update server** and **Update frontend** on the Administration page report that the installation is not writable and point at `ReadWritePaths`. That is the trade-off — under the hardened unit, updates are made by replacing the files as root (or by re-running the one-line installer) and restarting the service. To keep in-app updates instead, add the install folder to the list, as in the commented-out line in the unit (`ReadWritePaths=/opt/operalibre/data /opt/operalibre/audiobooks /opt/operalibre` for the layout above), accepting that a compromised server could then rewrite its own program.

### Opt-in managed updates under systemd

Linux release packages also ship `operalibre-service` and templates in `systemd/`
for installations that deliberately allow the service account to replace its
own application. The hardened unit above remains the default recommendation
for manually administered servers. Making the installation writable reduces
protection against a compromised server.

The managed templates use a different handoff:

1. The updater holds `data_dir/update.lock` while installing, checking health,
   and, if necessary, rolling back.
2. Only after that work finishes does it atomically publish
   `data_dir/update-result.txt`. The path unit watches this completion signal.
3. The takeover service restarts `operalibre.service`; `operalibre-service
   --service-start` waits for the lock, retires the updater-started server,
   records its own PID, and becomes the server process supervised by systemd.

**Never watch `VERSION.txt` to trigger restarts.** It changes during installation,
before the new server passes its health checks. Restarting at that point can
kill a healthy new server and cause rollback.

To opt in, first install a release containing these helpers. Edit all three
templates for your installation path, service user/group, and actual `data_dir`.
Add external library/data paths to `ReadWritePaths`, and ensure they are readable
under `ProtectHome`. Then install the reviewed templates:

```bash
sudo cp systemd/operalibre.service systemd/operalibre-update.service systemd/operalibre-update.path /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now operalibre.service operalibre-update.path
```

For an existing custom version-file watcher, stop that watcher **before** the
first upgrade, complete the upgrade, replace its units with the edited templates,
then restart the main service and start the new watcher. Existing `/etc/systemd`
files are never silently overwritten by the installer or in-app update.

The last completed result is shown in Administration and recorded in
`data_dir/update-result.txt`, `data_dir/server.log`, and the updater's redirected
`data_dir/update.log`. A hard-killed updater cannot publish a completion signal;
if the service remains inactive, inspect those logs and the saved backup before
manually restarting it. For maintenance or manual replacement, stop the path
unit first; `KillMode=process` intentionally lets an in-flight updater survive
the main server's exit, so wait for it to finish before changing installed files.

## launchd (macOS)

Drop the following at `~/Library/LaunchAgents/com.you.operalibre.plist` and load with `launchctl load ...`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
  <dict>
    <key>Label</key><string>com.you.operalibre</string>
    <key>ProgramArguments</key>
    <array>
      <string>/Users/you/operalibre/operalibre-server</string>
    </array>
    <key>EnvironmentVariables</key>
    <dict>
      <key>OPERALIBRE_SERVER_CONFIG</key>
      <string>/Users/you/operalibre/server.config</string>
    </dict>
    <key>WorkingDirectory</key><string>/Users/you/operalibre</string>
    <key>KeepAlive</key><true/>
    <key>RunAtLoad</key><true/>
  </dict>
</plist>
```

## Serving the web app from the server

The simplest single-origin deployment needs no reverse proxy at all: build the frontend and point the server at the bundle.

```bash
npm run build
```

```config
web_dist_dir = apps/web/dist
```

The server then serves the frontend at `/` and the API at `/api/...` from the same origin. Unknown paths fall back to `index.html` for client-side routing. Use a reverse proxy in front when you need TLS.

## Reverse proxy with TLS (nginx)

The checked-in `operalibre-nginx.conf` is the production template. It includes HTTP-to-HTTPS redirection, TLS-only public service with session resumption, login throttling, connection and body limits, query-string-safe access logs (the port `80` redirect logs nothing), security headers, gzip compression, cache lifetimes for the web app's static files, pooled keepalive connections to the server, long media timeouts, and larger request allowances only on the authenticated routes that accept files. Replace `books.example.com` and its certificate paths, then test the nginx configuration before reloading it.

Several routes need their own `location` blocks, and the template has all of them. The Audiobookshelf-compatible API used by third-party apps lives under `/abs/`, outside `/api/`, so a proxy that only forwards `/api/` sends those requests to the web app instead of the server. The general `/api/` ceiling is `2m`, and four routes accept more than that:

- `/api/library/upload` (the audiobook uploader) has no fixed server cap beyond `max_upload_gib`, so the template allows `20g`.
- `/api/admin/backup` accepts a restore archive up to 256 MiB, so it gets `client_max_body_size 256m`.
- `/api/books/{id}/ebook` accepts a paired EPUB up to 64 MiB, so a regex location gives it `65m` to leave room for multipart framing.
- `/api/books/{id}/cover` accepts a cover image up to 8 MiB, so a regex location gives it `9m`. The same path serves cover images, so that block keeps the `/api/` response settings.

nginx checks exact-match locations first, then regex locations, and uses a prefix location such as `/api/` only when no regex matches, so the two per-book patterns are anchored to take exactly those paths. Without them, cover and EPUB uploads over 2 MiB fail with `413 Request Entity Too Large`. The uploader and backup blocks stream the body straight to the server; the cover and EPUB blocks let nginx buffer the whole file first, because the server holds its library-wide upload lock while it reads the body and a slow client would otherwise block other uploads.

The per-address connection limit is `100`. nginx counts each in-flight HTTP/2 request against `limit_conn`, not each TCP connection, so a single client loading a shelf of covers while audio streams, or a household sharing one public address, needs far more than a handful; when the limit is hit nginx answers `503`, which the app treats as the server being offline.

Static files follow the same cache policy the server uses when it serves the app itself: content-hashed bundles under `/assets/` are cached for a year as immutable, bundled fonts under `/fonts/` for a week, and `index.html` and the other fixed-name files (`fonts.css`, `appearance-boot.js`, `manifest.webmanifest`, `/icons/`) are sent `no-cache` so an update takes effect on the next load. A missing file under `/assets/` returns `404` instead of falling back to `index.html`, so a tab left open across an update gets a load error for a removed chunk rather than HTML in place of JavaScript. The template sets these through a `map`, because an `add_header` inside a location block would drop the server-level security headers.

The template also declares an `upstream` with `keepalive` so nginx reuses loopback connections to port `4920`, which needs `proxy_set_header Connection "";` in every proxied location, and a shared TLS session cache (`ssl_session_cache shared:operalibre_tls:10m`, one-day timeout) so returning clients resume sessions while session tickets stay off. If another site on the same nginx already declares an `upstream` or session cache zone with these names, rename them in the template.

The template's uploader ceiling is `20g`, matching the default `max_upload_gib = 20`. If you change one, change the other. The Rust server enforces the book download size limit, the number of simultaneous downloads, the staging folder for read-along EPUBs and gifts, and the free-space reserve through `max_book_download_gib`, `max_concurrent_book_downloads`, `download_temp_dir`, and `min_download_free_gib`.

Use this server profile behind the proxy:

```config
deployment_mode = proxy
host =
```

```nginx
# Defined in nginx's http context. Do not log $request_uri: media tokens
# are query parameters.
limit_req_zone $binary_remote_addr zone=operalibre_login:10m rate=10r/m;
log_format operalibre '$remote_addr [$time_local] '
                     '"$request_method $uri $server_protocol" $status $body_bytes_sent';

server {
  listen 80;
  server_name books.example.com;
  # The default log format would record media tokens from the request line.
  access_log off;
  return 308 https://$host$request_uri;
}

server {
  listen 443 ssl http2;
  server_name books.example.com;

  ssl_certificate     /etc/letsencrypt/live/books.example.com/fullchain.pem;
  ssl_certificate_key /etc/letsencrypt/live/books.example.com/privkey.pem;

  access_log /var/log/nginx/operalibre-access.log operalibre;
  add_header Strict-Transport-Security "max-age=63072000; includeSubDomains" always;

  location = /api/auth/login {
    limit_req zone=operalibre_login burst=5 nodelay;
    client_max_body_size 16k;
    proxy_pass http://127.0.0.1:4920;
    proxy_http_version 1.1;
    proxy_set_header Host              $host;
    proxy_set_header X-Forwarded-For   $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
  }

  location = /api/admin/backup {
    client_max_body_size 256m;
    proxy_request_buffering off;
    proxy_pass http://127.0.0.1:4920;
    proxy_http_version 1.1;
    proxy_set_header Host              $host;
    proxy_set_header X-Forwarded-For   $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
  }

  # Per-book uploads larger than the /api/ ceiling. Regex locations win over
  # the /api/ prefix.
  location ~ ^/api/books/[^/]+/cover$ {
    client_max_body_size 9m;
    proxy_pass http://127.0.0.1:4920;
    proxy_http_version 1.1;
    proxy_set_header Host              $host;
    proxy_set_header X-Forwarded-For   $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_buffering off;
  }

  location ~ ^/api/books/[^/]+/ebook$ {
    client_max_body_size 65m;
    proxy_pass http://127.0.0.1:4920;
    proxy_http_version 1.1;
    proxy_set_header Host              $host;
    proxy_set_header X-Forwarded-For   $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
  }

  location /api/ {
    client_max_body_size 2m;
    proxy_pass http://127.0.0.1:4920;
    proxy_http_version 1.1;
    proxy_set_header Host              $host;
    proxy_set_header X-Forwarded-For   $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header Range $http_range;
    proxy_buffering off;
  }

  # Audiobookshelf-compatible API; same settings as /api/.
  location /abs/ {
    client_max_body_size 2m;
    proxy_pass http://127.0.0.1:4920;
    proxy_http_version 1.1;
    proxy_set_header Host              $host;
    proxy_set_header X-Forwarded-For   $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header Range $http_range;
    proxy_buffering off;
  }
}
```

Two notes when fronting with a proxy:

1. **Keep range requests intact.** The `Range` header and `206 Partial Content` responses are what makes seeking through a multi-hour `.m4b` snappy. Cloudflare and similar services often handle this for you; some proxies need explicit configuration.
2. **Disable response buffering for streams.** Long audio reads should not be buffered into memory before being sent to the client.

Proxy-mode first-run setup always asks for the single-use token printed in the server console or protected server log; it expires after 30 minutes. Requiring it even for apparently local requests protects the owner account if a proxy omits forwarded client-address headers. Never expose or port-forward port `4920`; only ports `80` and `443` should reach nginx, with port `80` used solely for the HTTPS redirect.

## Simpler automatic HTTPS with Caddy

Caddy is the shortest path to a trusted certificate. Point a DNS name such as `books.example.com` at the server, forward public ports `80` and `443` to it, install Caddy, and use this `Caddyfile`:

```caddyfile
books.example.com {
  request_body {
    max_size 20GB
  }
  reverse_proxy 127.0.0.1:4920
}
```

Keep OperaLibre in proxy mode:

```config
deployment_mode = proxy
host =
```

Caddy obtains and renews the public certificate and redirects HTTP to HTTPS automatically. The native app user enters only `books.example.com`; OperaLibre automatically chooses `https://`. Firewall port `4920` from every external interface—Caddy should be the only public entry point. The nginx template remains the more configurable option when you need proxy-level request throttling or custom logging.

## Custom frontends

For custom clients, the most reliable production shape is still same-origin:

```text
https://books.example.com/        -> custom frontend static files
https://books.example.com/api/... -> operalibre-server
```

That keeps cookies, bearer-token API calls, media URLs, and browser security behavior predictable. Different-origin deployments can work, but they require deliberate CORS and credential handling. Avoid exposing a permissive cross-origin API on an untrusted network.

Client authors should treat the API as the contract and the bundled web app as a reference implementation. The important media convention is that JSON API calls can use `Authorization: Bearer ...`, while direct media elements such as `<audio>` and `<img>` should use the authenticated URLs with `?token=...`.

## Android / Capacitor

Android release downloads name the app version and build, for example
`operalibre-app-1.3.2-build.6-android-unsigned.apk`. The app version is independent
of the server release containing the download. These APKs are unsigned and need
your own signing setup before installation.

The checked-in Capacitor Android project packages the web app as a native Android 7+ app. With Android Studio, the Android SDK, and JDK 21 installed, build a debug APK from the repository root with:

```bash
npm run build:android
```

Open and synchronize the project with `npm run android:open -w @operalibre/web` to run it on a device, configure release signing, or generate an Android App Bundle. Users may enter `My-Mac.local:4920`, a private IP, or a Tailscale address without a scheme; the app keeps those connections on HTTP. A public name such as `books.example.com` automatically uses HTTPS, and explicit public HTTP is rejected before credentials are sent.

## iOS / Capacitor

The checked-in Capacitor iOS project packages the web app as a native iPhone app. On a Mac with Xcode, open and synchronize it with:

```bash
npm run ios:open -w @operalibre/web
```

In Xcode, select your development team and an attached iPhone or iPad, then press Run. Leave `VITE_API_BASE` unset and enter the reachable server URL on the app's first screen. Users may enter `My-Mac.local:4920`, a private IP, or a Tailscale address without a scheme; the app keeps those connections on HTTP. A public name automatically uses HTTPS, and explicit public HTTP is rejected before credentials are sent. See [Using OperaLibre](using-operalibre.md#native-iphone-and-ipad-app) for the listener-oriented steps.

## Backups

The owner can choose **Administration → Overview → Server backup → Export backup** while the server is running. This downloads a portable JSON snapshot of accounts, permissions, listening progress, per-book settings, saved clips, ebook highlights, book ratings, listening events, reading history, metadata, work links, Libation records, and stable library IDs. Keep it private: it contains sensitive account data. A backup that holds saved clips or highlights can only be restored on a server version that has them.

The portable export does not include audiobook or companion files, uploaded covers, generated sync maps, sync queue/schedule files, import-account credentials, or `server.config`. Back up `library_root` separately, including its hidden OperaLibre files, and preserve the configuration. Keep `data_dir/sync/`, `sync-jobs.json`, `sync-schedules.json`, `sync-sweep.json`, and `sync-checkpoints/` when moving an installation that uses follow-along generation, and `chapter-transcripts/` and `chapter-notes-schedule.json` when it uses chapter notes. Optional import accounts may need to be reconnected after a move.

For a complete filesystem backup, stop OperaLibre before copying `data_dir` (default `./data/`), the library, and `server.config`, then restart it. Do not copy a running SQLite database with a normal file-copy command: recent writes may still be in its journal. Use the app's export for a portable backup while listening continues.

**Restore backup** on the same card replaces server-owned data with the selected JSON snapshot; it does not change library files or configuration. OperaLibre saves the current state under `data_dir/restore-backups/` first. Other readers must sign in again afterward, and the restoring owner may also need to sign in if the restored account differs. Connected AI assistants are disconnected and must be connected again; whether the AI assistants experiment is on comes back with the backup. After restoring or moving a server, check accounts, book access, listening positions, and library matching before discarding the old installation.

## Updating

```bash
git pull
npm ci
npm run build
# restart the service
```

The Rust binary picks up format changes automatically on next startup, migrating the `data/` directory in place when needed (older JSON state is imported into the SQLite database with a backup left in `data/backup-pre-sqlite/`).
