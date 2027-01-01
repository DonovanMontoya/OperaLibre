import {
  ALargeSmall,
  ArrowLeft,
  ChevronLeft,
  ChevronRight,
  ExternalLink,
  List,
  ListMusic,
  LocateFixed,
  Maximize2,
  Minus,
  Pause,
  Play,
  Plus,
  RotateCcw,
  RotateCw,
  Timer,
  X
} from "lucide-react";
import type { ReactNode, RefObject } from "react";
import type { FlattenedTocItem } from "./epubDocumentIndex";
import { EpubContentsTabs, type HighlightListProps } from "./EpubHighlights";
import { hrefsMatch } from "./readalong";
import { READER_FONT_SCALE_MAX, READER_FONT_SCALE_MIN } from "./readerFontScale";
import { READER_THEME_CHOICES, type ReaderTheme, type ReaderThemeChoice } from "./readerTheme";

export type EpubPlaybackControls = {
  playing: boolean;
  speed: number;
  sleepRemaining: number;
  sleepAtChapterEnd: boolean;
  onToggle: () => void;
  onSkip: (delta: number) => void;
  /** Open the app's speed, sleep timer, or chapter sheet over the reader. */
  onOpen: (sheet: "speed" | "sleep" | "chapters") => void;
};

export type EpubSheetKind = "contents" | "appearance" | null;

const withMouse = () => window.matchMedia("(pointer: fine)").matches;
export const playFromHint = () => `${withMouse() ? "Double-click" : "Double-tap"} a sentence to play from there.`;
/** In full screen a dragged mouse turns the page, so there it is held like a finger. */
export const selectHint = (fullscreen: boolean) => `${withMouse() && !fullscreen ? "Select text" : "Press and hold to select text"} to highlight or share it.`;

function EpubTocList({
  toc,
  selectedTocHref,
  onSelectHref,
  onPicked
}: {
  toc: FlattenedTocItem[];
  selectedTocHref: string;
  onSelectHref: (href: string) => void;
  onPicked?: () => void;
}) {
  return (
    <ul className="epub-toc">
      {toc.map((item) => {
        const current = hrefsMatch(selectedTocHref, item.href);
        return (
          <li key={`${item.href}-${item.label}`} style={{ paddingLeft: `${item.depth * 16}px` }}>
            <button
              type="button"
              className={current ? "current" : ""}
              aria-current={current ? "location" : undefined}
              onClick={() => {
                onSelectHref(item.href);
                onPicked?.();
              }}
            >
              {item.label.trim()}
            </button>
          </li>
        );
      })}
    </ul>
  );
}

export function EpubCatchUpControls({
  showCatchUp,
  catchUpBusy,
  listeningChapter,
  onCatchUp,
  returnLocation,
  isReady,
  onReturn,
  catchUpNotice,
  offerOpeningPreference,
  onAcceptOpeningPreference,
  onDismissOpeningPreference
}: {
  showCatchUp: boolean;
  catchUpBusy: boolean;
  listeningChapter: string | null;
  onCatchUp: () => void;
  returnLocation: string | null;
  isReady: boolean;
  onReturn: () => void;
  catchUpNotice: string | null;
  offerOpeningPreference: boolean;
  onAcceptOpeningPreference: () => void;
  onDismissOpeningPreference: () => void;
}) {
  return (
    <div className="epub-catch-up" aria-label="Reading and listening place">
      {showCatchUp ? (
        <button type="button" disabled={catchUpBusy} onClick={onCatchUp}>
          Go to listening chapter{listeningChapter ? ` · ${listeningChapter}` : ""}
        </button>
      ) : null}
      {returnLocation ? (
        <button type="button" disabled={!isReady || catchUpBusy} onClick={onReturn}>
          Return to previous reading place
        </button>
      ) : null}
      {catchUpNotice ? <span role="status">{catchUpNotice}</span> : null}
      {offerOpeningPreference ? (
        <span>
          Open at your listening chapter next time?{" "}
          <button type="button" onClick={onAcceptOpeningPreference}>Yes</button>{" "}
          <button type="button" onClick={onDismissOpeningPreference}>Not now</button>
        </span>
      ) : null}
    </div>
  );
}

