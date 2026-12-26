# The installer in Blood

What `script/install.sh` does, as a program: it installs OperaLibre from a release on Linux and macOS, or brings an
installation up to date. The options and questions are the same. No release has it, and the website still hands out
`script/install.sh`.

`install.sh` in this folder is the short start for people who paste a line into a terminal. It finds out which computer this
is, fetches the program with `curl` or `wget`, and runs it only when its digest is the one written in the script.
`tools installer` in `script-blood` fills in the digests from a folder of built programs.

```sh
./shield/build.sh                                                  # once, in apps/server-blood; needs Rust
BLOOD_CPU=generic blood build installer.main --release -o installer-program
python3 verify_install.py ./installer-program /tmp/new-folder [CASES] [SEED]
```

## Better than the script

- **Nothing of a release is used before its signature is checked**, and that is done before the first question. The script asks
  everything, fetches a hundred megabytes and then checks.
- It needs no OpenSSL 3, `curl`, `tar` or `sha256sum`. Macs come with none of the first.
- Signed changes of the release keys and moves of the release feed are followed, as installations do.
- The package is unpacked in the installation folder and then renamed into place. When something cannot be moved, everything is
  put back. Ctrl-C at any moment leaves the old version or the new one whole, and nothing else.
- `server.config` keeps who may read it, and stays a link when it was one.
- An old Libation is only replaced by a whole new one, and its download is held against the digest GitHub gives.
- 200 made-up installations and updates took 97 s with the program and 120 s with the script.
- After an update the server is asked at the address in its settings, not always at 127.0.0.1.

## Worse, or only different

- It is 3.8 MB that has to be built for every system; the script is 1,155 lines that run anywhere.
- TLS is done by rustls, which is Rust. The signature is checked with Blood's own Ed25519, which nobody has audited. The server
  does both in the same way.
- It knows no proxies. The script has those of `curl`.
- Built on a current Linux it needs glibc 2.38. For a release it would have to be built on the oldest system that is supported.
- The newest version is read from the signed manifest and not from GitHub's API. Releases before 0.4.6 have no manifest, so they
  cannot be asked for. The script refuses them as well.
- `SHA256SUMS.txt` is not looked at. The signed manifest has the digests.
- Whoever serves `install.sh` is trusted, as with every line that is pasted into a terminal.

## Not tested

- **macOS.** The parts for it (the `.dmg` of Libation, the two `.app` helpers, `xattr`) are written and never ran.
- A real release: every test has a release, keys and a Libation of its own, on this computer.
