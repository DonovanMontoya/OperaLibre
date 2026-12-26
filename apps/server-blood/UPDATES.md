# How a Blood server takes part in updates

The contract for the signed manifest is `docs/update-manifest.md`. This page says what is different when the server is
three processes, and what a release needs before a Blood server can update itself. No release has it yet.

## Which package is whose

| Component in the manifest | Rust server | Blood server |
| --- | --- | --- |
| `server` | its own update | only when the owner goes back to it |
| `server-blood` | only when the owner changes to it | its own update |
| `frontend` | installs it | installs the same one |
| `readalong-sync` | installs it | installs the same one |

- `server` for `linux-x64` holds the Rust server. A Blood server that finds no `server-blood` says so in
  Administration, offers no update, and refuses to install one.
- A `server-blood` package is laid out like the combined package, and its `UPDATE.json` also says `"engine": "blood"`.
  A Blood server checks that after unpacking, so a package listed under the wrong name is not installed either.
- The Rust server checks the same since it can change to this one. Those up to 0.5.9 take whatever is listed as `server`
  and do not look for `engine`. So **a Blood package must never be listed as `server`.** `script/release_manifest.mjs` looks inside each
  package and refuses, and `script/package_release.mjs` only packs a Blood server with `--kind blood`.
- The package is named `operalibre-<version>-blood-<platform>.tar.gz`.
- The program carries its version itself. A release runs `set_version.sh VERSION` in its copy of the source before it
  builds; `script/package_release.mjs` refuses a program that says another one, and `operalibre-server --version` tells.

## Changing servers

In Administration, Experiments, an owner turns "Blood server" on or off. That sends `POST /api/update/install` with the
other server's `engine`, and the rest is an ordinary update by the updater in that package: a trial start, and the old
server back when it fails.

- **Going back is no rollback.** It installs the other server over the data as it is now, so all that was done meanwhile
  stays.
- **A failed trial's writes stay as well.** The updater copies the database before the trial, but puts the copy back only
  when the trial raised the database's format, and both servers have the same one. What a trial writes is the scan's
  result, which the old server's own scan writes over.
- **Both have to read and write the same data.** That is what the release's signed `dataCompatibility` promises, and a
  change is refused without it, also at the same version. Whoever changes how either server stores something raises
  `storageVersion` in `release/data-compatibility.json`.
- **An ordinary update never crosses over.** Without `engine`, each server only looks for its own packages.
- **The way back is in both web apps,** and is shown on a Blood server also when no release can be read.

`verify_switch.py` changes six times with real use on each side, compares all that both can say about the data, and puts
in servers that do not start.

## Who waits for whom

`operalibre-updater` is the launcher (`apps/launcher`) under another name. It is the same program for both servers, and
nothing in it had to change. This is what it asks of a server, and how Blood answers:

1. **`--server-pid`: a process that is gone when the server is.** That is the keeper, the first of the three. Any
   other one is started again when it ends. The request handler finds it two parents up, and checks that it runs the
   same program.
2. **`operalibre-server.pid` in the data folder.** The process with the connections writes the keeper's number there
   once it has the port. The launcher checks that number's program and signals its process group, so all three stop.
3. **Gone within 45 seconds, with the port closed.** Once the updater runs, new requests get 503. The handler waits
   up to 25 seconds for the ones under way, stores open listening sittings, ends the programs it started, leaves a note
   beside its socket and exits. The process above it sees the note, gives answers on their way 2 seconds, and exits
   instead of starting a new handler. The keeper then exits too.
4. **An updater that gives up at once must not take the server down.** The handler watches it for 1.5 seconds. If it
   ends in that time the server stays up and the install fails with a message. (Rust stops anyway.)
5. **`OPERALIBRE_UPDATE_TRIAL`.** The variable reaches all three processes. Until the commit, only the health check, the
   commit and the web app's files answer. The scan runs, because the old server scans again if it has to come back;
   everything else that works in the background waits.
6. **`POST /api/update-trial/commit`.** `update-trial-committed` is the moment that counts, as in Rust. The updater
   removes it when it is done, but the token stays in the environment, and a handler or front that crashes a week
   later would start closed. So the token is also kept in `update-trial-opened`. Every update has a token of its own,
   so an old file never opens a new trial.
7. **A place to meet after the old server is gone.** With `PrivateTmp`, systemd removes the service's `/tmp` as soon as
   its first process ends, and the updater starts the new server after that. The two processes then meet in the data
   folder, or in `/dev/shm` when that path is too long for a socket (`verify_switch_service.py`).

If the handler crashes after it started the updater and before it left its note, a new handler starts and the updater
gives up after 45 seconds, before it has changed anything.

## Replacing the web app and the add-on

A new folder is unpacked in `updates`, moved beside the old one, and then the two trade places in one step
(`renameat2`), so no request finds the folder missing. The old one is moved to `update-backups`. On file systems that
cannot trade places it takes two steps. Between two disks it is copied. After a failure the old version is in place, or
the message says where it is. `update-backups` has the layout and the tidying rules the Rust server and the updater use.

## For tests

`OPERALIBRE_TEST_UPDATES` (a release server, `http://127.0.0.1:PORT/` only), `OPERALIBRE_TEST_UPDATE_KEYS` and
`OPERALIBRE_TEST_VERSION` count only while `OPERALIBRE_TEST_FAULTS` is set. With faults on and no stand-in the server
asks nobody. An ordinary start does not read them.
