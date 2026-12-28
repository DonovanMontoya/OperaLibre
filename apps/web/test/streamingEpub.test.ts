import assert from "node:assert/strict";
import test, { type TestContext } from "node:test";
import { createRequire } from "node:module";
import { posix } from "node:path";
import { revalidatedCompanion } from "../src/companionCache.ts";
import { EpubBook, EpubResources, type ManifestItem } from "../src/epub/index.ts";
import { ARCHIVE_TRUST_MS, epubEntryUrl, prepareEpubRead, prepareStreamingEpub, streamingArchive, supportsStreamingEpub } from "../src/streamingEpub.ts";

const source = "https://books.example/prefix/api/books/book/companions/epub?token=media";

test("member URLs retain proxy prefix and media credentials, encoding archive names", () => {
  assert.equal(epubEntryUrl(source, "/OPS/My%20Image%23one.jpg"),
    "https://books.example/prefix/api/books/book/companions/epub/entries/OPS/My%20Image%23one.jpg?token=media");
  assert.throws(() => epubEntryUrl(source, "/../secret"));
  assert.equal(supportsStreamingEpub(source), true);
  assert.equal(supportsStreamingEpub("blob:https://books.example/file"), false);
  assert.equal(supportsStreamingEpub("https://other.example/book.epub"), false);
});

test("archive prepares image URLs without downloading images or the whole EPUB", async (t) => {
  const fetch = t.mock.method(globalThis, "fetch", async () => new Response("chapter one"));
  const archive = streamingArchive(source, new AbortController().signal, "container");
  assert.equal(await archive.getText("/META-INF/container.xml"), "container");
  await archive.createUrl("/OPS/later-chapter-image.jpg");
  assert.equal(fetch.mock.callCount(), 0);
  assert.equal(await archive.getText("/OPS/chapter1.xhtml"), "chapter one");
  assert.equal(fetch.mock.callCount(), 1);
  assert.match(String(fetch.mock.calls[0].arguments[0]), /entries\/OPS\/chapter1.xhtml/);
});

test("streaming substitutions replace overlapping names once in chapters and CSS", async (t) => {
  await cachedEpubFixture(t);
  const names = ["a.jpg", "aa.jpg", "images/a.jpg", "epub", "media", "prefix", "it's(1).png", "style.css"];
  const css = `a{background:url('aa.jpg')}b{background:url("it's(1).png")}c{background:url(images/a.jpg)}`;
  const originalFetch = globalThis.fetch;
  const fetch = t.mock.method(globalThis, "fetch", async () => new Response(css));
  const archive = streamingArchive(source, new AbortController().signal, "container");
  const resolve = (href: string) => posix.resolve("/OPS", href);
  const manifest: Record<string, ManifestItem> = Object.fromEntries(names.map((href, index) => [String(index), {
    id: String(index),
    href,
    mediaType: href.endsWith(".css") ? "text/css" : "image/png",
    properties: [],
    resolvedPath: resolve(href)
  }]));
  const resources = new EpubResources(manifest, archive);
  await resources.prepare();
  assert.equal(fetch.mock.callCount(), 1);
  assert.equal(String(fetch.mock.calls[0].arguments[0]), epubEntryUrl(source, "/OPS/style.css"));
  const images = names.slice(0, -1);
  const html = images.map((name) => `<img src="${name}"/>`).join("");
  const prose = '<p id="a.jpg">aa.jpg a.jpg</p><a href="https://example.org/a.jpg">a.jpg</a><a href="a.jpg">page</a><area href="aa.jpg"/>';
  const output = await resources.substitute(`<div>${html}${prose}</div>`, "/OPS/chapter.xhtml");
  assert.ok(output.includes(prose), output);
  for (const name of images) assert.ok(output.includes(epubEntryUrl(source, resolve(name))), output);
  const cssUrl = resources.replacementUrls[names.indexOf("style.css")]!;
  const rewritten = await (await originalFetch(cssUrl)).text();
  assert.equal(
    rewritten,
    `a{background:url('${epubEntryUrl(source, "/OPS/aa.jpg")}')}b{background:url("${epubEntryUrl(source, "/OPS/it's(1).png")}")}c{background:url(${epubEntryUrl(source, "/OPS/images/a.jpg")})}`
  );
  assert.match(rewritten, /it%27s%281%29\.png/);
  archive.destroy();
  await assert.rejects(originalFetch(cssUrl));
});

