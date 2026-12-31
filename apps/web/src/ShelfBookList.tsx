import { CoverPages } from "./CoverPages";
import { ShelfPage } from "./ShelfPage";
import { BookHeadphones, BookOpen, Check, ChevronDown, Cloud, Images, Search, Smartphone, Timer, TriangleAlert, Users } from "lucide-react";
import { hasExtras } from "./readalong";
import { memo, type PointerEvent, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { compactProgressLabel } from "./bookProgress";
import type { ShelfViewMode } from "./shelfView";
import { bookReadingAvailability, SHELF_FACET_PREVIEW_COUNT, type ShelfFacetOption, type ShelfFilters, tagForShelfSort } from "./shelfFilters";
import type { ShelfBook } from "./shelfBooks";
import { summarizeSharedProgress } from "./sharedProgress";
import { bookSortGroupCaption, shelfLetterIndex, type SortMode } from "./shelfSort";
import { bookProgressLabel, bookSubtitle, countLabel, durationFromTracks, formatDurationLabel } from "./formatting";
import { CoverArt } from "./CoverArt";
import { mediaUrl } from "./api";
import type { OfflineReadiness } from "./offlineReadiness";
import { SHELF_FIRST_ROWS_PER_LEAF, firstShelfRows, SHELF_STAGING_MIN_ROWS, shelfRowCount } from "./shelfStaging";

/**
 * One column of the filter panel: a heading and a cloud of toggleable chips.
 * Genre and tag are the same control twice over, so they share this rather than
 * diverging the moment one of them grows a feature.
 */
export function ShelfFacetGroup({
  title,
  hint,
  options,
  selected,
  onToggle
}: {
  title: string;
  hint: string;
  options: ShelfFacetOption[];
  selected: string[];
  onToggle: (key: string) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const [query, setQuery] = useState("");
  const matching = options.filter((option) => option.label.toLowerCase().includes(query.trim().toLowerCase()));
  // A chosen chip survives the collapse even when it sits past the preview, so a
  // filter can always be undone where it was set rather than only after
  // expanding a list you may not remember choosing from.
  const visible = expanded || query.trim()
    ? matching
    : matching.filter((option, index) => index < SHELF_FACET_PREVIEW_COUNT || selected.includes(option.key));
  const hiddenCount = matching.length - visible.length;

  return (
    <div className="shelf-facet">
      <div className="shelf-facet-heading">
        <span className="shelf-facet-title">{title}</span>
        {selected.length > 0 ? <span className="shelf-facet-count">{selected.length} selected</span> : null}
      </div>
      {options.length > SHELF_FACET_PREVIEW_COUNT ? (
        <label className="shelf-facet-search">
          <Search size={13} aria-hidden="true" />
          <input
            type="search"
            aria-label={`Find ${title.toLowerCase()}`}
            placeholder={`Find ${title.toLowerCase()}…`}
            value={query}
            onChange={(event) => setQuery(event.currentTarget.value)}
          />
        </label>
      ) : null}
      {options.length === 0 ? (
        <p className="shelf-facet-hint">{hint}</p>
      ) : (
        <>
          <div className="shelf-facet-chips" role="group" aria-label={`Filter by ${title.toLowerCase()}`}>
            {visible.map((option) => {
              const isSelected = selected.includes(option.key);
              // Zero means this chip adds nothing under the filters already set.
              // It stays put, dimmed, rather than vanishing and shuffling every
              // other chip out from under the pointer.
              const isEmpty = option.count === 0 && !isSelected;
              return (
                <button
                  type="button"
                  key={option.key}
                  className={`facet-chip ${isSelected ? "selected" : ""}`}
                  aria-pressed={isSelected}
                  disabled={isEmpty}
                  onClick={() => onToggle(option.key)}
                >
                  {isSelected ? <Check size={11} strokeWidth={2.5} aria-hidden="true" /> : null}
                  <span className="facet-chip-label">{option.label}</span>
                  <em>{option.count}</em>
                </button>
              );
            })}
          </div>
          {matching.length === 0 ? <p className="shelf-facet-hint">No {title.toLowerCase()} match “{query.trim()}”.</p> : null}
          {!query.trim() && (hiddenCount > 0 || expanded) ? (
            <button type="button" className="shelf-facet-more" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
              {expanded ? "Show fewer" : `${hiddenCount} more`}
            </button>
          ) : null}
        </>
      )}
    </div>
  );
}

type ShelfRun = { label: string | null; collapsed: boolean; items: Array<{ book: ShelfBook; index: number }>; /** Its size while only its first rows are drawn. */ total?: number };

const letterName = (letter: string) => letter === "#" ? "Numbers and symbols" : letter;
const runSize = (run: ShelfRun) => run.total ?? run.items.length;

/**
 * The A–Z strip beside a lettered shelf. Tapping or dragging along it brings
 * that letter's books to the top, and the letter being read is marked.
 */
const ShelfLetterIndex = memo(function ShelfLetterIndex({ headings, reversed }: { headings: string[]; reversed: boolean }) {
  const navRef = useRef<HTMLElement>(null);
  const lastJump = useRef("");
  const strip = useRef<{ top: number; height: number } | null>(null);
  const [reading, setReading] = useState<string | null>(null);
  const letters = useMemo(() => shelfLetterIndex(headings, reversed), [headings, reversed]);
  const current = reading !== null && headings.includes(reading) ? reading : headings[0];

  const section = (letter: string) => navRef.current?.parentElement
    ?.querySelector<HTMLElement>(`[data-letter="${CSS.escape(letter)}"]`);

  useEffect(() => {
    // The letter being read is the first with books still below the top of
    // the page, so the opening letter is marked before anything has moved.
    const inView = new Set<string>();
    const observer = new IntersectionObserver((entries) => {
      for (const entry of entries) {
        const letter = (entry.target as HTMLElement).dataset.letter!;
        if (entry.isIntersecting) inView.add(letter);
        else inView.delete(letter);
      }
      setReading(headings.find(letter => inView.has(letter)) ?? null);
    }, { rootMargin: "-80px 0px 0px 0px" });
    for (const letter of headings) {
      const target = section(letter);
      if (target) observer.observe(target);
    }
    return () => observer.disconnect();
  }, [headings]);

  function jump(letter: string) {
    if (letter === lastJump.current || !headings.includes(letter)) return;
    lastJump.current = letter;
    section(letter)?.scrollIntoView({ block: "start" });
  }

  // A finger drawn down the strip moves through the letters. The strip is
  // measured once as the finger lands: the page moving under a jump can carry
  // the strip with it, and the letters must not slide out from under the hand.
  function scrub(event: PointerEvent<HTMLElement>) {
    if (event.type === "pointerdown") {
      const { top, height } = event.currentTarget.getBoundingClientRect();
      strip.current = { top, height };
      event.currentTarget.setPointerCapture(event.pointerId);
    }
    if (!strip.current) return;
    const row = Math.floor((event.clientY - strip.current.top) / strip.current.height * letters.length);
    jump(letters[Math.min(letters.length - 1, Math.max(0, row))]);
  }

  function lift() {
    strip.current = null;
    lastJump.current = "";
  }

  return (
    <nav
      ref={navRef}
      className="book-letter-index"
      aria-label="Jump to a letter"
      onPointerDown={scrub}
      onPointerMove={scrub}
      onPointerUp={lift}
      onPointerCancel={lift}
    >
      {letters.map(letter => (
        <button
          type="button"
          key={letter}
          data-jump={letter}
          aria-label={letterName(letter)}
          aria-current={letter === current ? "true" : undefined}
          disabled={!headings.includes(letter)}
          onClick={() => { lastJump.current = ""; jump(letter); }}
        >
          {letter}
        </button>
      ))}
    </nav>
  );
});

/**
 * One book on the shelf. Memoized on its own, so sorting, searching, picking a
 * book or saving a place redraws the rows that changed and moves the others.
 */
const BookRow = memo(function BookRow({
  book,
  place,
  selected,
  playing,
  downloaded,
  missingOfflineFiles,
  sentenceFollow,
  viewMode,
  sortMode,
  shelfTags,
  isOffline,
  demoMode,
  localMode,
  native,
  readalongEnabled,
  onSelectBook
}: {
  book: ShelfBook;
  /** Its number on the shelf, or null when the row shows a cover instead. */
  place: number | null;
  selected: boolean;
  playing: boolean;
  downloaded: boolean;
  missingOfflineFiles: boolean;
  sentenceFollow: boolean;
  viewMode: ShelfViewMode;
  sortMode: SortMode;
  shelfTags: ShelfFilters["tags"];
  isOffline: boolean;
  demoMode: boolean;
  localMode: boolean;
  native: boolean;
  readalongEnabled: boolean;
  /** Where covers load from, sign-in included. Covers read it themselves; it
   * is here so a new one redraws the row. */
  mediaAddress: string;
  onSelectBook: (bookId: string) => void;
}) {
  const isCompactView = viewMode === "compact";
  // A tile keeps one line for its facts, so what a row spells out is a glyph
  // there; the wording stays on the tooltip.
  const isGridView = viewMode === "grid";
  const glyphTags = isCompactView || isGridView;
  const ios = native && document.documentElement.classList.contains("platform-ios");
  const progressPercent = book.progress?.percentComplete ?? 0;
  const availableOnDevice =
    demoMode
    || localMode
    || book.source === "device"
    || !!book.deviceBookId
    || downloaded;
  const availableOnServer = !demoMode && !localMode && book.source !== "device";
  const hasMissingOfflineFiles = downloaded && book.source !== "device" && !book.deviceBookId && !demoMode && !localMode
    && missingOfflineFiles;
  const availabilityLabel = availableOnDevice
    ? availableOnServer
      ? "Available on the server and this device"
      : "Available on this device"
    : "Available from the server";
  const availabilityTitle = hasMissingOfflineFiles
    ? `${availabilityLabel}. Some offline files are missing. Open book details to retry.`
    : availabilityLabel;
  const unavailableOffline = isOffline && !availableOnDevice;
  const shared = isCompactView ? null : summarizeSharedProgress(book.sharedProgress);
  // Compact abbreviates the chip and drops it entirely for a book
  // nobody has opened; the full wording stays on the tooltip so
  // shortening it costs a screen reader nothing.
  const progressLabel = isCompactView ? compactProgressLabel(book) : bookProgressLabel(book);
  const compactProgressTitle = isCompactView ? bookProgressLabel(book) : undefined;
  const followAlong = bookReadingAvailability(book, sentenceFollow) === "followAlong";
  const readingLabel = followAlong ? "Follow along" : "Ebook";
  const readingTitle = followAlong ? "Synced ebook: text follows the audio" : "Ebook included: read beside the audio";
  const sortTag = tagForShelfSort(book, shelfTags);
  const availability = (
    <span
      className={`book-availability ${availableOnDevice ? "has-device-copy" : "server-only"} ${
        availableOnServer && availableOnDevice ? "server-and-device" : ""
      }`}
      role="img"
      aria-label={availabilityTitle}
      title={availabilityTitle}
    >
      {availableOnServer ? <Cloud className="server-availability-icon" size={13} strokeWidth={1.8} /> : null}
      {availableOnDevice ? <Smartphone className="device-availability-icon" size={13} strokeWidth={1.8} /> : null}
      {hasMissingOfflineFiles ? <TriangleAlert className="offline-warning-icon" size={13} strokeWidth={1.8} aria-hidden="true" /> : null}
    </span>
  );
  return (
      <button
        data-book-id={book.id}
        className={`book-row ${selected ? "active" : ""} ${playing ? "playing" : ""} ${book.progress?.status === "inProgress" ? "in-progress" : ""} ${unavailableOffline ? "offline-unavailable" : ""} ${hasMissingOfflineFiles ? "has-offline-warning" : ""}`}
        onClick={() => onSelectBook(book.id)}
      >
        {place === null ? (
          <CoverArt book={book} size="small" />
        ) : (
          <span className="index">{String(place).padStart(2, "0")}</span>
        )}
        {ios && isGridView ? null : availability}
        {/* Compact drops the badge row — runtime, shared readers,
            series position — and keeps title, byline and progress.
            Those tags are what a browsing row is for; a row you are
            scanning past a hundred of is not. Read along survives as
            a bare glyph: unlike the rest it has no other home on the
            shelf, so dropping it would make "does this one have the
            text?" unanswerable without opening every book. */}
        <span className="book-text">
          <strong>{book.title}</strong>
          {/* The app's list rows have room to give the narrator a line of
              their own instead of truncating a joined byline. */}
          {native && viewMode === "list" && book.author && book.narrator ? (
            <>
              <span>{book.author}</span>
              <span className="book-row-narrator">Narrated by {book.narrator}</span>
            </>
          ) : (
            <span>{(ios && isGridView ? book.author || book.narrator : ios ? [book.author, book.narrator].filter(Boolean).join(" • ") : bookSubtitle(book)) || countLabel(book.trackCount, "track")}</span>
          )}
          {!isCompactView && sortMode === "series" && book.metadata.seriesPosition ? (
            <span className="book-sort-context">Book {book.metadata.seriesPosition}{isGridView ? null : " in series"}</span>
          ) : null}
          {!isCompactView && sortMode === "tag" && sortTag?.position ? (
            <span className="book-sort-context">
              Book {sortTag.position}{isGridView ? null : ` in ${sortTag.name}`}
            </span>
          ) : null}
          {!isCompactView && formatDurationLabel(book.durationSeconds ?? durationFromTracks(book)) ? (
            <span className="book-runtime-tag">
              <Timer size={11} strokeWidth={1.5} />
              {formatDurationLabel(book.durationSeconds ?? durationFromTracks(book))}
            </span>
          ) : null}
          {readalongEnabled && book.readingFile ? (
            <span
              className={`book-readalong-tag ${glyphTags ? "is-glyph" : ""}`}
              title={readingTitle}
              aria-label={glyphTags ? readingTitle : undefined}
            >
              {followAlong ? <BookHeadphones size={11} strokeWidth={1.6} /> : <BookOpen size={11} strokeWidth={1.6} />}
              {glyphTags ? null : readingLabel}
            </span>
          ) : readalongEnabled && hasExtras(book) ? (
            <span
              className={`book-readalong-tag extras ${glyphTags ? "is-glyph" : ""}`}
              title="Pictures or a supplement are included"
              aria-label={glyphTags ? "Pictures or a supplement are included" : undefined}
            >
              <Images size={11} strokeWidth={1.6} />
              {glyphTags ? null : "Extras"}
            </span>
          ) : null}
          {ios && isGridView ? availability : null}
          {progressLabel ? (
            <span
              className={`book-progress ${book.progress?.status ?? "notStarted"}`}
              title={compactProgressTitle}
              aria-label={compactProgressTitle}
            >
              <em>{progressLabel}</em>
              {book.progress?.status === "inProgress" && book.progress.percentComplete !== null ? (
                <i style={{ width: `${Math.min(100, Math.max(0, progressPercent))}%` }} />
              ) : null}
            </span>
          ) : null}
          {shared ? (
            <span
              className={`book-shared-readers ${shared.finished > 0 ? "has-finishers" : ""}`}
              title={shared.detail}
              aria-label={shared.detail}
            >
              <Users size={11} strokeWidth={1.6} aria-hidden="true" />
              {isGridView ? shared.finished + shared.reading : shared.label}
            </span>
          ) : null}
        </span>
      </button>
  );
});

// Whether the shelf has drawn any books in this run of the app. Only that
// first drawing is staged: afterwards the listener may be anywhere on the
// shelf, and a list that shrank for a frame would move them.
let shelfDrawn = false;

/**
 * The shelf's book rows. Memoized because the rest of MainApp re-renders on
 * every media clock tick, and a large library's rows (covers, icons, labels)
 * are the costliest thing on screen that never depends on the position. Every
 * prop here stays referentially stable while a book plays.
 */
export const ShelfBookList = memo(function ShelfBookList({
  columns,
  shelfExpanded,
  viewMode,
  sortMode,
  lettered,
  sortReversed,
  shelfTags,
  selectedBookId,
  playbackBookId,
  downloadedBookIds,
  offlineReadiness,
  isOffline,
  demoMode,
  localMode,
  native,
  readalongEnabled,
  sentenceFollowAvailable,
  sentenceFollowAvailableForBook,
  onSelectBook,
  onToggleGroup
}: {
  columns: ShelfRun[][];
  shelfExpanded: boolean;
  viewMode: ShelfViewMode;
  sortMode: SortMode;
  lettered: boolean;
  sortReversed: boolean;
  shelfTags: ShelfFilters["tags"];
  selectedBookId: string | null;
  playbackBookId: string | null;
  downloadedBookIds: Set<string>;
  offlineReadiness: Record<string, OfflineReadiness>;
  isOffline: boolean;
  demoMode: boolean;
  localMode: boolean;
  native: boolean;
  readalongEnabled: boolean;
  sentenceFollowAvailable: boolean;
  sentenceFollowAvailableForBook?: (book: ShelfBook) => boolean;
  onSelectBook: (bookId: string) => void;
  onToggleGroup: (label: string) => void;
}) {
  const isGridView = viewMode === "grid";
  const ios = native && document.documentElement.classList.contains("platform-ios");
  const letterHeadings = useMemo(() => lettered
    ? [...new Set(columns.flat().map(run => run.label ?? "#"))]
    : [], [columns, lettered]);
  // A long shelf opens with its first screens of rows, so the first frame is
  // not held back by the thousands of elements below it. The rest follow in
  // an ordinary update straight after that frame: a transition would be
  // restarted by every media clock tick while a book plays.
  const [whole, setWhole] = useState(shelfDrawn);
  const rowCount = useMemo(() => shelfRowCount(columns), [columns]);
  const longFlatList = !native && columns.length === 1 && rowCount >= SHELF_STAGING_MIN_ROWS
    && columns[0].every((run) => run.label === null && run.items.length === 1)
    && typeof ResizeObserver !== "undefined";
  // The expanded shelf lays out individual books in a CSS grid even when
  // the data has a single column. A page wrapper would occupy one cell.
  const windowed = longFlatList && !shelfExpanded && typeof IntersectionObserver !== "undefined";
  const list = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (!longFlatList) return;
    const element = list.current!;
    const pane = element.closest<HTMLElement>(".library-pane");
    if (!pane) return;
    // Pages can grow as rows load or their padding animates after a view
    // change. Follow the bottom only while the reader is still there.
    let end = 0;
    const size = new ResizeObserver(() => {
      const next = pane.scrollHeight - pane.clientHeight;
      if (next > end && end > 0 && pane.scrollTop >= end - 1) pane.scrollTop = next;
      end = next;
    });
    size.observe(element);
    size.observe(pane);
    return () => size.disconnect();
  }, [longFlatList, rowCount]);
  const staged = !windowed && !whole && rowCount >= SHELF_STAGING_MIN_ROWS;
  const shownColumns = useMemo(() => staged ? firstShelfRows(columns) : columns, [columns, staged]);
  useEffect(() => {
    // Paged covers count as drawn, so widening or grouping them partway down
    // does not shorten the shelf under the reader.
    if ((windowed && !isGridView) || whole || rowCount === 0) return;
    shelfDrawn = true;
    if (!staged) {
      setWhole(true);
      return;
    }
    // After the first rows are painted. A hidden page gets no frames, so a
    // timer stands behind the frame request. Finishing twice changes nothing.
    const finish = () => setWhole(true);
    const frame = window.requestAnimationFrame(() => window.setTimeout(finish, 0));
    const timer = window.setTimeout(finish, 250);
    return () => {
      window.cancelAnimationFrame(frame);
      window.clearTimeout(timer);
    };
  }, [isGridView, rowCount, staged, whole, windowed]);
  // A series or a tag's reading order is a sequence; the books left over
  // under "Standalone" or "Untagged", and every genre or status, are not.
  const isSequence = (book: ShelfBook) => sortMode === "series" ? !!book.metadata.series?.trim()
    : sortMode === "tag" && !!tagForShelfSort(book, shelfTags);
  // A section is known by its heading, not by its first book, which changes
  // with every search and sort and would rebuild all of its rows. A heading
  // can come up twice on one shelf, so repeats are numbered.
  const runKeys = useMemo(() => {
    const keys = new Map<ShelfRun, string>();
    const seen = new Map<string, number>();
    for (const run of shownColumns.flat()) {
      if (run.label === null) keys.set(run, `book-${run.items[0].book.id}`);
      else {
        const nth = seen.get(run.label) ?? 0;
        seen.set(run.label, nth + 1);
        keys.set(run, `${run.label}-${nth}`);
      }
    }
    return keys;
  }, [shownColumns]);
  const mediaAddress = mediaUrl("");
  const renderRun = (run: ShelfRun) => (
        <section className={`book-sort-run ${run.collapsed ? "is-collapsed" : ""} ${isSequence(run.items[0].book) ? "is-sequence" : ""}`} key={runKeys.get(run)} data-letter={lettered ? run.label ?? undefined : undefined}>
          {lettered ? (
            <div className="book-letter" role="heading" aria-level={2} aria-label={`${letterName(run.label!)}, ${runSize(run)} ${runSize(run) === 1 ? "book" : "books"}`}>
              <strong>{run.label}</strong>
              <em>{runSize(run)}</em>
            </div>
          ) : run.label ? (
            <div className="book-sort-group" role="heading" aria-level={2}>
              <button
                type="button"
                className="book-sort-group-toggle"
                aria-expanded={!run.collapsed}
                onClick={() => onToggleGroup(run.label!)}
              >
                <ChevronDown className="book-sort-group-chevron" size={13} strokeWidth={2} aria-hidden="true" />
                <span>{bookSortGroupCaption(sortMode)}</span>
                <strong>{run.label}</strong>
                <em>{runSize(run)} {runSize(run) === 1 ? "book" : "books"}</em>
              </button>
            </div>
          ) : null}
          {run.collapsed ? null : <div className="book-run-books">{run.items.map(({ book, index }) => (
            <BookRow
              key={book.id}
              book={book}
              place={native || isGridView || book.coverArtUrl ? null : index + 1}
              selected={book.id === selectedBookId}
              playing={book.id === playbackBookId}
              downloaded={downloadedBookIds.has(book.id)}
              missingOfflineFiles={!!offlineReadiness[book.id]?.missingFiles.length}
              sentenceFollow={sentenceFollowAvailableForBook?.(book) ?? (book.source !== "device" && sentenceFollowAvailable)}
              viewMode={viewMode}
              sortMode={sortMode}
              shelfTags={shelfTags}
              isOffline={isOffline}
              demoMode={demoMode}
              localMode={localMode}
              native={native}
              readalongEnabled={readalongEnabled}
              mediaAddress={mediaAddress}
              onSelectBook={onSelectBook}
            />
          ))}</div>}
        </section>
  );
  const pageSize = SHELF_FIRST_ROWS_PER_LEAF;
  return (
    <div ref={list} className={`book-list ${viewMode === "grid" ? "is-grid" : viewMode === "compact" ? "is-list is-compact" : "is-list"} ${lettered ? "is-lettered" : ""}`}
      onKeyDown={longFlatList ? (event) => {
        if (event.key !== "End" || event.defaultPrevented || event.shiftKey || event.altKey || event.metaKey || event.ctrlKey) return;
        const pane = event.currentTarget.closest<HTMLElement>(".library-pane");
        if (!pane) return;
        // An animated jump can outlive its target as row heights change.
        event.preventDefault();
        pane.scrollTop = pane.scrollHeight;
      } : undefined}
    >
      {shownColumns.map((column, columnIndex) => (
        <div className="book-leaf" key={`leaf-${columnIndex}`}>
          {windowed && isGridView ? <CoverPages runs={column} render={renderRun} /> : windowed ? Array.from({ length: Math.ceil(column.length / pageSize) }, (_, index) => {
            const start = index * pageSize;
            const count = Math.min(pageSize, column.length - start);
            return <ShelfPage key={`${viewMode}-${start}-${count}`} start={start} count={count}
              render={() => column.slice(start, start + count).map(renderRun)} />;
          }) : column.map(renderRun)}
        </div>
      ))}
      {/* The strip watches the letter sections, so it waits for all of them. */}
      {lettered && !staged && letterHeadings.length > 0 && !(ios && !isGridView) ? <ShelfLetterIndex headings={letterHeadings} reversed={sortReversed} /> : null}
    </div>
  );
});
