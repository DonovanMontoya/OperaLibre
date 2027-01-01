#!/bin/bash
# Runs the tests of share-broker/ against the broker in Blood. Usage: test/today.sh OUT, where OUT is what build.sh made.
# The tests that call today's functions one by one keep testing those; what goes through the Worker goes through Blood.
set -e; out=$(realpath "$1"); cd "$(dirname "$0")/../.."; there=$(mktemp -d); trap 'rm -r "$there"' EXIT
mkdir -p "$there/share-broker/dist-test" "$there/apps/web"; cp -r share-broker/test "$there/share-broker/"; cp README.md "$there/"; cp -r apps/web/src "$there/apps/web/"
cp "$out"/broker.* "$there/share-broker/dist-test/"; echo '{"type":"module"}' > "$there/package.json"; [ ! -d node_modules ] || ln -s "$PWD/node_modules" "$there/node_modules"
node -e 'const fs = require("fs"); for (const [n, t] of Object.entries(JSON.parse(fs.readFileSync("apps/server/src/share_broker_worker.json")).modules)) if (n !== "index.js") fs.writeFileSync(process.argv[1] + "/" + n, t)' "$there/share-broker/dist-test"
cat > "$there/share-broker/dist-test/index.js" <<'J'
import { readFileSync } from "node:fs";
import { broker } from "./broker.js";
const made = broker(new WebAssembly.Module(readFileSync(new URL("./broker.wasm", import.meta.url))));
export const SecureRoom = made.SecureRoom;
export default made.default;
J
cd "$there/share-broker/test"; ls ./*.test.mjs | grep -v webrtc | xargs node --test
