// Browser fixture: npm run dev -w @operalibre/web, then /test/reader-catch-up.html.
// Uses the production reader and a generated EPUB; no server or personal library.
import React, { useState } from "react";
import { createRoot } from "react-dom/client";
import { useNativeTabs } from "../src/useNativeTabs";
import JSZip from "jszip";
import { EpubReadalong } from "../src/EpubReadalong";
import "../src/styles.css";

const params = new URLSearchParams(location.search);
// ?tracker=<origin> makes chapter 1 reference that host every way a page can,
// beside an image and stylesheet the book carries itself.
const tracker = params.get("tracker");
const streaming = params.has("streaming");
const nestedToc = params.has("nested-toc");
const navPath = nestedToc ? "navigation/contents.xhtml" : "nav.xhtml";
const trackedHead = tracker ? `<link rel="preconnect" href="${tracker}"/><link rel="prefetch" href="${tracker}/prefetch"/><link rel="stylesheet preconnect" href="${tracker}"/><link rel="Stylesheet DNS-Prefetch" href="${tracker}"/><meta http-equiv="refresh" content="0;url=${tracker}/refresh"/><link rel="stylesheet" href="${tracker}/sheet.css"/><link rel="stylesheet" href="own.css"/><style>@import url("${tracker}/import.css"); @font-face { font-family: tracked; src: url("${tracker}/font.woff2"); } body { background-image: url("${tracker}/background.png"); } p { font-family: tracked; }</style>` : "";
const trackerMarkup = params.get("trackerMarkup") ?? "standard";
const trackedFrames = tracker ? ({
  standard: `<iframe src="${tracker}/frame"/>`,
  "mixed-case": `<IFRAME SRC="${tracker}/uppercase-frame">Frame fallback</IFRAME><iframe SrC="${tracker.replace(/^http:/, "")}/relative-frame">Frame fallback</iframe><iframe SRCDOC="&lt;iframe src='${tracker}/nested-frame'&gt;&lt;/iframe&gt;">Frame fallback</iframe><iframe xmlns="urn:custom" src="${tracker}/namespaced-frame">Frame fallback</iframe><frameset><FRAME SRC="${tracker}/legacy-frame"/></frameset>`,
  cdata: `<div><![CDATA[><iframe src="${tracker}/cdata">Frame fallback</iframe>]]></div>`,
  comment: `<div><!--><iframe src="${tracker}/comment">Frame fallback</iframe>--></div>`,
  "processing-instruction": `<div><?frame ><iframe src="${tracker}/processing-instruction">Frame fallback</iframe>?></div>`
} as Record<string, string>)[trackerMarkup] ?? "" : "";
const trackedLinks = tracker && trackerMarkup === "mixed-case"
  ? `<LINK REL="prerender" href="${tracker}/prerender"/><LINK REL="preconnect" href="${tracker}"/><link REL="preconnect" rel="stylesheet" href="${tracker}/mixed-sheet.css"/>` : "";
