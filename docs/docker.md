---
title: Docker
nav_order: 3.5
---

# Docker

OperaLibre can run as a single container that serves both the server and the web app. You need Docker with Compose on the machine that holds your audiobooks. Images are published for 64-bit Intel and AMD computers and for 64-bit ARM, such as a Raspberry Pi 4 or 5 running a 64-bit system.

## Start it

Make a folder for OperaLibre, download the Compose file into it, and start the container:

```bash
mkdir operalibre && cd operalibre
curl -fsSLO https://raw.githubusercontent.com/DonovanMontoya/OperaLibre/main/compose.yaml
docker compose up -d
```

Open `http://<server-address>:4920` from any device on your network, enter that same address when the app asks which server to connect to, and create the owner account. Until you do, anyone on the network who opens the page can create it, so do this right away.

Put audiobooks in the `audiobooks` folder that appeared next to `compose.yaml`, one folder per book (see [Library layout](library-layout.md)), or upload them from the app. The server keeps its database, accounts, and listening progress in `docker-data`.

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
- `OPERALIBRE_UID` and `OPERALIBRE_GID` are the account the server runs as, 1000 by default. Set them to the owner of your audiobook folder (`id -u` and `id -g`), because uploads, imports, and MP4 conversion write into the library. The container gives the data folder to this account when it starts. It never changes owners inside your audiobook folder.

Run `docker compose up -d` again after changing `.env`.

Keep the data folder on a local disk, not a network share.

Don't point the container at the data folder of an OperaLibre you already run some other way while that server is running. Two servers must never use the same data folder at once. To move an existing installation into Docker, choose **Export backup** in Administration, stop the old server, then set `OPERALIBRE_DATA` to its data folder and `OPERALIBRE_AUDIOBOOKS` to the same audiobook folder it used.

## Settings

The container listens on the network as a trusted-LAN server (`deployment_mode = lan`), stores data in `/data`, and reads books from `/audiobooks`. For other settings, such as upload limits, create a `server.config` with only the keys you want to change and uncomment its line in `compose.yaml`:

```config
max_upload_gib = 50
allowed_origins = https://books.example.com
```

Leave `library_root`, `data_dir`, `web_dist_dir`, `deployment_mode`, `host`, and `port` out of this file; the container already sets them, and values in this file override the container's environment. See [Configuration](configuration.md) for every key.

## Reach it from outside your home

Plain HTTP is fine on your home network or over Tailscale. Docker publishes the port on every network the machine is connected to, and its rules bypass firewalls such as ufw. If the machine has a public address, publish the port on its home network address only, for example `192.168.1.20:4920:4920` under `ports` in `compose.yaml`. For access over the internet, use HTTPS through a reverse proxy, and switch OperaLibre to the `proxy` profile, which requires a one-time setup token and marks sign-in cookies secure.

The `proxy` profile only listens on `127.0.0.1`, so on Linux run the container on the host network and point nginx or Caddy at `127.0.0.1:4920` as described in [Deployment](deployment.md#reverse-proxy-with-tls-nginx). In `compose.yaml`, remove the `ports` section, add `network_mode: host` under `operalibre`, and add the profile under `environment`:

```yaml
    network_mode: host
    environment:
      OPERALIBRE_DEPLOYMENT_MODE: proxy
```

On a fresh server, the setup token appears in the logs: `docker compose logs operalibre`.

To ask for that token without switching profiles, for example on a rented cloud machine where others could reach the port before you create the owner, add `OPERALIBRE_REQUIRE_SETUP_TOKEN: "true"` under `environment` before the first start.

## Update

```bash
docker compose pull
docker compose up -d
```

Your data and library stay in their folders. **Update server** and **Update frontend** in Administration are not available in the container; pull the new image instead. To stay on one version, set `OPERALIBRE_IMAGE=ghcr.io/donovanmontoya/operalibre:0.5.6` in `.env`.

## Back up

**Export backup** in Administration works as usual while the server runs. For a full copy, stop the container first, then copy the data folder, your audiobook folder, and `server.config` if you made one:

```bash
docker compose stop
cp -a docker-data /path/to/backup/
docker compose start
```

See [Backups](deployment.md#backups) for what the export includes.

## Build the image yourself

From a clone of the repository:

```bash
docker build -t operalibre --build-arg CARGO_BUILD_JOBS=2 .
```

Then set `OPERALIBRE_IMAGE=operalibre` in `.env`. Compiling the server takes a long time on a Raspberry Pi or a NAS. Fewer build jobs use less memory.

## Not included in the container

- The read-along sync add-on cannot be installed from Administration. Companion books with their own sync files still work.
- Audible import through Libation is not included.
- **Move library** in Administration does not work in the container. To move the library, stop the container, move the folder on the host, and set `OPERALIBRE_AUDIOBOOKS` to the new location.