export function EpubReaderHeader({
  iosReader,
  chromeHidden,
  fullscreen,
  roomAside,
  title,
  chapterLabel,
  companionSwitcher,
  hasSync,
  follow,
  followActionLabel,
  sheet,
  onToggleFollow,
  onSetSheet,
  onEnterFocusMode,
  onCloseFullscreen,
  onClose
}: {
  iosReader: boolean;
  chromeHidden: boolean;
  fullscreen: boolean;
  roomAside: boolean;
  title: string;
  chapterLabel: string | null;
  companionSwitcher: ReactNode;
  hasSync: boolean;
  follow: boolean;
  followActionLabel: string;
  sheet: EpubSheetKind;
  onToggleFollow: () => void;
  onSetSheet: (sheet: EpubSheetKind) => void;
  onEnterFocusMode: () => void;
  onCloseFullscreen: () => void;
  onClose?: () => void;
}) {
  if (fullscreen) {
    return (
      <header className="epub-topbar" inert={iosReader && (chromeHidden || sheet !== null)}>
        <button
          type="button"
          className="epub-icon-button"
          onClick={onCloseFullscreen}
          aria-label="Close the reader"
        >
          <X size={20} />
        </button>
        <div className="epub-topbar-title">
          <strong>{title}</strong>
          {chapterLabel ? <span>{chapterLabel}</span> : null}
        </div>
        <div className="epub-topbar-actions">
          {hasSync ? (
            <button
              type="button"
              className={`epub-icon-button ${follow ? "selected" : ""}`}
              onClick={onToggleFollow}
              aria-pressed={follow}
              aria-label={followActionLabel}
            >
              <LocateFixed size={19} />
            </button>
          ) : null}
          <button type="button" className="epub-icon-button" onClick={() => onSetSheet("contents")} aria-label="Contents" aria-expanded={iosReader ? sheet === "contents" : undefined}>
            <List size={20} />
          </button>
          <button type="button" className="epub-icon-button" onClick={() => onSetSheet("appearance")} aria-label="Appearance and sync" aria-expanded={iosReader ? sheet === "appearance" : undefined}>
            <ALargeSmall size={22} />
          </button>
        </div>
      </header>
    );
  }

  return (
    <header className="epub-roombar">
      <div className="epub-roombar-files">{companionSwitcher}</div>
      <div className="epub-roombar-actions">
        {hasSync && !roomAside ? (
          <button
            type="button"
            className={`epub-room-button ${follow ? "selected" : ""}`}
            onClick={onToggleFollow}
            aria-pressed={follow}
            aria-label={followActionLabel}
            title={followActionLabel}
          >
            <LocateFixed size={17} />
          </button>
        ) : null}
        <button
          type="button"
          className={`epub-room-button epub-room-type ${sheet === "appearance" ? "selected" : ""}`}
          onClick={() => onSetSheet(sheet === "appearance" ? null : "appearance")}
          aria-label={roomAside ? "Appearance" : "Appearance and sync"}
          aria-expanded={sheet === "appearance"}
          title="Theme and text size"
        >
          Aa
        </button>
        <button
          type="button"
          className="epub-room-button"
          onClick={onEnterFocusMode}
          aria-label="Open reader focus mode"
          title="Focus mode"
        >
          <Maximize2 size={16} />
        </button>
        {onClose ? (
          <button type="button" className="epub-room-button" onClick={onClose} aria-label="Close the reader" title="Close the reader">
            <X size={17} />
          </button>
        ) : null}
      </div>
    </header>
  );
}

