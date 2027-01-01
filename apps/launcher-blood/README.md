# The OperaLibre launcher in Blood

A second version of `apps/launcher` in the Blood language: it starts and stops the server, and installs updates and goes back when one
fails. No release contains it. `TRADEOFFS.md` says what differs from the Rust one and what is not tested.

`launcher/` is the program, `copyprobe/` a small one for the tests of its copy of the database.

    blood check && blood test
    blood build launcher.main --release --opt s -o OUT
    python3 verify_launcher.py RUST_LAUNCHER OUT SERVER                          # the same situations through both
    python3 verify_elsewhere.py OUT                                              # with a made-up server, also on a Mac or Windows
    python3 ../../script/test_managed_handoff.py OUT                             # the scenarios the Rust launcher has to pass

`.github/workflows/blood-launcher.yml` builds it for macOS and Windows and runs it there when something here changes.
