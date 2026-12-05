import { Play } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { useImmersiveOverlay } from "./immersiveOverlay";
import { unlockWrappedAudio } from "./wrappedAudioUnlock";
import type { AuthUser, Book } from "./types";
import Wrapped from "./Wrapped";
import { minutesOf, prefersReducedMotion, wholeNumber, type WrappedSummary } from "./wrappedModel";
import { createWrappedRenderer } from "./wrappedGl";
import "./wrapped.css";

/**
 * The launch invitation: a card over a live backdrop that asks whether to
 * play this year's story now. Playing hands straight over to the story.
 */
export default function WrappedLaunch({
  user,
  books,
  summary,
  onAnswered,
  onClose
}: {
  user: AuthUser;
  books: Book[];
  summary: WrappedSummary;
  /** Called once the listener has chosen, so the invitation is not repeated. */
  onAnswered: () => void;
  onClose: () => void;
}) {
  const [playing, setPlaying] = useState(false);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const playRef = useRef<HTMLButtonElement>(null);
  useImmersiveOverlay(true);

  useEffect(() => {
    if (playing) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const renderer = createWrappedRenderer(canvas, { reducedMotion: prefersReducedMotion() });
    renderer?.show("nebula", "ember");
    playRef.current?.focus();
    return () => renderer?.dispose();
  }, [playing]);

  useEffect(() => {
    if (playing) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, playing]);

  if (playing) {
    return <Wrapped user={user} books={books} initialSummary={summary} onClose={onClose} />;
  }
  return (
    <div className="wrapped wrapped-invite" role="dialog" aria-modal="true" aria-labelledby="wrapped-invite-title">
      <canvas ref={canvasRef} className="wrapped-canvas" aria-hidden="true" />
      <div className="wrapped-invite-card">
        <p className="wrapped-kicker wrapped-line">OperaLibre Wrapped</p>
        <h2 id="wrapped-invite-title" className="wrapped-line" style={{ "--delay": "150ms" } as CSSProperties}>
          Your {summary.year} is ready.
        </h2>
        <p className="wrapped-lede wrapped-line" style={{ "--delay": "350ms" } as CSSProperties}>
          {wholeNumber(minutesOf(summary.totalSeconds))} minutes of listening, played back as a story.
        </p>
        <div className="wrapped-invite-actions wrapped-line" style={{ "--delay": "550ms" } as CSSProperties}>
          <button
            ref={playRef}
            type="button"
            className="wrapped-invite-play"
            onClick={() => {
              unlockWrappedAudio();
              onAnswered();
              setPlaying(true);
            }}
          >
            <Play size={18} fill="currentColor" />
            <span>Play my Wrapped</span>
          </button>
          <button type="button" className="wrapped-invite-later" onClick={onClose}>
            Not now
          </button>
        </div>
        <p className="wrapped-footnote wrapped-line" style={{ "--delay": "700ms" } as CSSProperties}>
          You can open it again from your Ledger.
        </p>
      </div>
    </div>
  );
}
