import { X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { getBookRating, getServerStorageKey, setBookRating, type BookRating } from "./api";
import {
  announceBookRating,
  BOOK_RATING_EVENT,
  pickRatingPromptBook,
  ratingPromptSeenKey,
  readRatingPromptSeen,
  rememberRatingPromptSeen
} from "./bookRating";
import { CoverArt } from "./CoverArt";
import { haptic } from "./native";
import { RatingButtons } from "./RatingButtons";
import type { Book } from "./types";

/** How long the app has to sit still before the card comes up. */
const SETTLE_MS = 1500;
/** A reason to ask lapses once something has been playing this long. */
const PLAYING_LAPSE_MS = 4000;
/** How long "Thanks" stays before the card goes. */
const THANKS_MS = 1100;

function modalOpen() {
  return !!document.querySelector('[aria-modal="true"], dialog[open]');
}

/**
 * After a book is finished, a small card asks how it was: heart, thumbs up or
 * thumbs down. It waits for a quiet moment (the app just opened or came back,
 * or a book just ended, and nothing is playing), asks about the newest finish
 * only, and asks about each book once. It never blocks the screen and can be
 * closed.
 */
export function FinishedBookPrompt({
  books,
  userId,
  enabled,
  quiet,
  playing,
  completedPlaybackBook,
  hasMiniPlayer
}: {
  books: Book[];
  userId: string;
  /** False for demo, device-only and servers without ratings. */
  enabled: boolean;
  /** Nothing playing or starting, and no reader or sheet open. */
  quiet: boolean;
  playing: boolean;
  /** The result of saving natural playback completion. */
  completedPlaybackBook: Book | null;
  hasMiniPlayer: boolean;
}) {
  const [book, setBook] = useState<Book | null>(null);
  const [rating, setRating] = useState<BookRating | null>(null);
  const [thanks, setThanks] = useState(false);
  const [failed, setFailed] = useState(false);
  const [dragY, setDragY] = useState(0);
  const dragStartY = useRef<number | null>(null);
  const [armed, setArmed] = useState(true);
  const consumedCompletion = useRef<Book | null>(null);
  const savedElsewhere = useRef(new Set<string>());
  const askedThisSession = useRef(new Set<string>());
  // Read when the server answers, which can be after the effect below has
  // moved on: disarming must not cancel the question already being asked.
  const quietRef = useRef(quiet);
  quietRef.current = quiet;

  const unmounted = useRef(new AbortController());
  useEffect(() => {
    const controller = new AbortController();
    unmounted.current = controller;
    return () => controller.abort();
  }, []);

  useEffect(() => {
    const onVisible = () => {
      if (document.visibilityState === "visible") setArmed(true);
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, []);

  useEffect(() => {
    const follow = (event: Event) => {
      if (!(event instanceof CustomEvent)) return;
      const change: unknown = event.detail;
      if (typeof change !== "object" || change === null
        || !("bookId" in change) || typeof change.bookId !== "string"
        || !("rating" in change)) return;
      if (change.rating === null) {
        savedElsewhere.current.delete(change.bookId);
        return;
      }
      savedElsewhere.current.add(change.bookId);
      if (book?.id === change.bookId && rating === null) {
        setDragY(0);
        dragStartY.current = null;
        setBook(null);
      }
    };
    window.addEventListener(BOOK_RATING_EVENT, follow);
    return () => window.removeEventListener(BOOK_RATING_EVENT, follow);
  }, [book, rating]);

  // Opening the app into playback, or the next book in Up Next starting, uses
  // up the reason to ask: a later pause in the middle of a book is not one.
  useEffect(() => {
    if (!armed || !playing) return;
    const timer = window.setTimeout(() => setArmed(false), PLAYING_LAPSE_MS);
    return () => window.clearTimeout(timer);
  }, [armed, playing]);

  useEffect(() => {
    const completion = completedPlaybackBook === consumedCompletion.current ? null : completedPlaybackBook;
    if ((!armed && !completion) || !enabled || !quiet || book || books.length === 0) return;
    const timer = window.setTimeout(() => {
      setArmed(false);
      if (completion) consumedCompletion.current = completion;
      const seenKey = ratingPromptSeenKey(getServerStorageKey(), userId);
      const seen = readRatingPromptSeen(seenKey);
      askedThisSession.current.forEach((id) => seen.add(id));
      const candidate = pickRatingPromptBook(completion ? [completion] : books, { nowMs: Date.now(), seen });
      if (!candidate) return;
      askedThisSession.current.add(candidate.id);
      const signal = unmounted.current.signal;
      // Asking the server also keeps an older one, without ratings, silent.
      getBookRating(candidate.id, signal)
        .then((existing) => {
          if (signal.aborted) return;
          if (existing !== null || savedElsewhere.current.has(candidate.id)) {
            rememberRatingPromptSeen(seenKey, candidate.id);
            return;
          }
          // Something else took the screen meanwhile; ask on a later launch.
          if (!quietRef.current || modalOpen()) return;
          rememberRatingPromptSeen(seenKey, candidate.id);
          setRating(null);
          setFailed(false);
          setThanks(false);
          setBook(candidate);
        })
        .catch(() => undefined);
    }, SETTLE_MS);
    return () => window.clearTimeout(timer);
  }, [armed, enabled, quiet, book, books, userId, completedPlaybackBook]);

  // Starting a book puts the question away; it was already asked once.
  useEffect(() => {
    if (playing) setBook(null);
  }, [playing]);

  useEffect(() => {
    if (!thanks) return;
    const timer = window.setTimeout(() => setBook(null), THANKS_MS);
    return () => window.clearTimeout(timer);
  }, [thanks]);

  if (!book) return null;
  const shown = book;

  function choose(next: BookRating) {
    haptic("light");
    setRating(next);
    setFailed(false);
    setBookRating(shown.id, next)
      .then(() => {
        announceBookRating({ bookId: shown.id, rating: next });
        setThanks(true);
      })
      .catch(() => {
        setRating(null);
        setFailed(true);
      });
  }

  function dismiss() {
    setDragY(0);
    dragStartY.current = null;
    setBook(null);
  }

  return createPortal(
    <aside
      className={`rating-prompt${hasMiniPlayer ? " above-mini-player" : ""}${thanks ? " is-saved" : ""}${dragY > 0 ? " is-dragging" : ""}`}
      aria-label={`Rate ${shown.title}`}
      style={dragY > 0 ? { transform: `translateY(${dragY}px)`, opacity: Math.max(0.25, 1 - dragY / 110) } : undefined}
      onKeyDown={(event) => {
        if (event.key === "Escape") dismiss();
      }}
      onTouchStart={(event) => {
        if (event.touches.length === 1) dragStartY.current = event.touches[0].clientY;
      }}
      onTouchMove={(event) => {
        if (dragStartY.current === null || event.touches.length !== 1) return;
        const delta = event.touches[0].clientY - dragStartY.current;
        if (delta > 0) setDragY(Math.min(delta, 96));
      }}
      onTouchEnd={() => {
        if (dragY > 36) {
          haptic("light");
          dismiss();
        } else {
          setDragY(0);
          dragStartY.current = null;
        }
      }}
      onTouchCancel={() => {
        setDragY(0);
        dragStartY.current = null;
      }}
    >
      <div className="rating-prompt-main">
        <span className="rating-prompt-cover">
          <CoverArt book={shown} size="small" />
        </span>
        <div className="rating-prompt-heading">
          <p className="rating-prompt-kicker" role={thanks ? "status" : undefined}>
            {thanks ? "Saved · Thanks" : "You finished"}
          </p>
          <p className="rating-prompt-title">{shown.title}</p>
        </div>
        <div className="rating-prompt-actions">
          <RatingButtons value={rating} onChoose={choose} size={17} disabled={rating !== null && !failed} />
        </div>
        <button type="button" className="rating-prompt-close" aria-label="Close" onClick={dismiss}>
          <X size={15} aria-hidden="true" />
        </button>
      </div>
      {failed ? <p className="rating-prompt-error" role="alert">That didn't save. Try again.</p> : null}
    </aside>,
    document.body
  );
}
