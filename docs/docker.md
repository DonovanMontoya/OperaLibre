---
title: Docker
nav_order: 3.5
---

# Docker

OperaLibre can run as a single container that serves both the server and the web app. You need Docker with Compose on the machine that holds your audiobooks.

## Start it

Clone the repository, create folders for server data and audiobooks, and start the container:

```bash
git clone https://github.com/DonovanMontoya/OperaLibre.git
cd OperaLibre
mkdir -p docker-data audiobooks
docker compose up -d --build
```

The first build compiles the server and can take a while, especially on a Raspberry Pi or a NAS. If the build runs out of memory, add `OPERALIBRE_BUILD_JOBS=1` to a `.env` file beside `compose.yaml` (see below) to compile one piece at a time. When it finishes, open `http://<server-address>:4920` from any device on your network, enter that same address when the app asks which server to connect to, and create the owner account. Until you do, anyone on the network who opens the page can create it, so do this right away.

The container runs as user and group 1000, which must own `docker-data` and `audiobooks`. If your account has a different ID, set it as described below before the first start.

Put audiobooks in the `audiobooks` folder, one folder per book (see [Library layout](library-layout.md)), or upload them from the app.

Don't point the container at the data folder of an OperaLibre you already run some other way while that server is running. Two servers must never use the same data folder at once. To move an existing installation into Docker, choose **Export backup** in Administration, stop the old server, then set `OPERALIBRE_DATA` to its data folder and `OPERALIBRE_AUDIOBOOKS` to the same audiobook folder it used.

## Use your existing folders

`compose.yaml` reads a few optional settings from a `.env` file beside it:

```bash
# .env
OPERALIBRE_AUDIOBOOKS=/srv/audiobooks
OPERALIBRE_DATA=/srv/operalibre-data
OPERALIBRE_PORT=4920
OPERALIBRE_UID=1000
OPERALIBRE_GID=1000
```

- `OPERALIBRE_AUDIOBOOKS` is the audiobook folder on the host.
- `OPERALIBRE_DATA` is where the server keeps its database, accounts, and listening progress. It defaults to `docker-data`.
- `OPERALIBRE_PORT` is the port other devices connect to.
- `OPERALIBRE_UID` and `OPERALIBRE_GID` are the account the server runs as. Use the owner of your audiobook folder (`id -u` and `id -g`). That account must be able to read and write both the audiobook folder and the data folder, because uploads, imports, and MP4 conversion write into the library.

Run `docker compose up -d` again after changing `.env`.

Keep the data folder on a local disk, not a network share: it holds the database, accounts, and listening progress.

If the container stops right after starting with `Operation not permitted` in `docker compose logs`, the account it runs as does not own the data folder. Fix the owner, or set `OPERALIBRE_UID` and `OPERALIBRE_GID` to match it.

## Settings

The container listens on the network as a trusted-LAN server (`deployment_mode = lan`), stores data in `/data`, and reads books from `/audiobooks`. For other settings, such as upload limits, create a `server.config` with only the keys you want to change and uncomment its line in `compose.yaml`:

```config
max_upload_gib = 50
allowed_origins = https://books.example.com
```

Leave `library_root`, `data_dir`, and `web_dist_dir` out of this file; the container already sets them. See [Configuration](configuration.md) for every key.

## Reach it from outside your home

Plain HTTP is fine on your home network or over Tailscale. Docker publishes the port on every network the machine is connected to, and its rules bypass firewalls such as ufw. If the machine has a public address, publish the port on its home network address only, for example `192.168.1.20:4920:4920` under `ports` in `compose.yaml`. For access over the internet, use HTTPS through a reverse proxy, and switch OperaLibre to the `proxy` profile, which requires a one-time setup token and marks sign-in cookies secure.

The `proxy` profile only listens on `127.0.0.1`, so on Linux run the container on the host network and point nginx or Caddy at `127.0.0.1:4920` as described in [Deployment](deployment.md#reverse-proxy-with-tls-nginx). In `compose.yaml`, remove the `ports` section and add:

```yaml
    network_mode: host
    environment:
      OPERALIBRE_DEPLOYMENT_MODE: proxy
```

On a fresh server, the setup token appears in the logs: `docker compose logs operalibre`.

## Update

```bash
git pull
docker compose up -d --build
```

Your data and library stay in their folders. **Update server** and **Update frontend** in Administration are not available in the container; update the image instead.

## Back up

**Export backup** in Administration works as usual while the server runs. For a full copy, stop the container first, then copy the data folder, your audiobook folder, and `server.config` if you made one:

```bash
docker compose stop
cp -a docker-data /path/to/backup/
docker compose start
```

See [Backups](deployment.md#backups) for what the export includes.

## Not included in the container

- The read-along sync add-on cannot be installed from Administration. Companion books with their own sync files still work.
- Audible import through Libation is not included.