test("member URL punctuation is safe in quoted and unquoted CSS URLs", async () => {
  const archive = streamingArchive(source, new AbortController().signal, "container");
  const url = await archive.createUrl("/OPS/it's(1)!*.png");
  assert.equal(url, "https://books.example/prefix/api/books/book/companions/epub/entries/OPS/it%27s%281%29%21%2A.png?token=media");
  assert.equal(decodeURIComponent(new URL(url).pathname.split("/entries/")[1]), "OPS/it's(1)!*.png");
});

test("old servers fall back, but access failures are not concealed", async (t) => {
  const fetch = t.mock.method(globalThis, "fetch", async () => new Response("", { status: 404 }));
  assert.equal(await prepareStreamingEpub(source, new AbortController().signal), null);
  fetch.mock.mockImplementation(async () => new Response("", { status: 403 }));
  await assert.rejects(prepareStreamingEpub(source, new AbortController().signal), /403/);
});

test("a legacy media-token probe retries the authenticated whole-file URL", async (t) => {
  const bytes = new Uint8Array([1, 2, 3]).buffer;
  const requests: string[] = [];
  t.mock.method(globalThis, "fetch", async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    requests.push(url);
    assert.equal(new URL(url).searchParams.get("token"), "media");
    assert.equal(new Headers(init?.headers).has("Authorization"), false);
    return url.includes("/entries/")
      ? new Response("", { status: 401 }) : new Response(bytes);
  });
  let saved: ArrayBuffer | null = null;
  const prepared = await prepareEpubRead(source, new AbortController().signal,
    async () => { assert.fail("A successful retry must not use cached bytes"); },
    (url, signal) => revalidatedCompanion(url, async () => null, async (data) => { saved = data; }, signal));
  assert.deepEqual(prepared.data, bytes);
  assert.deepEqual(saved, bytes);
  assert.deepEqual(requests, [epubEntryUrl(source, "META-INF/container.xml"), source]);
});

for (const status of [401, 403]) {
  test(`legacy probe retry preserves whole-file HTTP ${status} without cache rescue`, async (t) => {
    let requests = 0;
    t.mock.method(globalThis, "fetch", async () => new Response("", { status: ++requests === 1 ? 401 : status }));
    const cached = async () => { assert.fail("An access denial must not read cached bytes"); };
    await assert.rejects(prepareEpubRead(source, new AbortController().signal, cached,
      (url, signal) => revalidatedCompanion(url, cached, async () => { assert.fail("Denied bytes must not be saved"); }, signal)),
    new RegExp(`Companion request failed with ${status}`));
    assert.equal(requests, 2);
  });
}

test("a legacy 401 probe also retries without a whole-file loader", async (t) => {
  const bytes = new Uint8Array([4, 5, 6]).buffer;
  let requests = 0;
  t.mock.method(globalThis, "fetch", async () => ++requests === 1
    ? new Response("", { status: 401 }) : new Response(bytes));
  const result = await prepareEpubRead(source, new AbortController().signal);
  assert.deepEqual(result.data, bytes);
  assert.equal(requests, 2);
});

test("closing the reader cancels subsequent chapter reads", async (t) => {
  const fetch = t.mock.method(globalThis, "fetch", async () => new Response("chapter"));
  const controller = new AbortController();
  const archive = streamingArchive(source, controller.signal, "container");
  controller.abort();
  await assert.rejects(archive.getText("/OPS/chapter.xhtml"), { name: "AbortError" });
  assert.equal(fetch.mock.callCount(), 0);
});

test("a cached preview opens on a network outage without downloaded audio", async (t) => {
  t.mock.method(globalThis, "fetch", async () => { throw new TypeError("Network unavailable"); });
  const bytes = new ArrayBuffer(12);
  const prepared = await prepareEpubRead(source, new AbortController().signal, async () => bytes);
  assert.equal(prepared.data, bytes);
});

