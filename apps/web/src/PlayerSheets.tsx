import {
  Bookmark,
  Check,
  ChevronRight,
  ChevronUp,
  CircleCheck,
  Gauge,
  ListMusic,
  LoaderCircle,
  RotateCcw,
  Timer,
  Volume2,
  X,
  Scissors
} from "lucide-react";
import { useEffect, useLayoutEffect, type Dispatch, type FormEvent, type ReactNode, type SetStateAction } from "react";
import { useModalFocus } from "./useModalFocus";
import type { ChapterSegment } from "./chapters";
import { displayPublishedDate } from "./bookMetadata";
import { CoverArt } from "./CoverArt";
import { bookSubtitle, durationFromTracks, formatDurationLabel, formatTime } from "./formatting";
import { haptic } from "./native";
import { AutoVolumeNotice, BookVolumeControl, PlaybackSpeedControl } from "./PlaybackControls";
import { formatSleepTimerMinutes, SLEEP_TIMER_MAX_MINUTES, SLEEP_TIMER_MIN_MINUTES } from "./sleepTimer";
import type { Book, Chapter } from "./types";

export type NativePlayerSheet = "speed" | "sleep" | "chapters" | "details" | "clips" | null;

export function BookDetailsSheet({
  activeChapter,
  renderChapterNotes,
  bookCompletionPercent,
  requestBookCompletion,
  closeNativePlayerSheet,
  completionPendingBookId,
  displayBookRemainingSeconds,
  markBookUnplayed,
  openBookDetails,
  openClips,
  clipCount = 0,
  playbackBook,
  playbackDescription,
  setNativePlayerSheet
}: {
  activeChapter: ChapterSegment | null;
  renderChapterNotes: (book: Book) => ReactNode;
  bookCompletionPercent: number | null;
  requestBookCompletion: (book: Book, finished: boolean) => void;
  closeNativePlayerSheet: () => void;
  completionPendingBookId: string | null;
  displayBookRemainingSeconds: number | null;
  markBookUnplayed: (book: Book) => void;
  openBookDetails: (bookId: string) => void;
  openClips?: () => void;
  clipCount?: number;
  playbackBook: Book;
  playbackDescription: string | null;
  setNativePlayerSheet: Dispatch<SetStateAction<NativePlayerSheet>>;
}) {
  const dialogRef = useModalFocus<HTMLElement>(closeNativePlayerSheet);
  return (
    <div className="sleep-sheet-layer" role="presentation">
      <button
        type="button"
        className="sleep-sheet-scrim"
        aria-label="Close book details"
        onClick={() => setNativePlayerSheet(null)}
      />
      <section ref={dialogRef} tabIndex={-1} className="details-sheet" role="dialog" aria-modal="true" aria-labelledby="details-sheet-title">
        <div className="details-sheet-grabber" aria-hidden="true" />
        <header className="details-sheet-header">
          <span className="eyebrow"><Bookmark size={13} /> Listening edition</span>
          <button type="button" className="icon-button" aria-label="Close" onClick={closeNativePlayerSheet}>
            <X size={18} />
          </button>
        </header>

        <div className="details-sheet-hero">
          <CoverArt book={playbackBook} size="small" />
          <div>
            <span>{activeChapter ? `Chapter ${activeChapter.chapterNumber}` : "Now playing"}</span>
            <h2 id="details-sheet-title">{playbackBook.title}</h2>
            <p>{bookSubtitle(playbackBook) || `${playbackBook.trackCount} audio tracks`}</p>
          </div>
        </div>

        {bookCompletionPercent !== null ? (
          <div className="details-sheet-progress">
            <div>
              <span>Listening progress</span>
              <strong>{bookCompletionPercent}%</strong>
            </div>
            <div className="details-sheet-progressbar" role="img" aria-label={`${bookCompletionPercent}% complete`}>
              <i style={{ width: `${bookCompletionPercent}%` }} />
            </div>
            <small>
              {displayBookRemainingSeconds !== null && displayBookRemainingSeconds <= 0
                ? "Complete"
                : displayBookRemainingSeconds !== null
                ? `${formatDurationLabel(displayBookRemainingSeconds) ?? formatTime(displayBookRemainingSeconds)} remaining`
                : "Progress unavailable"}
            </small>
          </div>
        ) : null}

        {openClips ? (
          <button type="button" className="book-saved-clips" onClick={openClips}>
            <Scissors size={21} aria-hidden="true" />
            <span><strong>Saved clips</strong><small>{clipCount > 0
              ? `${clipCount} ${clipCount === 1 ? "clip" : "clips"}`
              : "None yet. Press the gold ribbon on the cover to save one."}</small></span>
            <ChevronRight size={18} aria-hidden="true" />
          </button>
        ) : null}

        <div className="details-sheet-facts">
          <div>
            <span>Runtime</span>
            <strong>{formatDurationLabel(playbackBook.durationSeconds ?? durationFromTracks(playbackBook)) ?? "—"}</strong>
          </div>
          {displayPublishedDate(playbackBook.publishedDate) ? (
            <div>
              <span>Published</span>
              <strong>{displayPublishedDate(playbackBook.publishedDate)}</strong>
            </div>
          ) : null}
          <div>
            <span>Tracks</span>
            <strong>{playbackBook.trackCount}</strong>
          </div>
        </div>

        {playbackBook.metadata.publisher || playbackBook.genres.length > 0 ? (
          <div className="details-sheet-tags" aria-label="Book metadata">
            {playbackBook.metadata.publisher ? <span>{playbackBook.metadata.publisher}</span> : null}
            {playbackBook.genres.slice(0, 3).map((genre) => <span key={genre}>{genre}</span>)}
          </div>
        ) : null}

        {playbackDescription ? <p className="details-sheet-description">{playbackDescription}</p> : null}

        {renderChapterNotes(playbackBook)}

        <div className="details-sheet-actions">
          {playbackBook.progress && playbackBook.progress.status !== "notStarted" ? (
            <button
              type="button"
              className="details-sheet-reset"
              disabled={completionPendingBookId === playbackBook.id}
              onClick={() => markBookUnplayed(playbackBook)}
            >
              {completionPendingBookId === playbackBook.id
                ? <LoaderCircle size={15} className="spin-icon" />
                : <RotateCcw size={15} />}
              Mark unplayed
            </button>
          ) : null}
          <button
            type="button"
            className="details-sheet-completion"
            disabled={completionPendingBookId === playbackBook.id}
            aria-pressed={playbackBook.progress?.status === "finished"}
            onClick={() => {
              haptic("light");
              requestBookCompletion(
                playbackBook,
                playbackBook.progress?.status !== "finished"
              );
            }}
          >
            {completionPendingBookId === playbackBook.id
              ? <LoaderCircle size={15} className="spin-icon" />
              : <CircleCheck size={15} />}
            {playbackBook.progress?.status === "finished" ? "Mark unfinished" : "Mark finished"}
          </button>
          <button
            type="button"
            className="details-sheet-full"
            onClick={() => {
              setNativePlayerSheet(null);
              openBookDetails(playbackBook.id);
            }}
          >
            Full book page <ChevronRight size={16} />
          </button>
        </div>
      </section>
    </div>
  );
}

