import { useEffect, useRef, useState, type CSSProperties } from "react";
import { LAUNCH_INTRO_MS, LAUNCH_LIFT_MS, launchCoverHoldMs, launchIntroRemainingMs } from "./startup";
import { announceLaunchCover } from "./useNativeTabs";

// The cover is mounted first by the sign-in check and again by the shell.
// Timing the intro from the page load keeps the second from starting it over.
let introStartedAt: number | null = null;
function introElapsedMs() {
  introStartedAt ??= performance.now();
  return performance.now() - introStartedAt;
}

// iOS: time since the native launch screen handed over, so a cover mounted
// after the hand-off continues the rule's draw instead of starting it over.
// The iPad draws the rule natively from the app's first frame and says when
// (`data-launch-rule-start`, epoch ms); the cover continues from there.
function handoffElapsedMs() {
  const ruleStart = Number(document.documentElement.dataset.launchRuleStart);
  if (ruleStart) return Math.max(0, Date.now() - ruleStart);
  const handoff = Number(document.documentElement.dataset.launchHandoff);
  return handoff ? Math.max(0, performance.now() - handoff) : 0;
}

/**
 * The native launch surface. On iOS it takes over from the launch screen with
 * the same ground and still wordmark, and lifts as soon as `ready` arrives.
 * Elsewhere it plays the intro once, and lifts when `ready` and the intro
 * have both arrived. While `settled` is false it holds a little longer for
 * the native bar. `onLift` fires as the fade starts, when the page beneath is
 * first visible.
 */
export function NativeLaunchCover({ ready, settled = true, onLift }: {
  ready: boolean;
  settled?: boolean;
  onLift?: () => void;
}) {
  // Read at render: main.tsx tags <html> before the first render, and the
  // launch rules in styles.css key on the same class.
  const [intro] = useState(() => !document.documentElement.classList.contains("platform-ios"));
  const [elapsedMs] = useState(() => intro ? Math.min(introElapsedMs(), LAUNCH_INTRO_MS) : handoffElapsedMs());
  const [phase, setPhase] = useState<"covering" | "lifting" | "gone">("covering");
  const coverRef = useRef<HTMLDivElement>(null);
  const wordRef = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (coverRef.current && wordRef.current) announceLaunchCover(coverRef.current, wordRef.current);
  }, []);
  useEffect(() => {
    if (!ready || phase !== "covering") return;
    const holdMs = intro
      ? launchIntroRemainingMs(introElapsedMs(), window.matchMedia("(prefers-reduced-motion: reduce)").matches, settled)
      : launchCoverHoldMs(settled);
    const timer = window.setTimeout(() => {
      setPhase("lifting");
      onLift?.();
    }, holdMs);
    return () => window.clearTimeout(timer);
  }, [intro, onLift, phase, ready, settled]);
  useEffect(() => {
    if (phase !== "lifting") return;
    // A timer, not animationend: a cover that never left would block the app.
    const timer = window.setTimeout(() => setPhase("gone"), LAUNCH_LIFT_MS);
    return () => window.clearTimeout(timer);
  }, [phase]);

  if (phase === "gone") return null;
  return (
    <div
      ref={coverRef}
      className={`native-launch-cover${phase === "lifting" ? " lifting" : ""}`}
      role="status"
      aria-label="Opening OperaLibre"
      style={elapsedMs ? { "--launch-elapsed": `${-elapsedMs}ms` } as CSSProperties : undefined}
    >
      <span ref={wordRef} className="native-launch-word" aria-hidden="true">
        OperaLibre
        {intro ? (
          <>
            <span className="native-launch-ink">OperaLibre</span>
            <span className="native-launch-playhead"><i /></span>
          </>
        ) : <span className="native-launch-rule" />}
      </span>
    </div>
  );
}
