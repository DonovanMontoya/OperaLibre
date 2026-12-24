# What the tests compare with

`verify_all.sh` takes seven programs. All are built outside this repository's folders and none is ever run as a real server.

1. The Rust server as it is: `cargo build --manifest-path apps/server/Cargo.toml`.
2. `tag-oracle`: what the Rust server's tag library reads from a file.
3. The Rust server with `rust-libro.patch`: Libro.fm, OpenAI and Anthropic are reached at addresses from the environment.
4. `align-oracle`: answers of the Rust server's own matching code.
5. The Rust server with `rust-updates.patch`: releases and signing keys come from the environment.
6. The launcher: `apps/launcher-blood` or `apps/launcher`.
7. The Rust server with `rust-gifts.patch`: a gift broker on this machine is allowed, and Cloudflare's address comes from the environment.

Copy the repository somewhere else, then `patch -p1 < rust-NAME.patch` and build. All three fit together in one copy, which
then needs `--features operalibre-sharing/test-fixtures`. That one build serves for 3, 5 and 7, and for `verify_switch.py`.

The two programs here build with `cargo build --release`. Set `CARGO_TARGET_DIR` to a folder outside the repository.

Run the tests without a way to the internet, for example with `unshare -rn`, and with only `ffmpeg` and `ffprobe` on the `PATH`.
