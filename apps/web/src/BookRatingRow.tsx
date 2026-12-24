import { useLayoutEffect, useRef, useState } from "react";
import { expectedBookRating, getBookRating, setBookRating, type BookRating } from "./api";
import { isMissingRoute } from "./apiError";
import { announceBookRating, BOOK_RATING_EVENT, type BookRatingChange } from "./bookRating";
import { haptic } from "./native";
import { RatingButtons } from "./RatingButtons";

/**
 * How a finished book was, in one tap. The year in review puts loved books
 * first. Shown at once with the last rating seen, since the answer can take a
 * while on a slow connection; an older server without ratings hides it again.
 */
export default function BookRatingRow({ bookId, title }: { bookId: string; title: string }) {
  const [rating, setRating] = useState<BookRating | null>(() => expectedBookRating(bookId).rating);
  const [available, setAvailable] = useState(() => expectedBookRating(bookId).available);
  const [failed, setFailed] = useState(false);
  const asking = useRef(new AbortController());

  // Before paint, so another book never shows the previous one's rating.
  useLayoutEffect(() => {
    const controller = new AbortController();
    asking.current = controller;
    const expected = expectedBookRating(bookId);
    setAvailable(expected.available);
    setFailed(false);
    setRating(expected.rating);
    getBookRating(bookId, controller.signal)
      .then((value) => {
        if (controller.signal.aborted) return;
        setRating(value);
        setAvailable(true);
      })
      .catch(() => {
        if (!controller.signal.aborted) setAvailable(false);
      });
    // The finished-book prompt can answer while this row is on screen.
    const follow = (event: Event) => {
      const change = (event as CustomEvent<BookRatingChange>).detail;
      if (change.bookId !== bookId) return;
      controller.abort();
      setRating(change.rating);
    };
    window.addEventListener(BOOK_RATING_EVENT, follow);
    return () => {
      controller.abort();
      window.removeEventListener(BOOK_RATING_EVENT, follow);
    };
  }, [bookId]);

  if (!available) return null;

  function choose(value: BookRating) {
    haptic("light");
    // This choice counts more than an answer still on its way.
    asking.current.abort();
    const previous = rating;
    // A second tap on the chosen answer takes it back.
    const next = previous === value ? null : value;
    setRating(next);
    setFailed(false);
    setBookRating(bookId, next)
      .then(() => announceBookRating({ bookId, rating: next }))
      .catch((error: unknown) => {
        // The tap cancelled the question that would have hidden the row on an
        // older server, so the failed save has to.
        if (isMissingRoute(error)) {
          setAvailable(false);
          return;
        }
        setRating(previous);
        setFailed(true);
      });
  }

  return (
    <section className="book-rating" aria-label={`How was ${title}?`}>
      <span className="section-label book-rating-prompt">How was it?</span>
      <RatingButtons value={rating} onChoose={choose} size={17} />
      {failed ? <span className="download-status" role="alert">The rating could not be saved.</span> : null}
    </section>
  );
}
