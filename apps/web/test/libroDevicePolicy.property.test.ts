import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { libroCoverURL, libroPage } from "../src/libroDevicePolicy.ts";

const page = (...audiobooks: unknown[]) => ({ total_pages: 1, audiobooks });

// 135a052c
test("an ISBN sent as a JSON number is kept digit for digit", () => {
  check(fc.property(fc.integer({ min: 1_000_000_000, max: 9_999_999_999_999 }), fc.string(), (isbn, title) => {
    assert.equal(libroPage(page({ isbn, title })).books[0].isbn, String(isbn));
  }));
});

// 135a052c
test("a number that is not an exact ISBN is refused, never rounded or coerced into one", () => {
  const inexact = fc.oneof(
    fc.integer({ min: 1_000_000_000, max: 9_999_999_999_999 }).map((value) => value + 0.5),
    fc.integer({ min: 1_000_000_000, max: 9_999_999_999_999 }).map((value) => -value),
    fc.integer({ min: 0, max: 999_999_999 }),
    fc.constantFrom(Number.NaN, Number.POSITIVE_INFINITY, 1e21, 9_781_234_567_890_123)
  );
  check(fc.property(inexact, (isbn) => {
    assert.throws(() => libroPage(page({ isbn, title: "Title" })), /unexpected book record/);
  }));
});

// A value that would be recognisable if it leaked into an error message.
const secret = fc.stringMatching(/^[a-z]{6}$/).map((value) => `SECRET${value}`);
const rejected = fc.tuple(secret, fc.constantFrom("isbn", "longIsbn", "title", "record")).map(([secret, where]) => {
  const signedUrl = `https://cdn.libro.fm/${secret}?signature=${secret}`;
  if (where === "isbn") return { secret, record: { isbn: secret, title: secret, cover_url: signedUrl } };
  if (where === "longIsbn") return { secret, record: { isbn: `97812345678901${secret}`, title: secret } };
  if (where === "title") return { secret, record: { isbn: "9781234567890", title: { text: secret }, cover_url: signedUrl } };
  return { secret, record: [secret, signedUrl] };
});

// 5200c870
test("a rejected Libro.fm record is reported by position and shape, never by what it contained", () => {
  check(fc.property(rejected, fc.nat(3), ({ secret, record }, before) => {
    const valid = { isbn: "9781234567890", title: "Fine" };
    assert.throws(
      () => libroPage(page(...Array.from({ length: before }, () => valid), record)),
      (error: Error) => !error.message.includes(secret) && error.message.includes(`(${before + 1}: `)
    );
  }));
});

const coverHost = fc.constantFrom("libro.fm", "covers.libro.fm", "cdn.example.com");
const coverPath = fc.array(fc.stringMatching(/^[a-z0-9]{1,6}$/), { minLength: 1, maxLength: 3 }).map((parts) => `/${parts.join("/")}.jpg`);

// 2062f373
test("a cover address is always usable over HTTPS, or dropped", () => {
  check(fc.property(
    fc.constantFrom("https://", "http://", "//", ""), coverHost, coverPath, fc.constantFrom("", " ", "\n"),
    (prefix, host, path, padding) => {
      const raw = `${padding}${prefix}${prefix ? host : ""}${path}${padding}`;
      assert.equal(libroCoverURL(raw), `https://${prefix ? host : "libro.fm"}${path}`);
    }
  ));
  check(fc.property(fc.oneof(fc.webUrl(), fc.string(), fc.jsonValue()), (raw) => {
    const cover = libroCoverURL(raw);
    if (cover === null) return;
    const url = new URL(cover);
    assert.equal(url.protocol, "https:");
    assert.equal(url.username + url.password + url.port, "");
  }));
});