const trackedBody = tracker ? `<img id="own" src="own.png" alt=""/><img src="${tracker}/img.png" srcset="${tracker}/srcset.png 2x" alt=""/><svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><image width="10" height="10" href="${tracker}/svg.png"/><image width="10" height="10" xlink:href="${tracker}/svg-xlink.png"/></svg><video src="${tracker}/video.mp4" poster="${tracker}/poster.png"></video><audio src="${tracker}/audio.mp3"></audio><object data="${tracker}/object"></object><embed src="${tracker}/embed"/><p style="background: url('${tracker}/inline-style.png')">Tracked paragraph.</p>` : "";
// ?glossary=<markup> prints a glossary after the last chapter, or at the end of
// the first with ?shared-file; ?late-name has its second paragraph name someone in it.
// ?one-file points every chapter in the contents at the first file.
// ?chapter-notes gives the book notes that explain some of its words.
const glossaryEntries = [
  ["NARRATOR (or reader)", "One who carries a story aloud."], ["TIDE-WALKER", "A keeper of the shallows."], ["RIVER", "The long water. It hides the Tide-Walker."],
  ["ELDER BENCH", "Where disputes are heard."], ["OAR", "A measure of time on the water."]
];
const glossaryMarkup = params.get("glossary") ?? "";
const glossary = ({
  paragraphs: glossaryEntries.map(([term, meaning]) => `<p><b>${term}:</b> ${meaning}</p>`).join(""),
  capitals: `<p>Many words here are the author’s own. A reader may want some of them explained: here they are.</p>${glossaryEntries.map(([term, meaning]) => `<p>${term}: ${meaning}</p>`).join("")}`,
  table: `<table>${glossaryEntries.map(([term, meaning]) => `<tr><td>${term}</td><td>${meaning}</td></tr>`).join("")}</table>`,
  layout: `<table><tr><td></td><td>${glossaryEntries.map(([term, meaning]) => `<p><b>${term}</b> <small>${meaning}</small></p>`).join("")}</td></tr></table>`,
  headings: glossaryEntries.map(([term, meaning]) => `<h4>${term}</h4><p>${meaning}</p>`).join(""),
  unlisted: `<dl>${glossaryEntries.map(([term, meaning]) => `<dt>${term}</dt><dd>${meaning}</dd>`).join("")}</dl>`
} as Record<string, string>)[glossaryMarkup];
const sharedFile = params.has("shared-file");
const glossaryFile = glossary && !sharedFile;
const chapterNotes = [1, 2, 3].map(n => ({
  index: n - 1, title: `Chapter ${n}`, startSeconds: (n - 1) * 1000, endSeconds: n * 1000, source: "ebook" as const, charactersOfText: 100,
  dictionary: n === 1 ? [
    { name: "Narrator", person: false, intro: "From the notes.", known: "From the notes." },
    { name: "River", person: false, known: "The river, known.", intro: "the slow water the whole valley lives by, crossed only at the ford below the mill and never after dark, when the ferry bell has been put away and the bank belongs to the herons." }
  ] : n === 3 ? [{ name: "Passage", person: false, intro: "gives the ending away.", known: "gives the ending away." }] : []
}));
const zip = new JSZip();
zip.file("mimetype", "application/epub+zip");
zip.file("META-INF/container.xml", '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>');
zip.file("book.opf", `<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">catch-up-fixture</dc:identifier><dc:title>Catch-up fixture</dc:title><dc:language>en</dc:language></metadata><manifest><item id="nav" href="${navPath}" media-type="application/xhtml+xml" properties="nav"/>${[1, 2, 3].map(n => `<item id="c${n}" href="c${n}.xhtml" media-type="application/xhtml+xml"/>`).join("")}${glossaryFile ? '<item id="gloss" href="gloss.xhtml" media-type="application/xhtml+xml"/>' : ""}${tracker ? '<item id="own-png" href="own.png" media-type="image/png"/><item id="own-css" href="own.css" media-type="text/css"/>' : ""}</manifest><spine>${[1, 2, 3].map(n => `<itemref idref="c${n}"/>`).join("")}${glossaryFile ? '<itemref idref="gloss"/>' : ""}</spine></package>`);
zip.file(navPath, `<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><ol>${[1, 2, 3].map(n => `<li><a href="${nestedToc ? "../" : ""}c${params.has("one-file") ? 1 : n}.xhtml#start">Chapter ${n}</a></li>${sharedFile && n === 1 ? '<li><a href="c1.xhtml#gloss">Glossary</a></li>' : ""}`).join("")}${glossaryFile && glossaryMarkup !== "unlisted" ? '<li><a href="gloss.xhtml">Terminology of the River</a></li>' : ""}</ol></nav></body></html>`);
if (tracker || streaming) {
  zip.file("own.png", "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==", { base64: true });
  zip.file("own.css", "h1 { text-decoration: underline; }");
}
for (const n of [1, 2, 3]) zip.file(`c${n}.xhtml`, `<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Chapter ${n}</title>${n === 1 ? trackedHead + trackedLinks : ""}</head><body><h1 id="start">Chapter ${n}</h1>${n === 1 && streaming ? '<img src="own.png" id="own"/>' : n === 1 ? trackedBody + trackedFrames : ""}${Array.from({ length: params.has("long-chapters") ? 180 : 30 }, (_, i) => `${params.has("link") && n === 1 && i === 3 ? '<p><a href="c2.xhtml#start">Onward to the second chapter.</a> <a href="https://example.invalid/">Elsewhere entirely.</a></p>' : ""}<p>Chapter ${n}, paragraph ${i + 1}. The reader keeps this page while the narrator continues along the river. Returning to an earlier passage should always be possible.${n === 1 && i === 1 && params.has("late-name") ? " The Tide-Walker waits." : ""}</p>`).join("")}${sharedFile && n === 1 ? `<h1 id="gloss">Glossary</h1>${glossary}` : ""}</body></html>`);
if (glossaryFile) zip.file("gloss.xhtml", `<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Glossary</title></head><body><h1>Glossary</h1>${glossary}</body></html>`);
const bytes = await zip.generateAsync({ type: "arraybuffer" });