export function EpubReaderFooter({
  chromeInert,
  bookPercentLabel,
  readerPageLabel,
  fullscreen,
  roomAside,
  percent,
  hasSync,
  follow,
  fragmentIndex,
  followLabel,
  followState,
  recoveringSync,
  locationLabel,
  pageInfo,
  chapterLabel,
  positionLabel,
  playback,
  onListen,
  onTurnPage
}: {
  chromeInert: boolean;
  bookPercentLabel: string;
  readerPageLabel: string;
  fullscreen: boolean;
  roomAside: boolean;
  percent: number | undefined;
  hasSync: boolean;
  follow: boolean;
  fragmentIndex: number;
  followLabel: string;
  followState: string;
  recoveringSync: boolean;
  locationLabel: string;
  pageInfo: string | null;
  chapterLabel: string | null;
  positionLabel: string | null;
  playback: EpubPlaybackControls | null;
  onListen?: () => void;
  onTurnPage: (direction: "prev" | "next") => void;
}) {
  if (fullscreen) {
    return (
      <footer className="epub-bottombar" inert={chromeInert}>
        <div className="epub-pagebar" aria-hidden="true">
          <i style={{ width: `${Math.max(0, Math.min(100, (percent ?? 0) * 100))}%` }} />
        </div>
        <div className="epub-pageinfo">
          <span>
            {hasSync
              ? follow
                ? fragmentIndex >= 0
                  ? followLabel
                  : recoveringSync ? "Waiting for a reliable match" : "Waiting for narration"
                : "Reading freely"
              : bookPercentLabel}
          </span>
          {readerPageLabel ? <span>{readerPageLabel}</span> : null}
        </div>
        {playback ? (
          <div className="epub-audiobar">
            <button type="button" className="epub-icon-button epub-skip" onClick={() => playback.onSkip(-15)} aria-label="Back 15 seconds">
              <RotateCcw size={19} />
              <small>15</small>
            </button>
            <button
              type="button"
              className="epub-audiobar-play"
              onClick={playback.onToggle}
              aria-label={playback.playing ? "Pause" : "Play"}
            >
              {playback.playing ? <Pause size={22} /> : <Play size={22} />}
            </button>
            <button type="button" className="epub-icon-button epub-skip" onClick={() => playback.onSkip(30)} aria-label="Forward 30 seconds">
              <RotateCw size={19} />
              <small>30</small>
            </button>
            <div className="epub-audiobar-status" role="status">
              <span className="epub-audiobar-time">{positionLabel ?? ""}</span>
            </div>
            {/* The rest of the player without leaving the page: the app's own
                speed, sleep, and chapter sheets open over the reader. */}
            <div className="epub-audiobar-extras">
              <button
                type="button"
                className="epub-icon-button epub-audiobar-speed"
                onClick={() => playback.onOpen("speed")}
                aria-label={`Playback speed, ${playback.speed}×`}
              >
                <span>{playback.speed}×</span>
              </button>
              <button
                type="button"
                className="epub-icon-button"
                onClick={() => playback.onOpen("sleep")}
                aria-label={playback.sleepAtChapterEnd ? "Sleep timer, stops at the end of the chapter" : playback.sleepRemaining > 0 ? `Sleep timer, ${Math.ceil(playback.sleepRemaining / 60)} minutes left` : "Sleep timer"}
              >
                <Timer size={18} />
                {playback.sleepAtChapterEnd ? <small>Ch.</small> : playback.sleepRemaining > 0 ? <small>{Math.ceil(playback.sleepRemaining / 60)}m</small> : null}
              </button>
              <button type="button" className="epub-icon-button" onClick={() => playback.onOpen("chapters")} aria-label="Chapters">
                <ListMusic size={18} />
              </button>
            </div>
          </div>
        ) : onListen ? (
          <button type="button" className="epub-audiobar-listen" onClick={onListen}>
            <Play size={15} />
            <span>Listen while you read</span>
          </button>
        ) : null}
      </footer>
    );
  }

  // The way through the book sits under the page, never over the
  // words: a listener reading ahead must keep every line legible.
  return (
    <footer className="epub-pagefoot">
      <button
        type="button"
        onClick={() => onTurnPage("prev")}
        aria-label="Previous page"
      >
        <ChevronLeft size={17} />
      </button>
      <p aria-live="polite">
        {hasSync && !roomAside ? <span>{followState}</span> : null}
        {chapterLabel ? <span>{chapterLabel}</span> : null}
        <span>{pageInfo ?? locationLabel}</span>
      </p>
      <button
        type="button"
        onClick={() => onTurnPage("next")}
        aria-label="Next page"
      >
        <ChevronRight size={17} />
      </button>
    </footer>
  );
}

