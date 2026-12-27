# The OperaLibre web app in Blood

A second version of `apps/web` in the Blood language, compiled to WebAssembly. It draws ordinary HTML with React's class names and uses
React's stylesheets, so it needs a build of `apps/web`. No release contains it. `TRADEOFFS.md` says how it is made, what differs from React
and what is not tested.

| Folder | What it is |
| --- | --- |
| `rules/` | what the app decides, without a browser |
| `app/` | its state, what every event does to it, and the drawing |
| `dom/` | finds what changed in a drawing |
| `epub/`, `m4b/` | the reader's books, and chapters of files on the device |
| `host/` | the JavaScript around it, which does what a browser has to do itself |
| `split/`, `slim/`, `tools/` | cut the program into parts and make it smaller |
| `ruleprobe/`, `rulesize/` | programs for the tests |

    npm run build -w @operalibre/web && blood check && blood test
    ./build.sh OUT ../web/dist
    SERVERS=RUST_SERVER,BLOOD_SERVER ./verify_all.sh ../web/dist NODE_MODULES CHROMIUM OUT     # both apps side by side in a browser

`speed_*.mjs` measure the same steps in both.
