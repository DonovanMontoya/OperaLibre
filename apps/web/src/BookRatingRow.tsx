import { useEffect, useState } from "react";
import { getBookRating, setBookRating, type BookRating } from "./api";
import { haptic } from "./native";
import { RATING_LABELS } from "./wrappedModel";

const CHOICES = (Object.keys(RATING_LABELS) as BookRating[]).map((value) => ({ value, label: RATING_LABELS[value] }));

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
    return () => controller.abort();
  }, [bookId]);

  if (!available) return null;

  function choose(value: BookRating) {
    haptic("light");
    const previous = rating;
    // A second tap on the chosen answer takes it back.
    const next = previous === value ? null : value;
    setRating(next);
    setFailed(false);
    setBookRating(bookId, next).catch(() => {
      setRating(previous);
      setFailed(true);
    });
  }

  return (
    <div className="book-rating" role="group" aria-label={`How was ${title}?`}>
      <span className="book-rating-prompt">How was it?</span>
      {CHOICES.map((choice) => (
        <button
          key={choice.value}
          type="button"
          className="book-quick-return book-rating-choice"
          aria-pressed={rating === choice.value}
          onClick={() => choose(choice.value)}
        >
          {choice.label}
        </button>
      ))}
      {failed ? <span className="download-status" role="alert">The rating could not be saved.</span> : null}
    </div>
  );
}