export function EpubReaderSheet({
  iosReader,
  sheet,
  sheetRootRef,
  fullscreen,
  roomAside,
  toc,
  selectedTocHref,
  onSelectHref,
  highlights,
  companionSwitcher,
  readerTheme,
  readerThemeChoice,
  onSelectThemeChoice,
  fontScale,
  onChangeFontScale,
  flatSide,
  flatSpread,
  onSetFlatSpread,
  catchUpControls,
  openAtListening,
  onChangeOpeningPreference,
  hasSync,
  followButton,
  hint,
  syncTools,
  onClose
}: {
  iosReader: boolean;
  sheet: Exclude<EpubSheetKind, null>;
  sheetRootRef: RefObject<HTMLElement | null>;
  fullscreen: boolean;
  roomAside: boolean;
  toc: FlattenedTocItem[];
  selectedTocHref: string;
  onSelectHref: (href: string) => void;
  highlights: HighlightListProps;
  companionSwitcher: ReactNode;
  readerTheme: ReaderTheme;
  readerThemeChoice: ReaderThemeChoice;
  onSelectThemeChoice: (choice: ReaderThemeChoice) => void;
  fontScale: number;
  onChangeFontScale: (updater: (size: number) => number) => void;
  flatSide: boolean;
  flatSpread: boolean;
  onSetFlatSpread: (enabled: boolean) => void;
  catchUpControls: ReactNode;
  openAtListening: boolean;
  onChangeOpeningPreference: (enabled: boolean) => void;
  hasSync: boolean;
  followButton: ReactNode;
  hint: string;
  syncTools: ReactNode;
  onClose: () => void;
}) {
  return (
    <div className="epub-sheet-layer" role="presentation">
      <button type="button" className="epub-sheet-scrim" aria-label={iosReader ? "Dismiss reader sheet" : "Close"} tabIndex={iosReader ? -1 : undefined} onClick={onClose} />
      <section
        className="epub-sheet"
        ref={sheetRootRef}
        role="dialog"
        aria-modal="true"
        aria-label={sheet === "contents" ? "Contents" : !fullscreen && roomAside ? "Appearance" : "Appearance and sync"}
      >
        <div className="epub-sheet-grabber" aria-hidden="true" />
        {iosReader ? (
          <header className="epub-sheet-heading">
            <h2>{sheet === "contents" ? "Contents" : "Appearance"}</h2>
            <button type="button" className="epub-icon-button" aria-label="Close reader sheet" onClick={onClose}>
              <X size={18} />
            </button>
          </header>
        ) : null}
        {sheet === "contents" ? (
          <>
            {!iosReader ? <h3>Contents</h3> : null}
            <EpubContentsTabs list={highlights} onPicked={onClose}>
              {toc.length === 0 ? (
                <p className="epub-sheet-hint">This book has no table of contents.</p>
              ) : (
                <EpubTocList
                  toc={toc}
                  selectedTocHref={selectedTocHref}
                  onSelectHref={onSelectHref}
                  onPicked={onClose}
                />
              )}
            </EpubContentsTabs>
            {companionSwitcher ? (
              <>
                <h3>Other files</h3>
                {companionSwitcher}
              </>
            ) : null}
          </>
        ) : (
          <>
            {!iosReader ? <h3>Appearance</h3> : null}
            <div className="epub-sheet-row">
              <div className="epub-theme-options" aria-label="Reading theme">
                {READER_THEME_CHOICES.map((choice) => (
                  <button
                    type="button"
                    key={choice}
                    className={readerThemeChoice === choice ? "selected" : ""}
                    aria-pressed={readerThemeChoice === choice}
                    onClick={() => onSelectThemeChoice(choice)}
                    title={choice === "auto" ? `Follows the app: ${readerTheme} right now` : undefined}
                  >
                    {choice}
                  </button>
                ))}
              </div>
            </div>
            <div className="epub-sheet-row">
              <div className="epub-font-controls">
                <button
                  type="button"
                  aria-label="Decrease reader text size"
                  disabled={fontScale <= READER_FONT_SCALE_MIN}
                  onClick={() => onChangeFontScale((size) => Math.max(READER_FONT_SCALE_MIN, size - 10))}
                >
                  <Minus size={15} />
                </button>
                <span aria-label={`Reader text size ${fontScale}%`}>Aa&nbsp; {fontScale}%</span>
                <button
                  type="button"
                  aria-label="Increase reader text size"
                  disabled={fontScale >= READER_FONT_SCALE_MAX}
                  onClick={() => onChangeFontScale((size) => Math.min(READER_FONT_SCALE_MAX, size + 10))}
                >
                  <Plus size={15} />
                </button>
              </div>
            </div>
            {fullscreen && flatSide ? (
              <div className="epub-sheet-row">
                <div className="epub-theme-options" role="group" aria-label="Pages when fully open">
                  {([[false, "One page"], [true, "Two pages"]] as const).map(([enabled, label]) => (
                    <button
                      type="button"
                      key={label}
                      className={flatSpread === enabled ? "selected" : ""}
                      aria-pressed={flatSpread === enabled}
                      onClick={() => onSetFlatSpread(enabled)}
                    >
                      {label}
                    </button>
                  ))}
                </div>
              </div>
            ) : null}
            {fullscreen || !roomAside ? (
              <>
                {!iosReader ? <h3>Reading place</h3> : null}
                {catchUpControls}
              </>
            ) : null}
            {!iosReader ? <h3>When opening</h3> : null}
            <label className="epub-sheet-row epub-starting-place"><span>Starting place</span>
              <select value={openAtListening ? "listening" : "reading"} onChange={(event) => onChangeOpeningPreference(event.target.value === "listening")}>
                <option value="reading">Resume reading</option>
                <option value="listening">Open at listening chapter</option>
              </select>
            </label>
            <p className="epub-sheet-hint">
              {iosReader && !openAtListening
                ? "Opens where you last stopped reading. This setting is saved for your account on this device."
                : "Opens at the beginning of your listening chapter when it is ahead. Your previous page stays available. Follow is controlled separately. Saved for this account on this device."}
            </p>
            {(fullscreen || !roomAside) && (hasSync || syncTools) ? (
              <>
                <h3>Narration</h3>
                {hasSync ? (
                  <>
                    {fullscreen ? <div className="epub-sheet-row">{followButton}</div> : null}
                    <p className="epub-sheet-hint">{hint}</p>
                  </>
                ) : null}
                {syncTools}
              </>
            ) : null}
          </>
        )}
      </section>
    </div>
  );
}

