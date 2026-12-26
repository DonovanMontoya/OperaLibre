import type { EpubBook, EpubContents as Contents, EpubSection as Section } from "./epub/index.ts";
import { normalizeReadalongText, normalizeSyncNeedle, parseReadalongLabel, readalongMatchScore, LABEL_MATCH_THRESHOLD } from "./readalong.ts";
import type { Chapter, SyncFragment } from "./types";

export type IllustrationGap = {
  startSeconds: number;
  endSeconds: number;
  href: string;
  cfi?: string;
  heading?: boolean;
  divider?: boolean;
};

/** Image-only pages can report the preceding text's CFI as both page bounds. */
export function imageCfiOnPage(contentsList: Contents[], cfi: string, viewport: Pick<DOMRect, "left" | "right" | "top" | "bottom">) {
  for (const contents of contentsList) {
    if (!cfi.startsWith(`epubcfi(${contents.cfiBase}!`)) continue;
    try {
      const node = contents.range(cfi).startContainer;
      if (node.nodeType !== 1 || !/^(img|svg|image)$/i.test((node as Element).localName)) continue;
      const frame = contents.document.defaultView?.frameElement;
      if (!frame) continue;
      const image = (node as Element).getBoundingClientRect();
      const offset = frame.getBoundingClientRect();
      if (image.width > 0 && image.height > 0
        && image.left + offset.left < viewport.right && image.right + offset.left > viewport.left
        && image.top + offset.top < viewport.bottom && image.bottom + offset.top > viewport.top) return true;
    } catch {
      // A previous section or a page being replaced cannot acknowledge a turn.
    }
  }
  return false;
}

/** A long interval may contain narration of text printed only in a picture. */
function illustrationGapCandidates(fragments: SyncFragment[]) {
  const candidates: Array<{ before: SyncFragment; after: SyncFragment }> = [];
  for (let index = 0; index + 1 < fragments.length; index += 1) {
    const before = fragments[index];
    const after = fragments[index + 1];
    // Inline pictures are confirmed between the exact mapped snippets below;
    // their spoken descriptions can be much shorter than a separate page.
    const minimum = before.href === after.href ? 3 : 15;
    if (after.startSeconds - before.endSeconds >= minimum) {
      candidates.push({ before, after });
    }
  }
  return candidates;
}

function imageOnlyBody(body: HTMLElement | null | undefined) {
  return !!body?.querySelector("img, svg, image") && (body.textContent?.trim().length ?? 0) <= 40;
}

/** The first visible content is a picture containing the chapter heading. */
function leadingImage(body: HTMLElement | null | undefined) {
  if (!body) return false;
  const firstContent = (node: Node): "image" | "text" | null => {
    if (node.nodeType === 3) return node.textContent?.trim() ? "text" : null;
    if (node.nodeType !== 1) return null;
    const element = node as Element;
    if (/^(img|svg|image)$/i.test(element.localName)) return "image";
    for (const child of Array.from(node.childNodes ?? [])) {
      const content = firstContent(child);
      if (content) return content;
    }
    return null;
  };
  return firstContent(body) === "image";
}

/** Locate an image between the two mapped snippets in the same EPUB section. */
function imageBetweenSnippets(body: HTMLElement, before: string, after?: string, options: { unique?: boolean; endsDocument?: boolean; sequence?: { index: number; count: number } } = {}): Element | null {
  const images: Array<{ element: Element; offset: number }> = [];
  let normalized = "";
  const visit = (node: Node) => {
    if (node.nodeType === 3) {
      for (const ch of node.textContent ?? "") {
        if (ch === "\u00ad") continue;
        if (/\s/.test(ch)) {
          if (normalized && !normalized.endsWith(" ")) normalized += " ";
        } else {
          normalized += ch.toLowerCase();
        }
      }
      return;
    }
    if (node.nodeType !== 1) return;
    const element = node as Element;
    if (/^(img|svg|image)$/i.test(element.localName)) {
      images.push({ element, offset: normalized.length });
      return;
    }
    for (const child of Array.from(node.childNodes)) visit(child);
  };
  visit(body);
  const beforeNeedle = normalizeSyncNeedle(before);
  const afterNeedle = after === undefined ? "" : normalizeSyncNeedle(after);
  if (!beforeNeedle || (after !== undefined && !afterNeedle)) return null;
  const afterAt = after === undefined ? normalized.length : normalized.indexOf(afterNeedle);
  const beforeAt = normalized.lastIndexOf(beforeNeedle, afterAt);
  if (afterAt < 0 || beforeAt < 0) return null;
  if (after === undefined && normalized.slice(beforeAt + beforeNeedle.length).trim()) return null;
  if (options.endsDocument && normalized.slice(afterAt + afterNeedle.length).trim()) return null;
  const candidates = images.filter(({ offset }) => offset >= beforeAt + beforeNeedle.length && offset <= afterAt);
  if (options.sequence) {
    return candidates.length === options.sequence.count ? candidates[options.sequence.index]?.element ?? null : null;
  }
  // Several trailing figures need separate evidence for their order/timing.
  if ((after === undefined || options.unique) && candidates.length !== 1) return null;
  return candidates[0]?.element ?? null;
}

