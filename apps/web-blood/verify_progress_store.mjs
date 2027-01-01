// Run with node verify_progress_store.mjs NODE_MODULES [CHROMIUM]. Set BROWSER=webkit or BROWSER=firefox for other engines.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";

const [modules, executablePath] = process.argv.slice(2);
const playwright = createRequire(resolve(modules ?? ".") + "/")("playwright");
const browser = await playwright[process.env.BROWSER ?? "chromium"].launch({ executablePath });
try {
  // Expose the actual command table in a fresh origin. Nothing goes out to a server or to a user's database.
  const page = await browser.newPage();
  const host = readFileSync(new URL("host/host.js", import.meta.url), "utf8")
    .replace("const store = {}, cap = globalThis.Capacitor;", "return { asks, files };");
  await page.route("**/*", route => route.request().url().endsWith("/host.js")
    ? route.fulfill({ contentType: "text/javascript", body: host })
    : route.fulfill({ contentType: "text/html", body: "<!doctype html>" }));
  await page.goto("https://progress.invalid/");
  const result = await page.evaluate(async () => {
    const { open } = await import("/host.js");
    const empty = new Response(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]), { headers: { "Content-Type": "application/wasm" } });
    const { asks, files } = await open(empty, document.body);
    const book = "a", or = "progress:u:a", key = "server:" + or;
    const old = { bookId: book, positionSeconds: 120 }, newer = { bookId: book, positionSeconds: 240 };
    const notes = [], reads = [], atomic = [];
    let abort = false, committed = false, scopedWrite;
    // A request can succeed but still be rolled back. Abort after its success, before transaction completion.
    const put = IDBObjectStore.prototype.put, remove = IDBObjectStore.prototype.delete;
    IDBObjectStore.prototype.put = function (...args) {
      const request = put.apply(this, args);
      if (args[1] === key) scopedWrite = this.transaction;
      if (args[1] === key && abort) request.addEventListener("success", () => this.transaction.abort());
      this.transaction.addEventListener("complete", () => { committed = true; });
      return request;
    };
    IDBObjectStore.prototype.delete = function (id) {
      if (id === or) atomic.push(scopedWrite === this.transaction);
      return remove.call(this, id);
    };
    const note = async (id, value) => {
      committed = false;
      await asks.note({ key: id, value }, status => notes.push([status, committed]));
    };
    const read = () => asks.record({ key, or, book }, (status, text) => reads.push([status, JSON.parse(text)?.positionSeconds]));
    const copy = async prefix => {
      let records;
      await asks.records({ from: [prefix] }, (_, text) => { records = JSON.parse(text); });
      return records[0]?.positionSeconds ?? null;
    };
    const copies = () => Promise.all([copy("server:progress:u:"), copy("progress:u:")]);
    await note(or, old);
    abort = true;
    await note(key, newer);
    await read();
    const failed = await copies();
    abort = false;
    await read();
    const moved = await copies();
    await note(or, old);
    await note(key, newer);
    await read();
    const existing = await copies();
    files.album = { url: URL.createObjectURL(new Blob(["cover"])) };
    await asks.drop({ file: "album" });
    return { notes, reads, atomic, failed, moved, existing, dropped: !files.album };
  });
  assert.deepEqual(result, {
    notes: [[1, true], [0, false], [1, true], [1, true]],
    reads: [[1, 120], [1, 120], [1, 240]],
    atomic: [true, true],
    failed: [null, 120], moved: [120, null], existing: [240, 120], dropped: true
  });
  console.log("Progress transactions and file release passed.");
} finally {
  await browser.close();
}