const narration = params.has("narration");
const immersive = params.has("immersive");
// The narrated chapter; the default is ahead of the reading place, which
// offers the catch-up row.
const listening = Number(params.get("listening") ?? 2);
if (immersive) document.documentElement.classList.add("native-app");
const fragments = [
  { startSeconds: 0, endSeconds: 10, href: "c1.xhtml", text: "Chapter 1, paragraph 1." },
  { startSeconds: 10, endSeconds: 20, href: "c1.xhtml", text: "This sentence is absent from the EPUB." },
  { startSeconds: 20, endSeconds: 30, href: "c1.xhtml", text: "Chapter 1, paragraph 2." },
  { startSeconds: 30, endSeconds: 40, href: "c2.xhtml", text: "This chapter also lacks the narrated sentence." },
  { startSeconds: 40, endSeconds: 50, href: "c2.xhtml", text: "Chapter 2, paragraph 1." },
  { startSeconds: 50, endSeconds: 60, href: "c1.xhtml", text: "Chapter 1, paragraph 25." }
];

function Fixture() {
  const tabs = params.has("tabs");
  // null keeps the reader unmounted while the initial tab bar is settling.
  const [open, setOpen] = useState<boolean | null>(tabs ? null : true);
  const bar = useNativeTabs({ tabs: [], selected: "reading", visible: !open, appearance: "system" }, () => {});
  const [chapter, setChapter] = useState(listening);
  const [position, setPosition] = useState(0);
  const [playing, setPlaying] = useState(tabs);
  return <>
    <button onClick={() => setOpen(!open)}>{open ? "Close ebook" : "Open ebook"}</button>
    <button onClick={() => setChapter(chapter === 2 ? 3 : 2)}>Advance audio ({chapter})</button>
    {narration && <label>Narration position<input type="number" value={position} onChange={event => setPosition(Number(event.target.value))} /></label>}
    {(tabs ? open !== null && bar.ready && !bar.shown : open) && <EpubReadalong bookId="fixture" storageScope="catch-up-fixture" title="Catch-up fixture"
      author="A. Fixture" syncHighlights={params.has("sync-highlights")}
      loadChapterNotes={params.has("chapter-notes") ? async () => chapterNotes : undefined} heardSeconds={position}
      immersive={immersive} onClose={() => setOpen(false)} positionLabel={`${position}s`}
      chapterTitle={params.has("narrated-title") ? `Chapter ${chapter}` : undefined}
      playback={immersive ? {
        playing, speed: 1, sleepRemaining: 0, sleepAtChapterEnd: false,
        onToggle: () => setPlaying(value => !value),
        onSkip: delta => setPosition(value => Math.max(0, value + delta)),
        onOpen: () => {}
      } : null}
      url="/fixture.epub"
      loadSource={async () => streaming ? new URL("/api/books/fixture/companions/ebook", location.href).href : bytes.slice(0)}
      loadCachedSource={streaming && !params.has("nocache") ? async () => bytes.slice(0) : undefined}
      listeningChapter={`Chapter ${chapter}`}
      syncFragments={narration ? fragments : null} positionSeconds={position} onSeekTo={setPosition}
      pageTurnAnimation={params.has("page-turn")} />}
  </>;
}
createRoot(document.getElementById("root")!).render(<React.StrictMode><Fixture /></React.StrictMode>);