/** A/B audio parts continue one printed chapter rather than repeat its title. */
function continuesChapter(before: Chapter | undefined, after: Chapter | undefined) {
  if (!before || !after) return false;
  const left = parseReadalongLabel(before.title), right = parseReadalongLabel(after.title);
  return left.number !== null && left.number === right.number && left.series === right.series
    && /^[a-z]$/.test(left.key) && /^[a-z]$/.test(right.key)
    && right.key.charCodeAt(0) === left.key.charCodeAt(0) + 1;
}

function gapStart(before: SyncFragment, after: SyncFragment, chapterStarts: number[], fallbackDelay = 5) {
  const first = chapterStarts.find((start) => start >= before.endSeconds && start < after.startSeconds);
  return first !== undefined && first - before.endSeconds <= 10 ? first : before.endSeconds + fallbackDelay;
}

function illustratedAudioTitle(title: string) {
  return /\b(sketchbook|annotated map|folio|glyphs? page|illustration|image description)\b/i.test(title);
}

/** Accessible image descriptions can distinguish pictures sharing one page. */
function pictureNamedByChapter(body: HTMLElement | null | undefined, title: string): Element | null {
  const name = normalizeReadalongText(title.replace(/^.*?\b(?:illustration(?: description)?|image description)\s*:\s*/i, ""));
  if (!name) return null;
  const matches = Array.from(body?.querySelectorAll?.("img, svg") ?? []).filter((image) => {
    const label = normalizeReadalongText(image.getAttribute("alt") ?? image.getAttribute("aria-label") ?? "");
    return label === name || label.startsWith(`${name} `);
  });
  return matches.length === 1 ? matches[0] : null;
}

/** Decorations can paginate separately from the image that names the chapter. */
function headingPicture(body: HTMLElement | null | undefined, title: string | undefined) {
  if (!title) return null;
  const target = parseReadalongLabel(title);
  const images = Array.from(body?.querySelectorAll?.("img, svg") ?? []).filter((image) => {
    const label = image.getAttribute("alt") ?? image.getAttribute("aria-label") ?? "";
    return label.length > 0 && readalongMatchScore(target, parseReadalongLabel(label)) >= LABEL_MATCH_THRESHOLD;
  });
  return images.length === 1 ? images[0] : null;
}

function overlayGap(gaps: IllustrationGap[], named: IllustrationGap) {
  return [
    ...gaps.flatMap((gap) => {
      if (gap.endSeconds <= named.startSeconds || gap.startSeconds >= named.endSeconds) return [gap];
      return [
        ...(gap.startSeconds < named.startSeconds ? [{ ...gap, endSeconds: named.startSeconds }] : []),
        ...(gap.endSeconds > named.endSeconds ? [{ ...gap, startSeconds: named.endSeconds }] : [])
      ];
    }),
    named
  ];
}

const PARALLEL_READS = 4;
/** How long each reader waits out a dropped connection, in turn, before the scan carries on without it. */
const OUTAGE_WAITS_MS = [500, 1000, 2000, 4000];
/** Characters of illustrated chapters kept per open book, so a huge one cannot fill a phone's memory. */
const MAX_KEPT_MARKUP = 8 * 1024 * 1024;
/** Errs towards a match (an entity can expand to an image); the parsed document decides. */
const MAY_HOLD_PICTURE = /<(?:[^\s<>/:]+:)?(?:img|svg|image)\b|<!ENTITY/i;

