import { hasYear } from "./wrappedSeason";
import { Pause, Play, RotateCcw, Share2, Volume2, VolumeX, X } from "lucide-react";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type PointerEvent as ReactPointerEvent,
  type ReactNode
} from "react";
import { getWrapped, mediaUrl } from "./api";
import { containModalFocus } from "./modalFocus";
import { pauseBookForOverlay, useImmersiveOverlay } from "./immersiveOverlay";
import { ApiError } from "./apiError";
import { displayCoverPath, thumbCoverPath } from "./bookCover";
import { makeCoverPicture } from "./coverPicture";
import { getDemoBooks, isDemoMode } from "./demo";
import { countLabel, errorMessage } from "./formatting";
import type { AuthUser, Book } from "./types";
import {
  biggestMonth,
  bookOfTheYear,
  bookOfTheYearKicker,
  bookOfTheYearStats,
  demoWrapped,
  DETAIL_SLIDES,
  detailsNote,
  durationLabel,
  fastestFinishLine,
  fastestFinishWorthASlide,
  favoriteWeekday,
  finishedWall,
  GENRE_THEMES,
  hourLabel,
  listeningPersona,
  measuredSinceLabel,
  minutesComparison,
  minutesOf,
  cssColour,
  prefersReducedMotion,
  pullLine,
  rankedBooks,
  MONTH_INITIALS,
  namedGenreThemes,
  PALETTES,
  shortDate,
  topGenreLabel,
  wholeNumber,
  wrappedSlides,
  type GenreThemeName,
  type WrappedFinish,
  type WrappedSlide,
  type WrappedSummary
} from "./wrappedModel";
import { createWrappedRenderer, type WrappedRenderer } from "./wrappedGl";
import WrappedShareSheet from "./WrappedShareSheet";
import { shareCardForSlide, shareCardsFor, type ShareCardKind } from "./wrappedShare";
import { moodForSlide, readMusicMuted, WrappedMusic, writeMusicMuted } from "./wrappedMusic";
import "./wrapped.css";

type WrappedProps = {
  user: AuthUser;
  books: Book[];
  onClose: () => void;
  /** The year to open on; the server picks one when this is absent. */
  initialYear?: number;
  /** A summary already loaded, so the story starts without waiting. */
  initialSummary?: WrappedSummary;
};

/**
 * A cover as a same-origin data URL. The backdrop uploads it as a texture and
 * the share card draws it, and both refuse pixels from another origin.
 */
async function coverDataUrl(books: Book[], bookId: string, title: string, coverArtUrl: string | undefined, signal: AbortSignal) {
  const known = books.find((book) => book.id === bookId);
  if (!known && !coverArtUrl) return null;
  const book = known ?? ({ id: bookId, title, coverArtUrl } as Book);
  const cover = await makeCoverPicture(book, signal).catch(() => null);
  return cover?.picture.image ?? null;
}