test("normal member streaming never reads a whole cached preview", async (t) => {
  t.mock.method(globalThis, "fetch", async () => new Response("container"));
  let cachedReads = 0;
  const prepared = await prepareEpubRead(source, new AbortController().signal, async () => {
    cachedReads += 1;
    return new ArrayBuffer(12);
  });
  assert.ok(prepared.archive);
  assert.equal(cachedReads, 0);
});

test("cached previews do not conceal HTTP denial or cancellation", async (t) => {
  const fetch = t.mock.method(globalThis, "fetch", async () => new Response("", { status: 403 }));
  let cachedReads = 0;
  const cached = async () => { cachedReads += 1; return new ArrayBuffer(12); };
  await assert.rejects(prepareEpubRead(source, new AbortController().signal, cached), /403/);
  fetch.mock.mockImplementation(async () => { throw new TypeError("Offline"); });
  const controller = new AbortController();
  await assert.rejects(prepareEpubRead(source, controller.signal, async () => {
    controller.abort();
    return new ArrayBuffer(12);
  }), { name: "AbortError" });
  assert.equal(cachedReads, 0);
});

test("old-server whole-file fallback can still use an offline cached preview", async (t) => {
  let requests = 0;
  t.mock.method(globalThis, "fetch", async () => {
    if (++requests === 1) return new Response("", { status: 404 });
    throw new TypeError("Network unavailable");
  });
  const bytes = new ArrayBuffer(12);
  assert.equal((await prepareEpubRead(source, new AbortController().signal, async () => bytes)).data, bytes);
  assert.equal(requests, 2);
});

async function cachedEpubFixture(t: TestContext) {
  const require = createRequire(import.meta.url);
  const JSZip = require("jszip");
  const { DOMParser, XMLSerializer } = require("@xmldom/xmldom");
  for (const [key, value] of Object.entries({ DOMParser, XMLSerializer })) {
    const descriptor = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { value, configurable: true });
    t.after(() => {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    });
  }
  const files: Record<string, string> = {
    "META-INF/container.xml": '<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="OPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>',
    "OPS/content.opf": '<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">cached</dc:identifier><dc:title>Cached</dc:title><dc:language>en</dc:language><meta property="rendition:layout">reflowable</meta></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="chapter" href="chapter.xhtml" media-type="application/xhtml+xml"/><item id="image" href="image.png" media-type="image/png"/><item id="css" href="style.css" media-type="text/css"/></manifest><spine><itemref idref="chapter"/></spine></package>',
    "OPS/nav.xhtml": '<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc" id="toc"><ol><li><a href="chapter.xhtml">Chapter one</a></li></ol></nav></body></html>',
    "OPS/chapter.xhtml": '<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Chapter</title><link rel="stylesheet" href="style.css"/></head><body><p>Cached first chapter</p><img src="image.png"/></body></html>',
    "OPS/style.css": 'body{background-image:url("image.png")}',
    "OPS/image.png": "cached image bytes"
  };
  const zip = new JSZip();
  for (const [path, text] of Object.entries(files)) zip.file(path, text);
  const bytes: ArrayBuffer = await zip.generateAsync({ type: "arraybuffer" });
  return { files, bytes };
}

for (const failedPath of ["OPS/content.opf", "OPS/nav.xhtml", "OPS/chapter.xhtml", "OPS/style.css"]) {
  test(`post-container ${failedPath} network failure recovers cached chapters and images`, { timeout: 3000 }, async (t) => {
    const { files, bytes } = await cachedEpubFixture(t);
    const originalFetch = globalThis.fetch;
    const fetch = t.mock.method(globalThis, "fetch", async (url: RequestInfo | URL) => {
      const path = decodeURIComponent(new URL(String(url)).pathname.split("/entries/")[1]);
      if (path === failedPath) throw new TypeError("Network unavailable after container");
      assert.ok(files[path], path);
      return new Response(files[path]);
    });
    let cachedReads = 0;
    const prepared = await prepareEpubRead(source, new AbortController().signal, async () => {
      cachedReads += 1;
      return bytes;
    });
    assert.ok(prepared.archive);
    const book = new EpubBook(prepared.archive);
    await book.opened;
    assert.equal((await book.loaded.navigation).toc[0].label, "Chapter one");
    const output = await book.section(0)!.render(book.load.bind(book));
    assert.match(output, /Cached first chapter/);
    assert.doesNotMatch(output, /books\.example/);
    const imageUrl = book.resources.replacementUrls[book.resources.urls.indexOf("image.png")]!;
    assert.match(output, new RegExp(imageUrl));
    assert.equal(await (await originalFetch(imageUrl)).text(), "cached image bytes");
    const cssUrl = book.resources.replacementUrls[book.resources.urls.indexOf("style.css")]!;
    assert.equal(await (await originalFetch(cssUrl)).text(), `body{background-image:url("${imageUrl}")}`);
    assert.equal(cachedReads, 1);
    assert.ok(fetch.mock.callCount() <= 5);
    book.destroy();
    await assert.rejects(originalFetch(imageUrl));
    await assert.rejects(originalFetch(cssUrl));
  });
}