export function SpeedSheet({
  closeNativePlayerSheet,
  playbackBook,
  playbackCanBoost,
  playbackGain,
  setNativePlayerSheet,
  speed,
  updateAutoVolume,
  updateBookGain,
  updateSpeed
}: {
  closeNativePlayerSheet: () => void;
  playbackBook: Book | null;
  playbackCanBoost: boolean;
  playbackGain: number;
  setNativePlayerSheet: Dispatch<SetStateAction<NativePlayerSheet>>;
  speed: number;
  updateAutoVolume: (book: Book, enabled: boolean) => void;
  updateBookGain: (book: Book, db: number) => void;
  updateSpeed: (value: number) => void;
}) {
  const dialogRef = useModalFocus<HTMLElement>(closeNativePlayerSheet);
  return (
    <div className="sleep-sheet-layer" role="presentation">
      <button
        type="button"
        className="sleep-sheet-scrim"
        aria-label="Close playback settings"
        onClick={() => setNativePlayerSheet(null)}
      />
      <section ref={dialogRef} tabIndex={-1} className="sleep-sheet" role="dialog" aria-modal="true" aria-labelledby="speed-sheet-title">
        <div className="sleep-sheet-grabber" aria-hidden="true" />
        <header>
          <div>
            <span className="eyebrow"><Gauge size={13} /> Speed and volume</span>
            <h2 id="speed-sheet-title">Playback</h2>
          </div>
          <button type="button" className="icon-button" aria-label="Close" onClick={closeNativePlayerSheet}>
            <X size={18} />
          </button>
        </header>
        <p className="sleep-sheet-hint">Fine-tune the pace in 0.05× steps or jump to a familiar preset.</p>
        <PlaybackSpeedControl value={speed} onChange={updateSpeed} />
        {/* Noticing a book is too quiet happens mid-chapter, so the fix
            lives with the other thing a listener reaches for while the
            book is playing rather than on the book's own page. */}
        {playbackBook ? (
          <div className="speed-sheet-volume">
            {/* The sheet labels its sections with gold eyebrows, not the
                grey card labels used on the book page. */}
            <label className="eyebrow" htmlFor="speed-sheet-book-volume">
              <Volume2 size={13} /> Book Volume
            </label>
            <p className="sleep-sheet-hint">
              Lifts this book alone, for a title mastered quieter than the rest of the shelf.
            </p>
            <BookVolumeControl
              inputId="speed-sheet-book-volume"
              value={playbackGain}
              canBoost={playbackCanBoost}
              onChange={(db) => updateBookGain(playbackBook, db)}
            />
            <AutoVolumeNotice
              book={playbackBook}
              onToggle={(enabled) => updateAutoVolume(playbackBook, enabled)}
            />
          </div>
        ) : null}
        <button
          type="button"
          className="speed-sheet-done"
          onClick={() => {
            haptic("light");
            setNativePlayerSheet(null);
          }}
        >
          Done
        </button>
      </section>
    </div>
  );
}