function CountUp({ value, format = wholeNumber, durationMs = 1600 }: { value: number; format?: (value: number) => string; durationMs?: number }) {
  const [shown, setShown] = useState(() => (prefersReducedMotion() ? value : 0));
  useEffect(() => {
    if (prefersReducedMotion()) {
      setShown(value);
      return;
    }
    let frame = 0;
    const start = performance.now();
    const tick = (now: number) => {
      const t = Math.min(1, (now - start) / durationMs);
      setShown(value * (1 - (1 - t) ** 4));
      if (t < 1) frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [value, durationMs]);
  return <span className="wrapped-count">{format(shown)}</span>;
}

function Cover({ url, title, className = "" }: { url?: string; title: string; className?: string }) {
  const [failed, setFailed] = useState(false);
  if (!url || failed) {
    return (
      <span className={`wrapped-cover wrapped-cover-blank ${className}`} aria-hidden="true">
        <span>{title.slice(0, 1)}</span>
      </span>
    );
  }
  // Only the small rows and tiles pass a class; the bare cover is the hero.
  const source = className ? thumbCoverPath(url) : displayCoverPath(url);
  return <img className={`wrapped-cover ${className}`} src={url.startsWith("data:") ? url : mediaUrl(source)} alt="" onError={() => setFailed(true)} />;
}

function Line({ children, delay = 0, className = "" }: { children: ReactNode; delay?: number; className?: string }) {
  return (
    <div className={`wrapped-line ${className}`} style={{ "--delay": `${delay}ms` } as CSSProperties}>
      {children}
    </div>
  );
}

function ListeningClock({ hours }: { hours: number[] }) {
  const peak = Math.max(...hours, 1);
  return (
    <svg className="wrapped-clock" viewBox="-110 -110 220 220" role="img" aria-label="Listening by hour of day">
      <circle r="34" className="wrapped-clock-face" />
      {hours.map((seconds, hour) => {
        const angle = (hour / 24) * Math.PI * 2 - Math.PI / 2;
        const length = 8 + (seconds / peak) * 62;
        const x1 = Math.cos(angle) * 40;
        const y1 = Math.sin(angle) * 40;
        const x2 = Math.cos(angle) * (40 + length);
        const y2 = Math.sin(angle) * (40 + length);
        return (
          <line
            key={hour}
            x1={x1}
            y1={y1}
            x2={x2}
            y2={y2}
            className="wrapped-clock-bar"
            style={{ "--delay": `${300 + hour * 40}ms` } as CSSProperties}
          />
        );
      })}
      {[0, 6, 12, 18].map((hour) => {
        const angle = (hour / 24) * Math.PI * 2 - Math.PI / 2;
        return (
          <text key={hour} x={Math.cos(angle) * 22} y={Math.sin(angle) * 22 + 3} className="wrapped-clock-label">
            {hour === 0 ? "12a" : hour === 12 ? "12p" : hour < 12 ? `${hour}a` : `${hour - 12}p`}
          </text>
        );
      })}
    </svg>
  );
}

function MonthBars({ months }: { months: number[] }) {
  const peak = Math.max(...months, 1);
  return (
    <div className="wrapped-months" aria-hidden="true">
      {months.map((seconds, month) => (
        <div key={month} className="wrapped-month">
          <span style={{ "--fill": `${Math.max(4, (seconds / peak) * 100)}%`, "--delay": `${400 + month * 60}ms` } as CSSProperties} />
          <small>{MONTH_INITIALS[month]}</small>
        </div>
      ))}
    </div>
  );
}

/**
 * A title set letter by letter, so each genre can animate its own way: the
 * horror title flickers, the comedy one bounces, and so on.
 */
function GenreTitle({ text }: { text: string }) {
  let index = 0;
  return (
    <span className="wrapped-genre-title">
      <span className="sr-only">{text}</span>
      <span aria-hidden="true">
        {text.split(" ").map((word, wordIndex) => (
          <span key={wordIndex} className="wrapped-genre-word">
            {[...word].map((letter) => {
              const at = index++;
              return (
                <span key={at} className="wrapped-letter" style={{ "--i": at } as CSSProperties}>
                  {letter}
                </span>
              );
            })}
          </span>
        ))}
      </span>
    </span>
  );
}

function GenreOfTheYear({ theme, summary }: { theme: GenreThemeName; summary: WrappedSummary }) {
  const themes = namedGenreThemes(summary);
  const top = themes.find((entry) => entry.theme === theme);
  const look = GENRE_THEMES[theme];
  const others = themes.filter((entry) => entry.theme !== theme).slice(0, 3).map((entry) => GENRE_THEMES[entry.theme].label.toLowerCase());
  return (
    <div className={`wrapped-slide wrapped-genre-year wrapped-theme-${theme}`}>
      <Line className="wrapped-kicker">Your genre of the year</Line>
      <Line delay={250}><GenreTitle text={look.label} /></Line>
      <Line delay={1500} className="wrapped-lede">{look.line}</Line>
      {top ? (
        <Line delay={1900} className="wrapped-footnote">
          {durationLabel(top.seconds)} of it, across {countLabel(top.books, "book")}.
        </Line>
      ) : null}
      {others.length ? (
        <Line delay={2300} className="wrapped-footnote">
          Then {others.length === 1 ? others[0] : `${others.slice(0, -1).join(", ")} and ${others[others.length - 1]}`}.
        </Line>
      ) : null}
    </div>
  );
}

function SlideBody({ slide, summary, user, covers }: { slide: WrappedSlide; summary: WrappedSummary; user: AuthUser; covers: Record<string, string> }) {
  const pick = bookOfTheYear(summary);
  const persona = listeningPersona(summary.hourSeconds);
  switch (slide.kind) {
    case "intro":
      return (
        <div className="wrapped-slide wrapped-intro">
          <Line className="wrapped-kicker">OperaLibre Wrapped</Line>
          <Line delay={250} className="wrapped-giant">{summary.year}</Line>
          <Line delay={600} className="wrapped-lede">{user.username}, here’s what your ears were up to.</Line>
          <Line delay={1100} className="wrapped-hint">Tap to continue</Line>
        </div>
      );
    case "empty":
      return (
        <div className="wrapped-slide">
          <Line className="wrapped-display">Quiet year.</Line>
          <Line delay={400} className="wrapped-lede">
            There’s no listening on record for {summary.year} yet. Press play on something and come back.
          </Line>
        </div>
      );
    case "minutes": {
      const since = measuredSinceLabel(summary);
      return (
        <div className="wrapped-slide">
          <Line className="wrapped-kicker">You listened for</Line>
          <Line delay={200} className="wrapped-giant"><CountUp value={minutesOf(summary.totalSeconds)} /></Line>
          <Line delay={400} className="wrapped-display-sm">minutes{since ? ` ${since}` : ""}</Line>
          <Line delay={1400} className="wrapped-lede">{minutesComparison(summary.totalSeconds)}</Line>
        </div>
      );
    }
    case "topBook": {
      if (!pick) return null;
      const top = pick.book;
      return (
        <div className="wrapped-slide wrapped-top-book">
          <Line className="wrapped-kicker">{bookOfTheYearKicker(pick)}</Line>
          <Line delay={200}>
            <div className="wrapped-hero-cover">
              <Cover url={covers[top.bookId] ?? top.coverArtUrl} title={top.title} />
            </div>
          </Line>
          <Line delay={700} className="wrapped-display">{top.title}</Line>
          {top.author ? <Line delay={850} className="wrapped-lede">{top.author}</Line> : null}
          <Line delay={1200} className="wrapped-stat-row">
            {bookOfTheYearStats(pick).map((stat) => <span key={stat}>{stat}</span>)}
          </Line>
        </div>
      );
    }
    case "pullBooks": {
      const pulled = summary.pullBooks ?? [];
      return (
        <div className="wrapped-slide">
          <Line className="wrapped-kicker">The ones you couldn't put down</Line>
          <ol className={`wrapped-ranking ${pulled.length > 5 ? "is-long" : ""}`}>
            {pulled.map((book, index) => (
              <li key={book.bookId} className="wrapped-line" style={{ "--delay": `${250 + index * 140}ms` } as CSSProperties}>
                <span className="wrapped-rank">{index + 1}</span>
                <Cover url={covers[book.bookId] ?? book.coverArtUrl} title={book.title} className="wrapped-cover-sm" />
                <span className="wrapped-ranking-text">
                  <strong>{book.title}</strong>
                  <small>{pullLine(book)}</small>
                </span>
              </li>
            ))}
          </ol>
        </div>
      );
    }
    case "topBooks":
      return (
        <div className="wrapped-slide">
          <Line className="wrapped-kicker">Where your hours went</Line>
          <ol className="wrapped-ranking">
            {summary.topBooks.map((book, index) => (
              <li key={book.bookId} className="wrapped-line" style={{ "--delay": `${250 + index * 180}ms` } as CSSProperties}>
                <span className="wrapped-rank">{index + 1}</span>
                <Cover url={covers[book.bookId] ?? book.coverArtUrl} title={book.title} className="wrapped-cover-sm" />
                <span className="wrapped-ranking-text">
                  <strong>{book.title}</strong>
                  <small>{durationLabel(book.seconds)}{book.author ? ` · ${book.author}` : ""}</small>
                </span>
              </li>
            ))}
          </ol>
        </div>
      );
    case "fastest": {
      const fastest = fastestFinishWorthASlide(summary);
      if (!fastest) return null;
      return (
        <div className="wrapped-slide wrapped-top-book">
          <Line className="wrapped-kicker">Your fastest finish</Line>
          <Line delay={200}>
            <div className="wrapped-hero-cover">
              <Cover url={covers[fastest.bookId] ?? fastest.coverArtUrl} title={fastest.title} />
            </div>
          </Line>
          <Line delay={700} className="wrapped-display">{fastest.title}</Line>
          {fastest.author ? <Line delay={850} className="wrapped-lede">{fastest.author}</Line> : null}
          <Line delay={1200} className="wrapped-lede">{fastestFinishLine(fastest)}</Line>
        </div>
      );
    }
    case "author": {
      const author = summary.topAuthors[0];
      return (
        <div className="wrapped-slide">
          <Line className="wrapped-kicker">Your most-heard author</Line>
          <Line delay={300} className="wrapped-display wrapped-name">{author.name}</Line>
          <Line delay={900} className="wrapped-lede">
            {durationLabel(author.seconds)} across {countLabel(author.books, "book")}.
          </Line>
          {summary.topAuthors.length > 1 ? (
            <Line delay={1300} className="wrapped-runners">
              {summary.topAuthors.slice(1, 4).map((entry) => <span key={entry.name}>{entry.name}</span>)}
            </Line>
          ) : null}
          {summary.distinctAuthors > 1 ? (
            <Line delay={1600} className="wrapped-footnote">{summary.distinctAuthors} authors in all.</Line>
          ) : null}
        </div>
      );
    }
    case "narrator": {
      const narrator = summary.topNarrators[0];
      return (
        <div className="wrapped-slide">
          <Line className="wrapped-kicker">The voice you heard most</Line>
          <Line delay={300} className="wrapped-display wrapped-name">{narrator.name}</Line>
          <Line delay={900} className="wrapped-lede">
            {durationLabel(narrator.seconds)} of their voice, over {countLabel(narrator.books, "book")}.
          </Line>
        </div>
      );
    }
    case "genres": {
      if (slide.theme) return <GenreOfTheYear theme={slide.theme} summary={summary} />;
      const peak = summary.topGenres[0].seconds;
      return (
        <div className="wrapped-slide">
          <Line className="wrapped-kicker">What you were into</Line>
          <div className="wrapped-genres">
            {summary.topGenres.map((genre, index) => (
              <span
                key={genre.name}
                className="wrapped-genre wrapped-line"
                style={{ "--delay": `${300 + index * 200}ms`, "--size": `${0.9 + (genre.seconds / peak) * 1.4}` } as CSSProperties}
              >
                {genre.name}
              </span>
            ))}
          </div>
        </div>
      );
    }
    case "clock":
      return (
        <div className="wrapped-slide">
          <Line className="wrapped-kicker">Your listening clock</Line>
          <Line delay={150}><ListeningClock hours={summary.hourSeconds} /></Line>
          {persona ? (
            <>
              <Line delay={1300} className="wrapped-display-sm">You’re {/^[AEIOU]/.test(persona.name) ? "an" : "a"} {persona.name}</Line>
              <Line delay={1600} className="wrapped-lede">{persona.line} Peak hour: {hourLabel(persona.peakHour)}.</Line>
            </>
          ) : null}
        </div>
      );
    case "rhythm": {
      const weekday = favoriteWeekday(summary.weekdaySeconds);
      const month = biggestMonth(summary.monthSeconds);
      return (
        <div className="wrapped-slide">
          <Line className="wrapped-kicker">You pressed play on</Line>
          <Line delay={200} className="wrapped-giant"><CountUp value={summary.activeDays} /></Line>
          <Line delay={350} className="wrapped-display-sm">different days</Line>
          <Line delay={700}><MonthBars months={summary.monthSeconds} /></Line>
          <Line delay={1500} className="wrapped-facts">
            {summary.longestStreakDays > 1 ? <span><strong>{summary.longestStreakDays}</strong> day streak</span> : null}
            {summary.biggestDay ? <span><strong>{durationLabel(summary.biggestDay.seconds)}</strong> on {shortDate(summary.biggestDay.date)}</span> : null}
            {weekday ? <span><strong>{weekday}s</strong> were your day</span> : null}
            {month ? <span><strong>{month}</strong> was your month</span> : null}
          </Line>
        </div>
      );
    }
    case "speed": {
      const speed = summary.speed!;
      const faster = speed.savedSeconds > 0;
      return (
        <div className="wrapped-slide">
          <Line className="wrapped-kicker">{faster ? "Pedal down" : "No rush"}</Line>
          <Line delay={200} className="wrapped-giant">
            <CountUp value={speed.average} format={(value) => `${value.toFixed(2)}×`} />
          </Line>
          <Line delay={500} className="wrapped-display-sm">average speed</Line>
          <Line delay={1200} className="wrapped-lede">
            {faster
              ? `That bought you back ${durationLabel(speed.savedSeconds)}.`
              : `You gave the story an extra ${durationLabel(-speed.savedSeconds)}.`}
          </Line>
        </div>
      );
    }
    case "finished":
      return (
        <div className="wrapped-slide">
          <Line className="wrapped-kicker">You reached the last chapter of</Line>
          <Line delay={200} className="wrapped-giant"><CountUp value={summary.finished.length} durationMs={1000} /></Line>
          <Line delay={350} className="wrapped-display-sm">book{summary.finished.length === 1 ? "" : "s"}</Line>
          <FinishedWall finished={summary.finished} covers={covers} />
          {summary.rereads > 0 ? (
            <Line delay={1800} className="wrapped-footnote">Plus {countLabel(summary.rereads, "re-read")}.</Line>
          ) : null}
        </div>
      );
    case "summary":
      return <SummaryCard summary={summary} user={user} covers={covers} />;
  }
}

function FinishedWall({ finished, covers }: { finished: WrappedFinish[]; covers: Record<string, string> }) {
  const { books, more } = finishedWall(finished);
  const delay = (index: number) => ({ "--delay": `${700 + index * 70}ms` } as CSSProperties);
  return (
    <div className="wrapped-wall">
      {books.map((book, index) => (
        <span key={book.bookId} className="wrapped-line" style={delay(index)} title={book.title}>
          <Cover url={covers[book.bookId] ?? book.coverArtUrl} title={book.title} className="wrapped-cover-sm" />
        </span>
      ))}
      {more > 0 ? (
        <span className="wrapped-line wrapped-wall-more" style={delay(books.length)}>+{more}</span>
      ) : null}
    </div>
  );
}

function SummaryCard({ summary, user, covers }: { summary: WrappedSummary; user: AuthUser; covers: Record<string, string> }) {
  const top = bookOfTheYear(summary)?.book;
  const ranked = rankedBooks(summary);
  const persona = listeningPersona(summary.hourSeconds);
  return (
    <div className="wrapped-slide wrapped-summary">
      <Line className="wrapped-card">
        <header>
          <span>{user.username}</span>
          <strong>{summary.year}</strong>
        </header>
        {top ? (
          <div className="wrapped-card-hero">
            <Cover url={covers[top.bookId] ?? top.coverArtUrl} title={top.title} />
          </div>
        ) : null}
        <dl>
          <div>
            <dt>Minutes</dt>
            <dd>{wholeNumber(minutesOf(summary.totalSeconds))}</dd>
          </div>
          <div>
            <dt>Finished</dt>
            <dd>{summary.finished.length}</dd>
          </div>
          {summary.topAuthors[0] ? (
            <div className="wrapped-card-wide">
              <dt>Top author</dt>
              <dd>{summary.topAuthors[0].name}</dd>
            </div>
          ) : null}
          {topGenreLabel(summary) ? (
            <div className="wrapped-card-wide">
              <dt>Top genre</dt>
              <dd>{topGenreLabel(summary)}</dd>
            </div>
          ) : null}
          {persona ? (
            <div className="wrapped-card-wide">
              <dt>Listening type</dt>
              <dd>{persona.name}</dd>
            </div>
          ) : null}
        </dl>
        {ranked.length > 1 ? (
          <ol>
            {ranked.slice(0, 5).map((book) => <li key={book.bookId}>{book.title}</li>)}
          </ol>
        ) : null}
      </Line>
    </div>
  );
}

export default function Wrapped({ user, books, onClose, initialYear, initialSummary }: WrappedProps) {
  const demo = isDemoMode();
  const [year, setYear] = useState<number | undefined>(initialSummary?.year ?? initialYear);
  const [summary, setSummary] = useState<WrappedSummary | null>(initialSummary ?? null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [index, setIndex] = useState(0);
  const [paused, setPaused] = useState(false);
  const [covers, setCovers] = useState<Record<string, string>>({});
  const [shareCard, setShareCard] = useState<ShareCardKind | null>(null);
  const shareOpen = useRef(false);
  shareOpen.current = shareCard !== null;
  const [hasGl, setHasGl] = useState(true);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const rendererRef = useRef<WrappedRenderer | null>(null);
  const holdTimer = useRef<number | null>(null);
  const held = useRef(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const reducedMotion = useMemo(prefersReducedMotion, []);
  // The story covers the whole screen, so the native tab bar steps aside.
  useImmersiveOverlay(true);
  const [muted, setMuted] = useState(readMusicMuted);
  const musicRef = useRef<WrappedMusic | null>(null);

  // The soundtrack starts with the story. The kick drum pumps the backdrop.
  useEffect(() => {
    const music = WrappedMusic.start(user.id, readMusicMuted(), (strength) => rendererRef.current?.beat(strength));
    musicRef.current = music;
    if (music && !readMusicMuted()) pauseBookForOverlay();
    return () => {
      music?.dispose();
      musicRef.current = null;
    };
  }, [user.id]);

  const toggleMuted = () => {
    const next = !muted;
    setMuted(next);
    writeMusicMuted(next);
    musicRef.current?.setMuted(next);
    if (!next) pauseBookForOverlay();
  };

  useEffect(() => {
    if (initialSummary && year === initialSummary.year) {
      // Coming back to the year the invitation already loaded.
      setSummary(initialSummary);
      setIndex(0);
      setError(null);
      return;
    }
    let cancelled = false;
    setError(null);
    const load = demo
      ? Promise.resolve(demoWrapped(getDemoBooks(), year ?? new Date().getFullYear()))
      : getWrapped(year);
    load
      .then((next) => {
        if (cancelled) return;
        setSummary(next);
        setIndex(0);
      })
      .catch((reason) => {
        if (cancelled) return;
        setError(
          reason instanceof ApiError && reason.status === 404
            ? "This server needs an update before it can show your year."
            : errorMessage(reason, "Could not load your year.")
        );
      });
    return () => {
      cancelled = true;
    };
  }, [attempt, demo, initialSummary, year]);

  // Covers become same-origin images the backdrop can sample.
  useEffect(() => {
    if (!summary) return;
    const controller = new AbortController();
    const wanted = new Map<string, { title: string; coverArtUrl?: string }>();
    // The first five feed the top books share card; the first, the backdrop.
    for (const book of summary.topBooks.slice(0, 5)) wanted.set(book.bookId, book);
    for (const book of summary.pullBooks ?? []) wanted.set(book.bookId, book);
    if (summary.fastestFinish) wanted.set(summary.fastestFinish.bookId, summary.fastestFinish);
    for (const book of summary.finished.slice(-1)) wanted.set(book.bookId, book);
    for (const [bookId, book] of wanted) {
      void coverDataUrl(books, bookId, book.title, book.coverArtUrl, controller.signal).then((url) => {
        if (url && !controller.signal.aborted) setCovers((current) => ({ ...current, [bookId]: url }));
      });
    }
    return () => controller.abort();
  }, [books, summary]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const renderer = createWrappedRenderer(canvas, { reducedMotion });
    rendererRef.current = renderer;
    setHasGl(renderer !== null);
    return () => {
      renderer?.dispose();
      rendererRef.current = null;
    };
  }, [reducedMotion]);

  const slides = useMemo(() => (summary ? wrappedSlides(summary) : []), [summary]);
  const slide = slides[Math.min(index, slides.length - 1)];

  const slideCover = useMemo(() => {
    if (!summary || !slide) return null;
    if (slide.kind === "topBook" || slide.kind === "summary") return covers[bookOfTheYear(summary)?.book.bookId ?? ""] ?? null;
    if (slide.kind === "fastest") return covers[summary.fastestFinish?.bookId ?? ""] ?? null;
    if (slide.kind === "finished") return covers[summary.finished[summary.finished.length - 1]?.bookId ?? ""] ?? null;
    return null;
  }, [covers, slide, summary]);

  useEffect(() => {
    if (!slide) return;
    rendererRef.current?.show(slide.scene, slide.palette, slideCover);
    rendererRef.current?.pulse();
  }, [slide, slideCover]);

  useEffect(() => {
    if (slide) musicRef.current?.setMood(moodForSlide(slide));
  }, [slide]);

  const closeRef = useRef(onClose);
  useLayoutEffect(() => {
    closeRef.current = onClose;
  });
  useLayoutEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    // Keeps Tab inside the story, closes on Escape, and returns focus to the opener.
    const release = containModalFocus(root, () => closeRef.current());
    // Arrow keys and Space drive the story, so the story itself takes focus.
    root.focus();
    return release;
  }, []);

  const advance = useCallback((step: number) => {
    setIndex((current) => {
      const next = current + step;
      if (next < 0) return 0;
      if (next >= slides.length) return slides.length - 1;
      return next;
    });
  }, [slides.length]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (shareOpen.current) return;
      if (event.key === "ArrowRight") advance(1);
      else if (event.key === "ArrowLeft") advance(-1);
      else if (event.key === " ") {
        event.preventDefault();
        setPaused((value) => !value);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [advance]);

  const onPointerDown = () => {
    // A browser that held the soundtrack back lets it start on this tap.
    if (musicRef.current && !musicRef.current.running && !muted) musicRef.current.resume();
    held.current = false;
    holdTimer.current = window.setTimeout(() => {
      held.current = true;
      setPaused(true);
    }, 280);
  };
  const onPointerUp = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (holdTimer.current) window.clearTimeout(holdTimer.current);
    if (held.current) {
      held.current = false;
      setPaused(false);
      return;
    }
    const bounds = event.currentTarget.getBoundingClientRect();
    advance(event.clientX - bounds.left < bounds.width * 0.3 ? -1 : 1);
  };
  const onPointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const bounds = event.currentTarget.getBoundingClientRect();
    rendererRef.current?.pointer(
      ((event.clientX - bounds.left) / bounds.width - 0.5) * 2,
      -((event.clientY - bounds.top) / bounds.height - 0.5) * 2
    );
  };

  const openShare = (card: ShareCardKind) => {
    setPaused(true);
    setShareCard(card);
    // Hidden under the sheet, the story's backdrop need not keep drawing.
    rendererRef.current?.setPaused(true);
  };
  const closeShare = () => {
    setShareCard(null);
    setPaused(false);
    rendererRef.current?.setPaused(false);
    // The sheet plays each card's own music; the story takes its slide's back.
    if (slide) musicRef.current?.setMood(moodForSlide(slide));
  };

  const palette = slide ? PALETTES[slide.palette] : PALETTES.ember;
  const style = {
    "--wrapped-deep": cssColour(palette[0]),
    "--wrapped-mid": cssColour(palette[1]),
    "--wrapped-bright": cssColour(palette[2])
  } as CSSProperties;
  // The year on screen is always offered, even when it holds no history.
  const years = summary
    ? [...new Set([summary.year, ...summary.availableYears])].sort((a, b) => b - a)
    : [];
  const last = slide?.kind === "summary" || slide?.kind === "empty";

  return (
    <div
      ref={rootRef}
      className={`wrapped${hasGl ? "" : " wrapped-no-gl"}${paused ? " wrapped-paused" : ""}`}
      style={style}
      role="dialog"
      aria-modal="true"
      aria-label={`Your ${summary?.year ?? ""} in audiobooks`}
      tabIndex={-1}
    >
      <canvas ref={canvasRef} className="wrapped-canvas" aria-hidden="true" />
      <div className="wrapped-top">
        <div className="wrapped-progress" aria-hidden="true">
          {slides.map((entry, position) => (
            <span key={`${summary?.year}-${position}`} className={position < index ? "done" : position === index ? "active" : ""}>
              <i
                style={{ animationDuration: `${entry.duration}ms` }}
                onAnimationEnd={() => {
                  if (position === index && position < slides.length - 1) advance(1);
                }}
              />
            </span>
          ))}
        </div>
        <div className="wrapped-controls">
          {years.length > 1 ? (
            <select
              className="wrapped-year"
              aria-label="Year"
              value={year ?? summary?.year}
              onChange={(event) => setYear(Number(event.target.value))}
            >
              {years.map((option) => <option key={option} value={option}>{option}</option>)}
            </select>
          ) : null}
          {summary && slide && hasYear(summary) ? (
            <button type="button" onClick={() => openShare(shareCardForSlide(slide.kind, shareCardsFor(summary)))} aria-label="Share">
              <Share2 size={18} />
            </button>
          ) : null}
          <button type="button" onClick={toggleMuted} aria-label={muted ? "Turn music on" : "Turn music off"} aria-pressed={!muted}>
            {muted ? <VolumeX size={18} /> : <Volume2 size={18} />}
          </button>
          <button type="button" onClick={() => setPaused((value) => !value)} aria-label={paused ? "Play" : "Pause"}>
            {paused ? <Play size={18} /> : <Pause size={18} />}
          </button>
          <button type="button" onClick={onClose} aria-label="Close">
            <X size={20} />
          </button>
        </div>
      </div>

      <div
        className="wrapped-stage"
        onPointerDown={onPointerDown}
        onPointerUp={onPointerUp}
        onPointerCancel={() => holdTimer.current && window.clearTimeout(holdTimer.current)}
        onPointerMove={onPointerMove}
      >
        {error ? (
          <div className="wrapped-slide">
            <p className="wrapped-lede" role="alert">{error}</p>
            <button
              type="button"
              className="wrapped-retry"
              onPointerDown={(event) => event.stopPropagation()}
              onPointerUp={(event) => event.stopPropagation()}
              onClick={() => setAttempt((value) => value + 1)}
            >
              Try again
            </button>
          </div>
        ) : !summary || !slide ? (
          <div className="wrapped-slide">
            <p className="wrapped-hint">Adding up your year…</p>
          </div>
        ) : (
          <div key={`${summary.year}-${index}`} className="wrapped-slide-frame" aria-live="polite">
            <SlideBody slide={slide} summary={summary} user={user} covers={covers} />
            {DETAIL_SLIDES.has(slide.kind) && detailsNote(summary) ? (
              <p className="wrapped-footnote wrapped-details-note">{detailsNote(summary)}</p>
            ) : null}
          </div>
        )}
      </div>

      {last && summary && hasYear(summary) ? (
        <div className="wrapped-actions">
          <button type="button" onClick={() => openShare("year")}>
            <Share2 size={18} />
            <span>Share</span>
          </button>
          <button type="button" onClick={() => { setIndex(0); setPaused(false); }}>
            <RotateCcw size={18} />
            <span>Replay</span>
          </button>
        </div>
      ) : null}
      {shareCard && summary ? (
        <WrappedShareSheet
          summary={summary}
          username={user.username}
          covers={covers}
          initialCard={shareCard}
          music={musicRef.current}
          onClose={closeShare}
        />
      ) : null}
    </div>
  );
}
