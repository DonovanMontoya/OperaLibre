import { useEffect, useRef, useState } from "react";
import { useImmersiveOverlayOpen } from "./immersiveOverlay";

/**
 * The Ledger's way into Wrapped. Its colours drift, which repaints the card
 * on every frame, so they hold still while nobody can see them: scrolled away,
 * or behind the open story.
 */
export default function WrappedEntry({ year, onOpen }: { year: number; onOpen: () => void }) {
  const ref = useRef<HTMLButtonElement>(null);
  const [onScreen, setOnScreen] = useState(true);
  const covered = useImmersiveOverlayOpen();

  useEffect(() => {
    const card = ref.current;
    if (!card || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver((entries) => {
      setOnScreen(entries[entries.length - 1].isIntersecting);
    });
    observer.observe(card);
    return () => observer.disconnect();
  }, []);

  return (
    <button
      ref={ref}
      type="button"
      className={`wrapped-entry${onScreen && !covered ? "" : " unseen"}`}
      onClick={onOpen}
    >
      <strong>Your {year} Wrapped</strong>
      <span>Your year in listening, played back</span>
    </button>
  );
}