export function ChapterSheet({
  activeChapter,
  chapterSegments,
  closeNativePlayerSheet,
  isPlaying,
  jumpToChapterFromSheet,
  playbackBook,
  setNativePlayerSheet
}: {
  activeChapter: ChapterSegment | null;
  chapterSegments: ChapterSegment[];
  closeNativePlayerSheet: () => void;
  isPlaying: boolean;
  jumpToChapterFromSheet: (chapter: Chapter) => void;
  playbackBook: Book;
  setNativePlayerSheet: Dispatch<SetStateAction<NativePlayerSheet>>;
}) {
  const dialogRef = useModalFocus<HTMLElement>(closeNativePlayerSheet);
  // Open on the playing chapter, centred in the sheet. Only on open: following
  // playback afterwards would yank the list away from someone browsing it.
  // The sheet keeps its scroll when Close takes the focus (data-modal-keep-scroll);
  // WebKit would otherwise scroll back up to it and undo the centring.
  useLayoutEffect(() => {
    const sheet = dialogRef.current;
    const row = sheet?.querySelector<HTMLElement>(".chapter-sheet-options button.selected");
    if (!sheet || !row) return;
    const offset = row.getBoundingClientRect().top - sheet.getBoundingClientRect().top;
    sheet.scrollTop += offset - (sheet.clientHeight - row.offsetHeight) / 2;
  }, [dialogRef]);
  return (
    <div className="sleep-sheet-layer" role="presentation">
      <button
        type="button"
        className="sleep-sheet-scrim"
        aria-label="Close chapters"
        onClick={() => setNativePlayerSheet(null)}
      />
      <section ref={dialogRef} tabIndex={-1} className="sleep-sheet chapter-sheet" data-modal-keep-scroll role="dialog" aria-modal="true" aria-labelledby="chapter-sheet-title">
        <div className="sleep-sheet-grabber" aria-hidden="true" />
        <header>
          <div>
            <span className="eyebrow"><ListMusic size={13} /> Contents</span>
            <h2 id="chapter-sheet-title">Chapters</h2>
          </div>
          <button type="button" className="icon-button" aria-label="Close" onClick={closeNativePlayerSheet}>
            <X size={18} />
          </button>
        </header>
        <p className="sleep-sheet-hint">{playbackBook.title} · {playbackBook.chapters.length} markers</p>
        <div className="sleep-options chapter-sheet-options">
          {chapterSegments.map((chapter, index) => (
            <button
              type="button"
              key={chapter.id}
              className={activeChapter?.id === chapter.id ? "selected" : ""}
              aria-current={activeChapter?.id === chapter.id ? "true" : undefined}
              onClick={() => jumpToChapterFromSheet(chapter)}
            >
              <span className="chapter-sheet-label">
                <small>{String(index + 1).padStart(2, "0")}</small>
                <strong>{chapter.title}</strong>
              </span>
              {/* The current chapter keeps its length; the tag only says
                  whether it is sounding now. */}
              <span className="chapter-sheet-meta">
                {activeChapter?.id === chapter.id ? <em>{isPlaying ? "Playing" : "Current"}</em> : null}
                <span className="chapter-sheet-time">{formatTime(chapter.durationSeconds)}</span>
              </span>
            </button>
          ))}
        </div>
      </section>
    </div>
  );
}