export function EpubReaderRail({
  railRef,
  title,
  toc,
  selectedTocHref,
  isReady,
  onSelectHref,
  highlights,
  onClose
}: {
  railRef: RefObject<HTMLElement | null>;
  title: string;
  toc: FlattenedTocItem[];
  selectedTocHref: string;
  isReady: boolean;
  onSelectHref: (href: string) => void;
  highlights: HighlightListProps;
  onClose?: () => void;
}) {
  return (
    <nav className="epub-rail" aria-label="Contents" ref={railRef}>
      {onClose ? (
        <button type="button" className="epub-rail-back" onClick={onClose} title="Back to the book">
          <ArrowLeft size={15} />
          <span>{title}</span>
        </button>
      ) : (
        <strong className="epub-rail-back">{title}</strong>
      )}
      <h3>Contents</h3>
      <EpubContentsTabs list={highlights}>
        {toc.length === 0 ? (
          <p className="epub-sheet-hint">{isReady ? "This book has no table of contents." : "Opening the book…"}</p>
        ) : (
          <EpubTocList toc={toc} selectedTocHref={selectedTocHref} onSelectHref={onSelectHref} />
        )}
      </EpubContentsTabs>
    </nav>
  );
}

export function EpubReaderAside({
  hasSync,
  follow,
  followState,
  followButton,
  playback,
  onListen,
  chapterLabel,
  pageInfo,
  percent,
  locationLabel,
  catchUpControls,
  syncTools,
  fileUrl
}: {
  hasSync: boolean;
  follow: boolean;
  followState: string;
  followButton: ReactNode;
  playback: EpubPlaybackControls | null;
  onListen?: () => void;
  chapterLabel: string | null;
  pageInfo: string | null;
  percent: number | undefined;
  locationLabel: string;
  catchUpControls: ReactNode;
  syncTools: ReactNode;
  fileUrl?: string;
}) {
  return (
    <aside className="epub-aside" aria-label="Narration and sync">
      {hasSync ? (
        <section className="epub-aside-follow">
          <h3 role="status">{followState}</h3>
          <p>
            {follow
              ? "Turning a page pauses following."
              : "You’re turning pages yourself."}
            {` ${playFromHint()} ${selectHint(false)}`}
          </p>
          {followButton}
        </section>
      ) : null}
      {onListen && !playback ? (
        <button type="button" className="epub-audiobar-listen" onClick={onListen}>
          <Play size={15} />
          <span>Listen while you read</span>
        </button>
      ) : null}
      <section>
        <h3>Your place</h3>
        <p className="epub-aside-place">
          {chapterLabel ? <strong>{chapterLabel}</strong> : null}
          <span>{[pageInfo, Number.isFinite(percent ?? NaN) ? `${locationLabel} of the book` : pageInfo ? null : locationLabel].filter(Boolean).join(" · ")}</span>
        </p>
        {catchUpControls}
      </section>
      {syncTools ? (
        <section>
          <h3>Sync</h3>
          {syncTools}
        </section>
      ) : null}
      {fileUrl ? (
        <a className="epub-aside-file" href={fileUrl} target="_blank" rel="noreferrer">
          <ExternalLink size={13} />
          <span>Open the EPUB file</span>
        </a>
      ) : null}
    </aside>
  );
}