test("lazy asset failures redisplay from a local copy only when the network is down", { timeout: 3000 }, async (t) => {
  const { files, bytes } = await cachedEpubFixture(t);
  let offline = false;
  t.mock.method(globalThis, "fetch", async (url: RequestInfo | URL) => {
    if (offline) throw new TypeError("Network unavailable after chapter text");
    const path = decodeURIComponent(new URL(String(url)).pathname.split("/entries/")[1]);
    assert.ok(files[path], path);
    return new Response(files[path]);
  });
  let cachedReads = 0;
  const prepared = await prepareEpubRead(source, new AbortController().signal, async () => {
    cachedReads += 1;
    return bytes;
  });
  assert.ok(prepared.archive);
  const book = new EpubBook(prepared.archive);
  await book.opened;
  const online = await book.section(0)!.render(book.load.bind(book));
  assert.match(online, /books\.example\/prefix\/api\/books\/book\/companions\/epub\/entries\/OPS\/image\.png/);

  // A missing asset while the server is reachable is not an outage.
  assert.equal(await book.recoverAssets(), false);
  assert.equal(cachedReads, 0);

  offline = true;
  assert.equal(await book.recoverAssets(), true);
  const local = await book.section(0)!.render(book.load.bind(book));
  assert.doesNotMatch(local, /books\.example/);
  const imageUrl = book.resources.replacementUrls[book.resources.urls.indexOf("image.png")]!;
  assert.match(imageUrl, /^blob:/);
  assert.match(local, new RegExp(imageUrl));
  assert.equal(cachedReads, 1);
  // Later failures of local URLs cannot loop into another recovery.
  assert.equal(await book.recoverAssets(), false);
  book.destroy();
});

test("lazy asset failures without a local copy keep the streamed page", async (t) => {
  t.mock.method(globalThis, "fetch", async () => new Response("container"));
  const prepared = await prepareEpubRead(source, new AbortController().signal, async () => null);
  assert.ok(prepared.archive);
  t.mock.method(globalThis, "fetch", async () => { throw new TypeError("Offline"); });
  assert.equal(await prepared.archive.recoverAssets(), false);
});

test("a network failure without a local copy does not break later streamed reads", { timeout: 3000 }, async (t) => {
  const { files } = await cachedEpubFixture(t);
  let offline = false;
  t.mock.method(globalThis, "fetch", async (url: RequestInfo | URL) => {
    const path = decodeURIComponent(new URL(String(url)).pathname.split("/entries/")[1]);
    if (offline && path === "OPS/chapter.xhtml") throw new TypeError("Network briefly unavailable");
    assert.ok(files[path], path);
    return new Response(files[path]);
  });
  let cachedReads = 0;
  const prepared = await prepareEpubRead(source, new AbortController().signal, async () => {
    cachedReads += 1;
    return null;
  });
  assert.ok(prepared.archive);
  const book = new EpubBook(prepared.archive);
  await book.opened;
  offline = true;
  await assert.rejects(prepared.archive.getText("/OPS/chapter.xhtml"), TypeError);
  offline = false;
  assert.match(await prepared.archive.getText("/OPS/chapter.xhtml"), /Cached first chapter/);
  assert.match(await prepared.archive.createUrl("/OPS/image.png"), /books\.example/);
  assert.equal(cachedReads, 1);
  book.destroy();
});