/** Chapters already read from an open book: their markup, or null without a picture. */
type ReadChapters = { chapters: Map<Section, Promise<string | null>>; keptMarkup: number; full: boolean };
const readChapters = new WeakMap<EpubBook, ReadChapters>();

function chaptersReadFrom(book: EpubBook) {
  let read = readChapters.get(book);
  if (!read) readChapters.set(book, read = { chapters: new Map(), keptMarkup: 0, full: false });
  return read;
}

/** Read a chapter once per open book. A failed read is forgotten, so the next caller tries again. */
function readChapter(book: EpubBook, section: Section): Promise<string | null> {
  const read = chaptersReadFrom(book);
  const known = read.chapters.get(section);
  if (known) return known;
  const reading = (async () => {
    try {
      const html = await book.readSectionHtml(section);
      if (!MAY_HOLD_PICTURE.test(html)) return null;
      if (read.keptMarkup + html.length > MAX_KEPT_MARKUP) {
        read.full = true;
        read.chapters.delete(section);
      } else {
        read.keptMarkup += html.length;
      }
      return html;
    } catch (error) {
      read.chapters.delete(section);
      throw error;
    }
  })();
  read.chapters.set(section, reading);
  return reading;
}

function pause(milliseconds: number, signal?: AbortSignal) {
  return new Promise<void>((resolve) => {
    const finish = () => {
      clearTimeout(timer);
      signal?.removeEventListener("abort", finish);
      resolve();
    };
    const timer = setTimeout(finish, milliseconds);
    signal?.addEventListener("abort", finish);
    if (signal?.aborted) finish();
  });
}

/**
 * The chapters findIllustrationGaps is about to inspect, found in one walk over
 * the map. It only decides what to read early: a chapter missing here is read
 * when a pass reaches it. `between` lists the first and last unmapped sections
 * of a pause, which are inspected in order until one is not a picture.
 */
function chaptersToRead(book: EpubBook, fragments: SyncFragment[], sortedChapters: Chapter[]) {
  const hrefs = new Set<string>();
  const between: Array<{ first: number; last: number }> = [];
  let next = 0;
  for (let index = -1; index < fragments.length; index += 1) {
    const before = index < 0 ? undefined : fragments[index];
    const after = index + 1 < fragments.length ? fragments[index + 1] : undefined;
    while (before && next < sortedChapters.length && sortedChapters[next].startSeconds <= before.startSeconds) next += 1;
    const current = next > 0 ? sortedChapters[next - 1] : undefined;
    const following = next < sortedChapters.length ? sortedChapters[next] : undefined;
    const started: Chapter[] = [];
    while (next < sortedChapters.length && (!after || sortedChapters[next].startSeconds < after.startSeconds)) {
      started.push(sortedChapters[next]);
      next += 1;
    }
    // The end of an audio chapter can describe a closing picture.
    const chapterEnds = !after || (following && following.startSeconds <= after.startSeconds);
    const chapterEnd = chapterEnds ? following?.startSeconds ?? current?.endSeconds : null;
    if (before && current && chapterEnd != null && !illustratedAudioTitle(current.title)
      && chapterEnd - before.endSeconds >= 3) hrefs.add(before.href);
    if (!after) continue;
    // The start of one can read a heading picture.
    if (started.length > 0) {
      const marker = started[started.length - 1];
      const wait = after.startSeconds - marker.startSeconds;
      const previous = started[started.length - 2] ?? current;
      if ((before && before.href !== after.href && wait <= 12)
        || (wait <= 20 && !illustratedAudioTitle(marker.title) && !continuesChapter(previous, marker))) hrefs.add(after.href);
    }
    if (!before) continue;
    const silence = after.startSeconds - before.endSeconds;
    if (before.href === after.href) {
      if (silence >= 3) hrefs.add(before.href);
    } else if (silence >= 15 || (silence >= 2 && started.some((chapter) => chapter.startSeconds > before.endSeconds + 1.5))) {
      const first = (book.spine.get(before.href)?.index ?? Infinity) + 1;
      const last = (book.spine.get(after.href)?.index ?? -Infinity) - 1;
      if (first <= last) between.push({ first, last });
    }
  }
  return { hrefs, between };
}