export function SleepTimerSheet({
  canSleepAtChapterEnd,
  closeNativePlayerSheet,
  configureSleepTimer,
  setNativePlayerSheet,
  sleepAtChapterEnd,
  setSleepCustomDraft,
  setSleepCustomOpen,
  sleepChoices,
  sleepCustomDraft,
  sleepCustomMinutes,
  sleepCustomOpen,
  sleepMinutes,
  sleepRemaining,
  startCustomSleepTimer
}: {
  canSleepAtChapterEnd: boolean;
  closeNativePlayerSheet: () => void;
  configureSleepTimer: (minutes: number, atChapterEnd?: boolean) => void;
  setNativePlayerSheet: Dispatch<SetStateAction<NativePlayerSheet>>;
  sleepAtChapterEnd: boolean;
  setSleepCustomDraft: Dispatch<SetStateAction<string>>;
  setSleepCustomOpen: Dispatch<SetStateAction<boolean>>;
  sleepChoices: number[];
  sleepCustomDraft: string;
  sleepCustomMinutes: number | null;
  sleepCustomOpen: boolean;
  sleepMinutes: number;
  sleepRemaining: number;
  startCustomSleepTimer: (event: FormEvent) => void;
}) {
  const dialogRef = useModalFocus<HTMLElement>(closeNativePlayerSheet);
  // A short sheet can open with the timer's current choice below the fold.
  // Off is last and means no timer, so then the list opens at its start.
  useLayoutEffect(() => {
    dialogRef.current?.querySelector<HTMLElement>(".sleep-options button.selected:not(.sleep-off)")?.scrollIntoView({ block: "nearest" });
  }, [dialogRef]);
  // The keyboard can shrink the sheet below the custom editor (the Duo's cover
  // held sideways leaves about 200pt). Keep the field and Start timer in view.
  useEffect(() => {
    const sheet = dialogRef.current;
    const editor = sheet?.querySelector<HTMLElement>(".sleep-custom-editor");
    if (!sheet || !editor || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      const contentBottom = sheet.getBoundingClientRect().bottom - parseFloat(getComputedStyle(sheet).paddingBottom);
      const hidden = editor.getBoundingClientRect().bottom - contentBottom;
      if (hidden > 0) sheet.scrollTop += hidden;
    });
    observer.observe(sheet);
    return () => observer.disconnect();
  }, [dialogRef, sleepCustomOpen]);
  return (
    <div className="sleep-sheet-layer" role="presentation">
      <button
        type="button"
        className="sleep-sheet-scrim"
        aria-label="Close sleep timer"
        onClick={() => setNativePlayerSheet(null)}
      />
      <section ref={dialogRef} tabIndex={-1} className="sleep-sheet" role="dialog" aria-modal="true" aria-labelledby="sleep-sheet-title">
        <div className="sleep-sheet-grabber" aria-hidden="true" />
        <header>
          <div>
            <span className="eyebrow"><Timer size={13} /> Nightfall</span>
            <h2 id="sleep-sheet-title">Sleep timer</h2>
          </div>
          {/* The list opens at its start, so the current setting, Off
              included, is named here where it is always in view. */}
          <span className="sleep-sheet-state">
            {sleepAtChapterEnd ? "End of chapter" : sleepRemaining > 0 ? `${formatTime(sleepRemaining)} left` : "Off"}
          </span>
          <button type="button" className="icon-button" aria-label="Close" onClick={closeNativePlayerSheet}>
            <X size={18} />
          </button>
        </header>
        <p className="sleep-sheet-hint">The timer only runs while your book is playing.</p>
        <div className="sleep-options">
          {!sleepCustomOpen && sleepChoices.map((minutes) => (
            <button
              type="button"
              key={minutes}
              className={sleepMinutes === minutes && sleepRemaining > 0 ? "selected" : ""}
              onClick={() => configureSleepTimer(minutes)}
            >
              <span>{formatSleepTimerMinutes(minutes)}</span>
              {/* Presets start at once; only Custom opens more, so only it
                  carries a chevron. */}
              {sleepMinutes === minutes && sleepRemaining > 0 ? (
                <em><Check size={14} /> {formatTime(sleepRemaining)} left</em>
              ) : null}
            </button>
          ))}
          {!sleepCustomOpen && canSleepAtChapterEnd ? (
            <button
              type="button"
              className={sleepAtChapterEnd ? "selected" : ""}
              onClick={() => configureSleepTimer(0, true)}
            >
              <span>End of chapter</span>
              {sleepAtChapterEnd ? <em><Check size={14} /><span className="sr-only">Selected</span></em> : null}
            </button>
          ) : null}
          <button
            type="button"
            aria-expanded={sleepCustomOpen}
            aria-controls="sleep-custom-editor"
            onClick={() => {
              haptic("light");
              setSleepCustomOpen((open) => !open);
            }}
          >
            <span>Custom duration</span>
            {/* Open, the row folds the editor back into the presets; the
                sheet's own X is the only close. */}
            {sleepCustomOpen ? <ChevronUp size={17} /> : <ChevronRight size={17} />}
          </button>
          {!sleepCustomOpen && <button
            type="button"
            className={`sleep-off ${sleepRemaining === 0 && !sleepAtChapterEnd ? "selected" : ""}`}
            onClick={() => configureSleepTimer(0)}
          >
            <span>Off</span>
            {sleepRemaining === 0 && !sleepAtChapterEnd ? <em><Check size={14} /><span className="sr-only">Selected</span></em> : null}
          </button>}
        </div>
        {sleepCustomOpen ? (
          <form id="sleep-custom-editor" className="sleep-custom-editor" onSubmit={startCustomSleepTimer}>
            <label className="eyebrow" htmlFor="sleep-custom-minutes">Duration</label>
            <div className="sleep-custom sleep-custom-row">
              <input
                id="sleep-custom-minutes"
                autoFocus
                aria-describedby="sleep-custom-hint"
                type="number"
                inputMode="numeric"
                enterKeyHint="done"
                min={SLEEP_TIMER_MIN_MINUTES}
                max={SLEEP_TIMER_MAX_MINUTES}
                step={1}
                placeholder="e.g. 20"
                value={sleepCustomDraft}
                onChange={(event) => setSleepCustomDraft(event.currentTarget.value)}
              />
              <span className="sleep-custom-unit">min</span>
            </div>
            <p id="sleep-custom-hint" className="sleep-sheet-hint">
              {SLEEP_TIMER_MIN_MINUTES}–{SLEEP_TIMER_MAX_MINUTES} minutes · Saved for next time
            </p>
            <button className="speed-sheet-done" type="submit" disabled={sleepCustomMinutes === null}>Start timer</button>
          </form>
        ) : null}
      </section>
    </div>
  );
}