for (const url of [source, "https://books.example/legacy.epub"]) {
  test(`whole-file loader persists legacy bytes for ${url}`, async (t) => {
    const bytes = new Uint8Array([1, 2, 3]).buffer;
    let cached: ArrayBuffer | null = null;
    let loads = 0;
    let saves = 0;
    t.mock.method(globalThis, "fetch", async (input: RequestInfo | URL) =>
      String(input).includes("/entries/") ? new Response("", { status: 404 }) : new Response(bytes));
    const prepared = await prepareEpubRead(url, new AbortController().signal, async () => cached,
      (input, signal) => {
        loads += 1;
        assert.equal(input, url);
        return revalidatedCompanion(input, async () => cached, async (data) => {
          saves += 1;
          cached = data;
        }, signal);
      });
    assert.deepEqual(prepared.data, bytes);
    assert.deepEqual(cached, bytes);
    assert.equal(loads, 1);
    assert.equal(saves, 1);
  });
}

test("successful streaming reads no cached or whole-file bytes through first chapter", { timeout: 3000 }, async (t) => {
  const { files } = await cachedEpubFixture(t);
  const fetch = t.mock.method(globalThis, "fetch", async (url: RequestInfo | URL) => {
    const path = decodeURIComponent(new URL(String(url)).pathname.split("/entries/")[1]);
    assert.notEqual(path, "OPS/image.png");
    assert.ok(files[path], path);
    return new Response(files[path]);
  });
  const prepared = await prepareEpubRead(source, new AbortController().signal,
    async () => { assert.fail("Cache must stay lazy"); },
    async () => { assert.fail("Whole-file loader must stay lazy"); });
  assert.ok(prepared.archive);
  const book = new EpubBook(prepared.archive);
  await book.opened;
  await book.loaded.navigation;
  const output = await book.section(0)!.render(book.load.bind(book));
  assert.ok(output.includes(epubEntryUrl(source, "/OPS/image.png").replaceAll("&", "&amp;")));
  assert.equal(fetch.mock.callCount(), 5);
  book.destroy();
});

test("book opens without cached rescue when an optional stylesheet returns HTTP 404", { timeout: 3000 }, async (t) => {
  const { files, bytes } = await cachedEpubFixture(t);
  let cachedReads = 0;
  let stylesheetReads = 0;
  t.mock.method(globalThis, "fetch", async (url: RequestInfo | URL) => {
    const path = decodeURIComponent(new URL(String(url)).pathname.split("/entries/")[1]);
    if (path === "OPS/style.css") {
      stylesheetReads += 1;
      return new Response("", { status: 404 });
    }
    assert.ok(files[path], path);
    return new Response(files[path]);
  });
  const prepared = await prepareEpubRead(source, new AbortController().signal, async () => {
    cachedReads += 1;
    return bytes;
  });
  assert.ok(prepared.archive);
  const book = new EpubBook(prepared.archive);
  t.after(() => book.destroy());
  await book.opened;
  const output = await book.section(0)!.render(book.load.bind(book));
  assert.match(output, /Cached first chapter/);
  assert.equal(book.resources.replacementUrls[book.resources.urls.indexOf("style.css")], undefined);
  assert.equal(stylesheetReads, 1);
  assert.equal(cachedReads, 0);
});

for (const status of [401, 403, 404, 500]) {
  test(`post-probe HTTP ${status} never rescues cached bytes`, { timeout: 3000 }, async (t) => {
    const { files } = await cachedEpubFixture(t);
    const fetch = t.mock.method(globalThis, "fetch", async () => new Response(files["META-INF/container.xml"]));
    const prepared = await prepareEpubRead(source, new AbortController().signal,
      async () => { assert.fail("HTTP errors must not read the cache"); });
    assert.ok(prepared.archive);
    fetch.mock.mockImplementation(async () => new Response("", { status }));
    for (const path of ["/OPS/content.opf", "/OPS/nav.xhtml", "/OPS/chapter.xhtml"]) {
      await assert.rejects(prepared.archive.getText(path), new RegExp(String(status)));
    }
    prepared.archive.destroy();
  });
}

