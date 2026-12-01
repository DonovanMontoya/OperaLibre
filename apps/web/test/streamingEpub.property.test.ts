import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { epubEntryUrl } from "../src/streamingEpub.ts";

// Names as they appear inside an EPUB: spaces, quotes, brackets, non-Latin text.
const part = fc.oneof(
  fc.stringMatching(/^[A-Za-z0-9 _.!'()*,;&=+$@~#?%"-]{1,14}$/),
  fc.constantFrom("Обложка.jpg", "図 1.png", "it's (1).css", "a*b!.xhtml")
).filter((name) => name !== ".." && name !== "." && !name.includes("\\"));
const member = fc.array(part, { minLength: 1, maxLength: 4 });
const source = fc.tuple(
  fc.constantFrom("https://books.example", "http://192.168.1.20:4920", "https://home.example/operalibre"),
  fc.constantFrom("", "?token=abc%2Bdef", "?token=a&v=2")
).map(([base, query]) => ({ base, query, url: `${base}/api/books/b1/companions/c1${query}` }));

// 35d605af
test("an EPUB member's URL keeps the server prefix and credentials and survives being written into CSS", () => {
  check(fc.property(source, member, fc.boolean(), (from, parts, leadingSlash) => {
    const path = (leadingSlash ? "/" : "") + parts.map(encodeURIComponent).join("/");
    const url = new URL(epubEntryUrl(from.url, path));
    const prefix = `${new URL(from.base).pathname.replace(/\/$/, "")}/api/books/b1/companions/c1/entries/`;
    assert.equal(url.origin, new URL(from.base).origin);
    assert.equal(url.search, from.query);
    assert.equal(url.hash, "");
    assert.ok(url.pathname.startsWith(prefix));
    const encoded = url.pathname.slice(prefix.length);
    // Nothing that ends a quoted or unquoted url(...) or starts a query.
    assert.doesNotMatch(encoded, /[\s"'()!*?#\\]/);
    assert.deepEqual(encoded.split("/").map(decodeURIComponent), parts);
  }));
});