/**
 * Find narrated pictures that have no sync fragments. EPUB spine order gives
 * their page order; audiobook chapter markers give exact turns when present.
 */
export async function findIllustrationGaps(
  book: EpubBook,
  fragments: SyncFragment[],
  audioChapters: Chapter[] = [],
  signal?: AbortSignal
): Promise<IllustrationGap[]> {
  signal?.throwIfAborted();
  // Inspection must not populate or unload the renderer's shared Section cache.
  // Keep at most one privately parsed document between inspections.
  let cached: { section: Section; inspection: Pick<Section, "document" | "cfiFromElement"> } | null = null;
  const inspect = async (section: Section) => {
    signal?.throwIfAborted();
    if (section.document) return section;
    if (cached?.section === section) return cached.inspection;
    cached = null;
    const html = await readChapter(book, section);
    signal?.throwIfAborted();
    // Every pass looks for a picture, so a chapter without one needs no document.
    const inspection = {
      document: html === null ? undefined : book.parseSectionHtml(section, html),
      cfiFromElement: section.cfiFromElement.bind(section)
    };
    cached = { section, inspection };
    return inspection;
  };
  let gaps: IllustrationGap[] = [];
  const sortedChapters = [...audioChapters].sort((a, b) => a.startSeconds - b.startSeconds);
  const chapterStarts = sortedChapters.map((chapter) => chapter.startSeconds);

  // Read ahead a few chapters at a time; the passes below then rarely wait.
  const { hrefs, between } = chaptersToRead(book, fragments, sortedChapters);
  const reads = [
    ...between.map(({ first, last }) => async () => {
      for (let index = first; index <= last; index += 1) {
        const section = book.spine.get(index);
        if (!section || !imageOnlyBody((await inspect(section)).document?.body)) return;
      }
    }),
    ...Array.from(hrefs, (href) => async () => {
      const section = book.spine.get(href);
      if (section && !section.document) await readChapter(book, section);
    })
  ];
  const readAhead = async () => {
    const waits = [...OUTAGE_WAITS_MS];
    while (!signal?.aborted && !chaptersReadFrom(book).full) {
      const read = reads.shift();
      if (!read) return;
      try {
        await read();
      } catch (error) {
        // Fetch reports a network failure as a TypeError. Rushing through an
        // outage would miss the pictures and turn the page while it cannot load.
        const wait = error instanceof TypeError ? waits.shift() : undefined;
        // A pass that needs any other unreadable chapter tries it again.
        if (wait === undefined) continue;
        reads.unshift(read);
        await pause(wait, signal);
      }
    }
  };
  await Promise.all(Array.from({ length: PARALLEL_READS }, readAhead));
  signal?.throwIfAborted();

  for (const { before, after } of illustrationGapCandidates(fragments)) {
    const previousText = book.spine.get(before.href);
    const nextText = book.spine.get(after.href);
    if (!previousText || !nextText) continue;
    // An inline figure is the next content after the preceding sentence;
    // show it as that sentence ends instead of waiting through its narration.
    const startSeconds = gapStart(before, after, chapterStarts, previousText.index === nextText.index ? 0 : 5);
    if (startSeconds >= after.startSeconds) continue;

    if (previousText.index === nextText.index) {
      try {
        const section = book.spine.get(previousText.index);
        if (!section) continue;
        const inspected = await inspect(section);
        const image = inspected.document?.body
          ? imageBetweenSnippets(inspected.document.body, before.text, after.text)
          : null;
        if (image) {
          gaps.push({ startSeconds, endSeconds: after.startSeconds, href: section.href, cfi: inspected.cfiFromElement(image) });
        }
      } catch {
        signal?.throwIfAborted();
        // An unreadable section must not interrupt ordinary text following.
      }
      continue;
    }

    if (nextText.index <= previousText.index + 1) continue;
    const pictures: string[] = [];
    try {
      for (let index = previousText.index + 1; index < nextText.index; index += 1) {
        const section = book.spine.get(index);
        if (!section) break;
        const inspected = await inspect(section);
        if (!imageOnlyBody(inspected.document?.body)) break;
        pictures.push(section.href);
      }
    } catch {
      signal?.throwIfAborted();
      // An unreadable section must not interrupt ordinary text following.
    }
    if (pictures.length !== nextText.index - previousText.index - 1) continue;

    const internalMarkers = chapterStarts.filter((start) => start > startSeconds && start < after.startSeconds - 5);
    const boundaries = internalMarkers.length >= pictures.length - 1
      ? internalMarkers.slice(0, pictures.length - 1)
      : pictures.slice(1).map((_, index) =>
        startSeconds + (after.startSeconds - startSeconds) * (index + 1) / pictures.length
      );
    pictures.forEach((href, index) => {
      gaps.push({
        startSeconds: index === 0 ? startSeconds : boundaries[index - 1],
        endSeconds: boundaries[index] ?? after.startSeconds,
        href
      });
    });
  }

  // A brief, unspoken part or interlude page still has a place in the book.
  // Show it during the pause before the next audio chapter starts. These
  // pauses are often under five seconds, so the narrated-picture threshold
  // above intentionally does not catch them.
  for (let index = 0; index + 1 < fragments.length; index += 1) {
    const before = fragments[index];
    const after = fragments[index + 1];
    const duration = after.startSeconds - before.endSeconds;
    if (before.href === after.href || duration < 2 || duration >= 15) continue;
    const marker = chapterStarts.find((start) => start > before.endSeconds + 1.5 && start < after.startSeconds);
    if (marker === undefined) continue;
    const previousText = book.spine.get(before.href);
    const nextText = book.spine.get(after.href);
    if (!previousText || !nextText || nextText.index <= previousText.index + 1) continue;
    let picture: string | null = null;
    let allPictures = true;
    try {
      for (let sectionIndex = previousText.index + 1; sectionIndex < nextText.index; sectionIndex += 1) {
        const section = book.spine.get(sectionIndex);
        if (!section) { allPictures = false; break; }
        const inspected = await inspect(section);
        if (!imageOnlyBody(inspected.document?.body)) { allPictures = false; break; }
        picture ??= section.href;
      }
    } catch {
      signal?.throwIfAborted();
      allPictures = false;
    }
    if (allPictures && picture) {
      gaps.push({ startSeconds: before.endSeconds, endSeconds: after.startSeconds, href: picture, divider: true });
    }
  }

  // Some forced maps place ordinary text fragments inside a separately
  // narrated picture chapter. Its audio boundaries are a stronger signal than
  // the map's apparent silence (which can be only a second long).
  for (let index = 0; index < sortedChapters.length; index += 1) {
    const chapter = sortedChapters[index];
    if (!illustratedAudioTitle(chapter.title)) continue;
    const endSeconds = sortedChapters[index + 1]?.startSeconds ?? chapter.endSeconds;
    if (endSeconds === undefined || endSeconds === null || endSeconds - chapter.startSeconds < 10) continue;
    let groupStart = index, groupEnd = index + 1;
    while (groupStart > 0 && illustratedAudioTitle(sortedChapters[groupStart - 1].title)) groupStart--;
    while (groupEnd < sortedChapters.length && illustratedAudioTitle(sortedChapters[groupEnd].title)) groupEnd++;
    const firstMarker = sortedChapters[groupStart].startSeconds;
    let lastBefore: SyncFragment | undefined;
    for (let fragmentIndex = fragments.length - 1; fragmentIndex >= 0; fragmentIndex -= 1) {
      if (fragments[fragmentIndex].endSeconds <= firstMarker) {
        lastBefore = fragments[fragmentIndex];
        break;
      }
    }
    const previousText = lastBefore ? book.spine.get(lastBefore.href) : null;
    if (previousText && lastBefore && firstMarker - lastBefore.endSeconds <= 10) {
      try {
        const inspected = await inspect(previousText);
        const body = inspected.document?.body;
        let picture = pictureNamedByChapter(body, chapter.title);
        if (!picture && body && groupEnd - groupStart === 1) picture = imageBetweenSnippets(body, lastBefore.text);
        // Some editions place figures inside the prose but narrate their
        // descriptions after it. Require a complete mapped chapter span and
        // exactly as many pictures as consecutive description markers.
        const proseStart = sortedChapters[groupStart - 1]?.startSeconds;
        const first = proseStart === undefined ? undefined : fragments.find(fragment =>
          fragment.startSeconds >= proseStart && fragment.endSeconds <= firstMarker && fragment.href === lastBefore.href);
        if (!picture && body && first && first !== lastBefore) {
          picture = imageBetweenSnippets(body, first.text, lastBefore.text, {
            endsDocument: true, sequence: { index: index - groupStart, count: groupEnd - groupStart }
          });
        }
        if (picture) {
          gaps = overlayGap(gaps, {
            startSeconds: chapter.startSeconds,
            endSeconds,
            href: previousText.href,
            cfi: inspected.cfiFromElement(picture)
          });
          continue;
        }
      } catch {
        signal?.throwIfAborted();
        // A trailing figure is optional; try the separate-page form below.
      }
    }
    const firstAfter = fragments.find((fragment) => fragment.startSeconds >= endSeconds);
    const nextText = firstAfter ? book.spine.get(firstAfter.href) : null;
    const illustration = nextText ? book.spine.get(nextText.index - 1) : null;
    if (!illustration) continue;
    try {
      const inspected = await inspect(illustration);
      if (!imageOnlyBody(inspected.document?.body)) continue;
      const picture = pictureNamedByChapter(inspected.document?.body, chapter.title);
      if (picture) {
        gaps = overlayGap(gaps, {
          startSeconds: chapter.startSeconds, endSeconds, href: illustration.href,
          cfi: inspected.cfiFromElement(picture)
        });
        continue;
      }
      // An established spine-order interval may identify an earlier picture.
      // The last picture before prose is only a fallback, not evidence that
      // every consecutive illustration chapter describes that last picture.
      if (!gaps.some((gap) => gap.startSeconds <= chapter.startSeconds && gap.endSeconds >= endSeconds)) {
        gaps.push({ startSeconds: chapter.startSeconds, endSeconds, href: illustration.href });
      }
    } catch {
      signal?.throwIfAborted();
      // Keep the text map when this picture cannot be read.
    }
  }

  // A closing illustration can be described inside the same audio chapter,
  // without a separate marker or a following mapped sentence. Require the
  // last mapped prose to end the document and exactly one image after it.
  for (let index = 0; index < sortedChapters.length; index += 1) {
    const chapter = sortedChapters[index];
    const endSeconds = sortedChapters[index + 1]?.startSeconds ?? chapter.endSeconds;
    if (endSeconds == null || illustratedAudioTitle(chapter.title)) continue;
    const inChapter = fragments.filter((fragment) => fragment.startSeconds >= chapter.startSeconds
      && fragment.startSeconds < endSeconds);
    const last = inChapter[inChapter.length - 1];
    if (!last || endSeconds - last.endSeconds < 3) continue;
    const section = book.spine.get(last.href);
    if (!section) continue;
    try {
      const inspected = await inspect(section);
      const body = inspected.document?.body;
      let picture = body ? imageBetweenSnippets(body, last.text) : null;
      // Some editions place the picture earlier in the prose but read its
      // description at the end. Require one picture inside the mapped span,
      // excluding the heading. Outside explicit A/B parts, also require the
      // end of the document and a substantial remaining narration interval.
      const first = inChapter[0];
      const continues = continuesChapter(chapter, sortedChapters[index + 1]);
      if (!picture && body && (continues || endSeconds - last.endSeconds >= 15)
        && first.href === last.href && first !== last) {
        picture = imageBetweenSnippets(body, first.text, last.text, { unique: true, endsDocument: !continues });
      }
      if (picture) {
        const nextProse = continuesChapter(chapter, sortedChapters[index + 1])
          ? fragments.find((fragment) => fragment.startSeconds >= endSeconds && fragment.href === last.href)
          : undefined;
        const pictureEnd = nextProse && nextProse.startSeconds - endSeconds <= 12
          ? nextProse.startSeconds : endSeconds;
        gaps = overlayGap(gaps, {
          startSeconds: last.endSeconds, endSeconds: pictureEnd, href: section.href,
          cfi: inspected.cfiFromElement(picture)
        });
      }
    } catch {
      signal?.throwIfAborted();
      // Missing image evidence leaves ordinary narration following intact.
    }
  }

  // Chapter names printed in a heading image are narrated before the first
  // mapped sentence. Follow the audio chapter marker even when the gap is only
  // a few seconds, or the previous fragment's timing overlaps that marker.
  const checkedHeadings = new Map<string, boolean>();
  for (let index = 0; index + 1 < fragments.length; index += 1) {
    const before = fragments[index];
    const after = fragments[index + 1];
    if (before.href === after.href) continue;
    const pictureGap = gaps.find((gap) => gap.endSeconds === after.startSeconds && gap.href !== after.href);
    const marker = chapterStarts.filter((start) => start > before.startSeconds && start < after.startSeconds).pop();
    const nearMarker = marker !== undefined && after.startSeconds - marker <= 12 ? marker : null;
    if (pictureGap?.divider && nearMarker !== null && after.startSeconds - nearMarker < 2) continue;
    const headingStart = nearMarker ?? (pictureGap ? after.startSeconds - 5 : null);
    if (headingStart === null || headingStart <= before.startSeconds) continue;
    const section = book.spine.get(after.href);
    if (!section) continue;
    let inspected: Pick<Section, "document" | "cfiFromElement">;
    let hasHeading = checkedHeadings.get(after.href);
    if (hasHeading === false) continue;
    try {
      inspected = await inspect(section);
      if (hasHeading === undefined) {
        hasHeading = leadingImage(inspected.document?.body);
        checkedHeadings.set(after.href, hasHeading);
      }
    } catch {
      signal?.throwIfAborted();
      continue;
    }
    if (!hasHeading) continue;
    for (const gap of gaps) {
      if (gap.href !== after.href && gap.startSeconds < after.startSeconds && gap.endSeconds > headingStart) {
        gap.endSeconds = Math.max(gap.startSeconds, headingStart);
      }
    }
    const picture = headingPicture(inspected.document?.body, sortedChapters.find((chapter) => chapter.startSeconds === nearMarker)?.title);
    gaps.push({ startSeconds: headingStart, endSeconds: after.startSeconds, href: after.href, heading: true,
      ...(picture ? { cfi: inspected.cfiFromElement(picture) } : {}) });
  }

  // The aligner can start a new EPUB section before its audio chapter begins.
  // The two fragments around the marker then have the same href, even though
  // the narrator is reading that section's image heading right now.
  for (let chapterIndex = 0; chapterIndex < sortedChapters.length; chapterIndex += 1) {
    const chapter = sortedChapters[chapterIndex];
    if (continuesChapter(sortedChapters[chapterIndex - 1], chapter)) continue;
    if (illustratedAudioTitle(chapter.title)) continue;
    const firstAfter = fragments.find((fragment) => fragment.startSeconds >= chapter.startSeconds);
    if (!firstAfter || firstAfter.startSeconds - chapter.startSeconds > 20
      || firstAfter.startSeconds <= chapter.startSeconds) continue;
    if (firstAfter.startSeconds - chapter.startSeconds < 2
      && gaps.some((gap) => gap.divider && gap.startSeconds < chapter.startSeconds
        && gap.endSeconds === firstAfter.startSeconds)) continue;
    const section = book.spine.get(firstAfter.href);
    if (!section) continue;
    let inspected: Pick<Section, "document" | "cfiFromElement">;
    let hasHeading = checkedHeadings.get(firstAfter.href);
    if (hasHeading === false) continue;
    try {
      inspected = await inspect(section);
      if (hasHeading === undefined) {
        hasHeading = leadingImage(inspected.document?.body);
        checkedHeadings.set(firstAfter.href, hasHeading);
      }
    } catch {
      signal?.throwIfAborted();
      continue;
    }
    if (!hasHeading) continue;
    const existingHeading = gaps.find((gap) => gap.heading && gap.href === firstAfter.href
      && gap.endSeconds === firstAfter.startSeconds);
    if (existingHeading && existingHeading.startSeconds >= chapter.startSeconds) continue;
    // With a partial map, an earlier dedication can see this same first
    // fragment. The closest actual chapter marker owns its heading.
    if (existingHeading) gaps = gaps.filter((gap) => gap !== existingHeading);
    for (const gap of gaps) {
      if (gap.href !== firstAfter.href && gap.startSeconds < chapter.startSeconds && gap.endSeconds > chapter.startSeconds) {
        gap.endSeconds = chapter.startSeconds;
      }
    }
    const picture = headingPicture(inspected.document?.body, chapter.title);
    gaps.push({
      startSeconds: chapter.startSeconds,
      endSeconds: firstAfter.startSeconds,
      href: firstAfter.href,
      heading: true,
      ...(picture ? { cfi: inspected.cfiFromElement(picture) } : {})
    });
  }

  // A forced map can assign text fragments to the audio of an image-only
  // chapter, leaving no timing gap to discover. A matching EPUB contents entry
  // and audiobook chapter marker give that page a more reliable interval.
  try {
    const navigation = await book.loaded.navigation;
    signal?.throwIfAborted();
    const entries: Array<{ href: string; label: string }> = [];
    const collect = (items: typeof navigation.toc) => {
      for (const item of items) {
        entries.push(item);
        collect(item.subitems ?? []);
      }
    };
    collect(navigation.toc);
    const matchingEntries = (chapter: Chapter) => {
      const title = normalizeReadalongText(chapter.title);
      return entries.filter((entry) => {
        const label = normalizeReadalongText(entry.label);
        return (label.length >= 3 && title === label)
          || (label.length >= 10 && title.endsWith(` ${label}`));
      });
    };
    for (let index = 0; index < sortedChapters.length; index += 1) {
      const chapter = sortedChapters[index];
      let endSeconds = sortedChapters[index + 1]?.startSeconds ?? chapter.endSeconds;
      if (endSeconds === null || endSeconds <= chapter.startSeconds) continue;
      const matches = matchingEntries(chapter);
      if (matches.length !== 1) continue;
      const section = book.spine.get(matches[0].href.split("#")[0]);
      if (!section) continue;
      let inspected: Pick<Section, "document" | "cfiFromElement">;
      try {
        inspected = await inspect(section);
        if (!imageOnlyBody(inspected.document?.body)) continue;
      } catch {
        signal?.throwIfAborted();
        continue;
      }
      // A contents entry can point to a separate title picture while this
      // chapter's prose lives in following spine sections. Only a later known
      // chapter boundary proves that overlapping prose belongs elsewhere.
      if (!illustratedAudioTitle(chapter.title)) {
        const next = sortedChapters[index + 1];
        const nextEntries = next ? matchingEntries(next) : [];
        const nextSection = nextEntries.length === 1
          ? book.spine.get(nextEntries[0].href.split("#")[0]) : null;
        const boundary = nextSection && nextSection.index > section.index ? nextSection.index : Infinity;
        const prose = fragments.find((fragment) => {
          if (fragment.endSeconds <= chapter.startSeconds || fragment.startSeconds >= endSeconds!) return false;
          const owner = book.spine.get(fragment.href);
          return !owner || (owner.index >= section.index && owner.index < boundary);
        });
        if (prose) endSeconds = Math.max(chapter.startSeconds, prose.startSeconds);
      }
      const picture = pictureNamedByChapter(inspected.document?.body, chapter.title);
      gaps = overlayGap(gaps, {
        startSeconds: chapter.startSeconds,
        endSeconds,
        href: section.href,
        ...(picture ? { cfi: inspected.cfiFromElement(picture) } : {})
      });
    }
  } catch {
    signal?.throwIfAborted();
    // An unavailable contents list leaves the fragment-based gaps intact.
  }
  return gaps.filter((gap) => gap.endSeconds > gap.startSeconds).sort((a, b) => a.startSeconds - b.startSeconds);
}

export function illustrationGapAt(gaps: IllustrationGap[], seconds: number): IllustrationGap | null {
  return gaps.find((gap) => seconds >= gap.startSeconds && seconds < gap.endSeconds) ?? null;
}