for (const action of ["abort", "destroy", "missing", "unreadable", "corrupt"]) {
  test(`post-probe recovery handles ${action} during cache loading`, { timeout: 3000 }, async (t) => {
    const { files, bytes } = await cachedEpubFixture(t);
    const controller = new AbortController();
    const fetch = t.mock.method(globalThis, "fetch", async () => new Response(files["META-INF/container.xml"]));
    let release!: () => void;
    const blocked = new Promise<void>((resolve) => { release = resolve; });
    let started!: () => void;
    const reading = new Promise<void>((resolve) => { started = resolve; });
    const prepared = await prepareEpubRead(source, controller.signal, async () => {
      started();
      await blocked;
      if (action === "unreadable") throw new Error("Cache unavailable");
      return action === "missing" ? null : action === "corrupt" ? new ArrayBuffer(1) : bytes;
    });
    assert.ok(prepared.archive);
    fetch.mock.mockImplementation(async () => { throw new TypeError("Offline"); });
    const request = prepared.archive.getText("/OPS/content.opf");
    await reading;
    if (action === "abort") controller.abort();
    if (action === "destroy") prepared.archive.destroy();
    release();
    await assert.rejects(request, action === "abort" || action === "destroy"
      ? { name: "AbortError" } : action === "corrupt" ? /zip/i : /Offline/);
    prepared.archive.destroy();
  });
}

test("preparation attempts a failing archive member only once across manifest aliases", async (t) => {
  const archive = streamingArchive(source, new AbortController().signal, "container");
  const calls = t.mock.method(archive, "createUrl", async () => { throw new Error("missing"); });
  const resources = new EpubResources(Object.fromEntries(["a.jpg", "%61.jpg"].map(href => [
    href, { id: href, href, resolvedPath: "/OPS/" + href, mediaType: "image/jpeg", properties: [] }
  ])), archive);
  await resources.prepare();
  assert.equal(calls.mock.callCount(), 1);
  archive.destroy();
});

test("undeclared local chapter images use the archive without rewriting external images", async (t) => {
  await cachedEpubFixture(t);
  const archive = streamingArchive(source, new AbortController().signal, "container");
  const calls = t.mock.method(archive, "createUrl");
  const resources = new EpubResources({}, archive);
  const html = '<div><img src="../picture.gif"/><img src="../picture.gif"/><img src="https://example.org/picture.gif"/></div>';
  const output = await resources.substitute(html, "/OPS/Text/chapter.xhtml");
  assert.equal(calls.mock.callCount(), 1);
  assert.equal(output.split(epubEntryUrl(source, "/OPS/picture.gif")).length, 3);
  assert.ok(output.includes("https://example.org/picture.gif"));
  resources.destroy();
  archive.destroy();
});

test("auxiliary sections keep their indices and NCX fallback uses its own directory", async (t) => {
  await cachedEpubFixture(t);
  const archive = streamingArchive(source, new AbortController().signal, "");
  const ids = ["intro", "first", "notes", "last"];
  archive.getText = async path => {
    if (path.endsWith("container.xml")) return '<container><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>';
    if (path.endsWith("book.opf")) return `<package><manifest>
      <item id="nav" href="nav/toc.xhtml" properties="nav" media-type="application/xhtml+xml"/>
      <item id="ncx" href="legacy/toc.ncx" media-type="application/x-dtbncx+xml"/>
      ${ids.map(id => `<item id="${id}" href="${id}.xhtml" media-type="application/xhtml+xml"/>`).join("")}
      </manifest><spine toc="ncx"><itemref idref="intro" linear="no"/><itemref idref="first"/>
      <itemref idref="notes" linear="no"/><itemref idref="last"/></spine></package>`;
    if (path.endsWith(".ncx")) return '<ncx><navMap><navPoint id="a"><navLabel><text>First</text></navLabel><content src="../first.xhtml"/></navPoint></navMap></ncx>';
    return "<html><body>Chapter</body></html>";
  };
  const book = new EpubBook(archive);
  await book.opened;
  assert.equal((await book.loaded.navigation).toc[0].label, "First");
  assert.equal(book.navigationPath, "legacy/toc.ncx");
  assert.equal(book.section()?.index, 1);
  assert.equal(book.spine.adjacent(1, 1)?.index, 3);
  assert.equal(book.spine.adjacent(3, -1)?.index, 1);
  assert.equal(book.section("epubcfi(/6/6[notes]!/4)")?.index, 2);
  const notes = book.section("notes.xhtml")!;
  assert.match(await notes.render(), /Chapter/);
  assert.equal(notes.document, undefined);
  assert.equal("output" in notes, false);
  book.destroy();
});

