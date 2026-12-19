import assert from "node:assert/strict";
import test from "node:test";
import { createRequire } from "node:module";
import { compareCfi, cfiSpineIndex, EpubCFI, parseCfi } from "../src/epub/cfi.ts";
import { parseContainerXml, parseNavDocument, parseNcxDocument, parseOpfPackage, relativePosix, resolvePosix } from "../src/epub/package.ts";
import { ZipReader } from "../src/epub/zip.ts";

test("ZipReader unpacks both stored and deflated entries and rejects path traversal", async () => {
  const require = createRequire(import.meta.url);
  const JSZip = require("jszip");
  const zip = new JSZip();
  zip.file("mimetype", "application/epub+zip", { compression: "STORE" });
  zip.file("OPS/chapter 1.xhtml", "<p>Hello world from deflated chapter!</p>", { compression: "DEFLATE" });
  zip.file("../escape.txt", "nope");
  const buffer: ArrayBuffer = await zip.generateAsync({ type: "arraybuffer" });

  const reader = ZipReader.open(buffer);
  assert.equal(await reader.getText("mimetype"), "application/epub+zip");
  assert.equal(await reader.getText("/OPS/chapter%201.xhtml"), "<p>Hello world from deflated chapter!</p>");
  assert.equal(reader.has("../escape.txt"), false);
  await assert.rejects(reader.getText("../escape.txt"), /not found/i);
  reader.destroy();
});

test("EpubCFI parses, compares, and extracts spine indices compatibly", () => {
  const a = "epubcfi(/6/2[c1]!/4/2/1:0)";
  const b = "epubcfi(/6/2[c1]!/4/2/1:15)";
  const c = "epubcfi(/6/4[c2]!/4/2)";
  const range = "epubcfi(/6/2[c1]!/4/4,/1:4,/1:20)";

  assert.equal(cfiSpineIndex(a), 0);
  assert.equal(cfiSpineIndex(c), 1);
  assert.equal(compareCfi(a, b), -1);
  assert.equal(compareCfi(b, a), 1);
  assert.equal(compareCfi(b, b), 0);
  assert.equal(compareCfi(b, c), -1);
  assert.equal(new EpubCFI().compare(a, range), -1);
  assert.equal(parseCfi(range).start?.offset, 4);
  assert.equal(parseCfi(range).end?.offset, 20);
});

test("package helpers resolve POSIX paths and parse container, OPF, EPUB3 nav, and EPUB2 NCX", (t) => {
  const require = createRequire(import.meta.url);
  const { DOMParser } = require("@xmldom/xmldom");
  const prev = Object.getOwnPropertyDescriptor(globalThis, "DOMParser");
  Object.defineProperty(globalThis, "DOMParser", { value: DOMParser, configurable: true });
  t.after(() => {
    if (prev) Object.defineProperty(globalThis, "DOMParser", prev);
    else Reflect.deleteProperty(globalThis, "DOMParser");
  });

  assert.equal(resolvePosix("OPS/nav", "../Text/ch1.xhtml"), "/OPS/Text/ch1.xhtml");
  assert.equal(relativePosix("OPS", "/OPS/Text/ch1.xhtml"), "Text/ch1.xhtml");

  const opfPath = parseContainerXml(
    '<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OPS/package.opf"/></rootfiles></container>'
  );
  assert.equal(opfPath, "/OPS/package.opf");

  const pkg = parseOpfPackage(
    `<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
      <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Demo</dc:title></metadata>
      <manifest>
        <item id="nav" href="nav/toc.xhtml" media-type="application/xhtml+xml" properties="nav"/>
        <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
        <item id="c1" href="text/c1.xhtml" media-type="application/xhtml+xml"/>
      </manifest>
      <spine toc="ncx"><itemref idref="c1"/></spine>
    </package>`,
    opfPath
  );
  assert.equal(pkg.title, "Demo");
  assert.equal(pkg.navPath, "nav/toc.xhtml");
  assert.equal(pkg.ncxPath, "toc.ncx");
  assert.equal(pkg.spine.length, 1);
  assert.equal(pkg.spine[0].cfiBase, "/6/2[c1]");
  assert.equal(pkg.spine[0].url, "/OPS/text/c1.xhtml");

  const navToc = parseNavDocument(
    `<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>
      <nav epub:type="toc"><ol><li><a href="../text/c1.xhtml">Ch 1</a><ol><li><a href="../text/c1.xhtml#s1">Sec 1</a></li></ol></li></ol></nav>
    </body></html>`
  );
  assert.equal(navToc[0].label, "Ch 1");
  assert.equal(navToc[0].subitems?.[0].href, "../text/c1.xhtml#s1");

  const ncxToc = parseNcxDocument(
    `<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/"><navMap><navPoint id="p1"><navLabel><text>Part One</text></navLabel><content src="text/c1.xhtml"/></navPoint></navMap></ncx>`
  );
  assert.equal(ncxToc[0].label, "Part One");
  assert.equal(ncxToc[0].href, "text/c1.xhtml");
});

