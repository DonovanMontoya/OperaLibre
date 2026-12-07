import { useEffect, useState } from "react";
import { getBookRating, setBookRating, type BookRating } from "./api";
import { announceBookRating, BOOK_RATING_EVENT, type BookRatingChange } from "./bookRating";
import { haptic } from "./native";
import { RatingButtons } from "./RatingButtons";

/**
 * How a finished book was, in one tap. The year in review puts loved books
 * first. Hidden until the server answers, so an older server without ratings
 * shows nothing at all.
 */
export default function BookRatingRow({ bookId, title }: { bookId: string; title: string }) {
  const [rating, setRating] = useState<BookRating | null>(null);
  const [available, setAvailable] = useState(false);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const controller = new AbortController();
    setAvailable(false);
    setFailed(false);
    setRating(null);
    getBookRating(bookId, controller.signal)
      .then((value) => {
        if (controller.signal.aborted) return;
        setRating(value);
        setAvailable(true);
      })
      .catch(() => undefined);
    // The finished-book prompt can answer while this row is on screen.
    const follow = (event: Event) => {
      const change = (event as CustomEvent<BookRatingChange>).detail;
      if (change.bookId === bookId) setRating(change.rating);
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
    const previous = rating;
    // A second tap on the chosen answer takes it back.
    const next = previous === value ? null : value;
    setRating(next);
    setFailed(false);
    setBookRating(bookId, next)
      .then(() => announceBookRating({ bookId, rating: next }))
      .catch(() => {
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
