import { Heart, ThumbsDown, ThumbsUp, type LucideIcon } from "lucide-react";
import type { BookRating } from "./api";
import { RATING_LABELS, RATING_ORDER } from "./bookRating";

const ICONS: Record<BookRating, LucideIcon> = { loved: Heart, liked: ThumbsUp, fine: ThumbsDown };

export function RatingIcon({ rating, size = 14 }: { rating: BookRating; size?: number }) {
  const Icon = ICONS[rating];
  return (
    <Icon
      className={`rating-icon rating-icon-${rating}`}
      size={size}
      strokeWidth={1.9}
      fill="currentColor"
      aria-hidden="true"
    />
  );
}

/**
 * Heart, thumbs up, thumbs down. The chosen one is filled in; the caller
 * decides what a second tap on it means.
 */
export function RatingButtons({
  value,
  onChoose,
  size = 18,
  disabled = false
}: {
  value: BookRating | null;
  onChoose: (rating: BookRating) => void;
  size?: number;
  disabled?: boolean;
}) {
  return (
    <div className="rating-buttons">
      {RATING_ORDER.map((rating) => {
        const Icon = ICONS[rating];
        const chosen = value === rating;
        return (
          <button
            key={rating}
            type="button"
            className={`rating-button rating-button-${rating}`}
            aria-pressed={chosen}
            aria-label={RATING_LABELS[rating]}
            title={RATING_LABELS[rating]}
            disabled={disabled}
            onClick={() => onChoose(rating)}
          >
            <Icon size={size} strokeWidth={1.85} fill={chosen ? "currentColor" : "none"} aria-hidden="true" />
          </button>
        );
      })}
    </div>
  );
}