test("ZIP sizes are checked before retaining blobs and concurrent requests share one URL", async () => {
  const JSZip = createRequire(import.meta.url)("jszip");
  for (const compression of ["STORE", "DEFLATE"]) {
    const zip = new JSZip();
    zip.file("image.png", "abcdef", { compression });
    const data: Buffer = await zip.generateAsync({ type: "nodebuffer" });
    const central = data.indexOf(Buffer.from([0x50, 0x4b, 1, 2]));
    const reader = ZipReader.open(data);
    const urls = await Promise.all([reader.createUrl("image.png"), reader.createUrl("/image.png")]);
    assert.equal(urls[0], urls[1]);
    reader.destroy();
    await assert.rejects(fetch(urls[0]));
    const closing = ZipReader.open(data);
    const pending = closing.createUrl("image.png");
    closing.destroy();
    await assert.rejects(pending, { name: "AbortError" });
    data.writeUInt32LE(5, central + 24);
    await assert.rejects(async () => ZipReader.open(data).getBytes("image.png"), /size/);
    data.writeUInt32LE(7, central + 24);
    await assert.rejects(async () => ZipReader.open(data).getBytes("image.png"), /size/);
    data.writeUInt32LE(300 * 1024 * 1024, central + 24);
    assert.throws(() => ZipReader.open(data), /size/);
  }
});

test("CFI assertions retain escaped brackets and commas", () => {
  const cfi = parseCfi("epubcfi(/6/2[c^]1]!/4/2[a^]^,b]/1:8)");
  assert.equal(cfi.baseSteps[1].id, "c]1");
  assert.equal(cfi.path.steps[1].id, "a],b");
  assert.equal(cfi.path.offset, 8);
});

test("older WebViews inflate ZIP entries without exceeding the declared length", async (t) => {
  const JSZip = createRequire(import.meta.url)("jszip");
  const zip = new JSZip();
  const contents = "A compressed chapter. ".repeat(9000);
  zip.file("chapter.xhtml", contents, { compression: "DEFLATE" });
  const buffer: Buffer = await zip.generateAsync({ type: "nodebuffer" });
  const central = buffer.indexOf(Buffer.from([0x50, 0x4b, 1, 2]));
  const original = Object.getOwnPropertyDescriptor(globalThis, "DecompressionStream")!;
  t.after(() => { Object.defineProperty(globalThis, "DecompressionStream", original); });
  for (const value of [undefined, class { constructor() { throw new TypeError("Unsupported format"); } }]) {
    Object.defineProperty(globalThis, "DecompressionStream", { value, configurable: true });
    const data = Buffer.from(buffer);
    assert.equal(await ZipReader.open(data).getText("chapter.xhtml"), contents);
    data.writeUInt32LE(32, central + 24);
    await assert.rejects(ZipReader.open(data).getText("chapter.xhtml"), /size limit/);
  }
});

test("a single oversized comic page reports the offline limit before decompression", async () => {
  const JSZip = createRequire(import.meta.url)("jszip");
  const zip = new JSZip();
  zip.file("page.png", "tiny", { compression: "DEFLATE" });
  const data: Buffer = await zip.generateAsync({ type: "nodebuffer" });
  const central = data.indexOf(Buffer.from([0x50, 0x4b, 1, 2]));
  data.writeUInt32LE(65 * 1024 * 1024, central + 24);
  const { EpubAssetLimitError } = await import("../src/epub/zip.ts");
  await assert.rejects(ZipReader.open(data).createUrl("page.png"), EpubAssetLimitError);
});