test("offline asset exhaustion is reported instead of silently dropping pages", async () => {
  const { EpubAssetLimitError } = await import("../src/epub/zip.ts");
  const archive = streamingArchive(source, new AbortController().signal, "container");
  archive.createUrl = async () => { throw new EpubAssetLimitError(); };
  const resources = new EpubResources({
    page: { id: "page", href: "page.jpg", resolvedPath: "/page.jpg", mediaType: "image/jpeg", properties: [] }
  }, archive);
  await assert.rejects(resources.prepare(), /128 MiB offline asset limit/);
  archive.destroy();
});

test("an oversized cached archive reports the limit during lazy asset recovery", async (t) => {
  const { bytes } = await cachedEpubFixture(t);
  const data = Buffer.from(bytes);
  const central = data.indexOf(Buffer.from([0x50, 0x4b, 1, 2]));
  data.writeUInt32LE(257 * 1024 * 1024, central + 20);
  data.writeUInt32LE(257 * 1024 * 1024, central + 24);
  let offline = false;
  t.mock.method(globalThis, "fetch", async () => {
    if (offline) throw new TypeError("offline");
    return new Response("container");
  });
  const prepared = await prepareEpubRead(source, new AbortController().signal, async () => bytes);
  assert.ok(prepared.archive);
  offline = true;
  await assert.rejects(prepared.archive.recoverAssets(), /256 MiB unpacked archive size limit/);
  prepared.archive.destroy();
});

test("stored chapters are reused only for the archive the server just confirmed", async (t) => {
  let now = 0;
  t.mock.method(performance, "now", () => now);
  let current = "a1-b1";
  const stored = new Map<string, string>();
  const asked: string[] = [];
  // A browser cache in miniature: force-cache answers from storage, anything else asks the server.
  t.mock.method(globalThis, "fetch", async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    let archive = stored.get(url);
    if (init?.cache !== "force-cache" || archive === undefined) {
      asked.push(`${url.slice(url.lastIndexOf("/") + 1)} ${init?.cache ?? "default"}`);
      stored.set(url, archive = current);
    }
    return new Response(`from ${archive}`, { headers: { ETag: `W/"${archive}-c-d"` } });
  });
  const open = async () => (await prepareStreamingEpub("https://host/api/books/b/companions/c", new AbortController().signal))!;

  let archive = await open();
  assert.equal(await archive.getText("/one.xhtml"), "from a1-b1");
  assert.deepEqual(asked.splice(0), ["container.xml no-cache", "one.xhtml force-cache"]);
  archive = await open();
  assert.equal(await archive.getText("/one.xhtml"), "from a1-b1");
  assert.deepEqual(asked.splice(0), ["container.xml no-cache"], "nothing changed: one question for the whole book");

  current = "a1-b2";
  archive = await open();
  assert.equal(await archive.getText("/one.xhtml"), "from a1-b2");
  assert.deepEqual(asked.splice(0), ["container.xml no-cache", "one.xhtml no-cache"]);

  now += ARCHIVE_TRUST_MS;
  current = "a1-b3";
  assert.equal(await archive.getText("/one.xhtml"), "from a1-b3");
  assert.deepEqual(asked.splice(0), ["one.xhtml default"], "a reader left open asks as before");
});

test("without a recognizable archive tag every chapter is checked as before", async (t) => {
  for (const etag of [null, '"5d41402abc4b2a76b9719d911017c592"', '"a-b-c"']) {
    const modes: (RequestCache | undefined)[] = [];
    t.mock.method(globalThis, "fetch", async (_input: RequestInfo | URL, init?: RequestInit) => {
      modes.push(init?.cache);
      return new Response("text", { headers: etag ? { ETag: etag } : {} });
    });
    const archive = await prepareStreamingEpub("https://host/api/books/b/companions/c", new AbortController().signal);
    await archive!.getText("/one.xhtml");
    assert.deepEqual(modes, ["no-cache", undefined]);
  }
});
