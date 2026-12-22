import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { ArrowDown, ArrowDownToLine, ChevronLeft, ChevronRight, LayoutGrid, Pause, Play, RotateCcw, RotateCw } from "lucide-react";
import { haptic } from "./native";
import {
  FOLIO_ROWS,
  KIND_COLOR,
  PREVIEW_CELLS,
  canFit,
  computeGhostRow,
  createFolioState,
  dropIntervalMs,
  hardDropActive,
  holdActive,
  hydrateFolioSave,
  lockActive,
  moveActive,
  pieceCells,
  rotateActive,
  type FolioState,
  type LockResult,
  type TetrominoKind
} from "./folioEngine";

const FOLIO_SAVE_KEY = "operalibre.games.folio.tetris";
const LOCK_DELAY_MS = 550;
const MAX_LOCK_RESETS = 8;
const DAS_MS = 145;
const ARR_LR_MS = 45;
const ARR_DOWN_MS = 42;

type ClearFlash = { rows: readonly number[]; tick: number };
type ScorePopup = { id: number; text: string; combo: boolean };
type RepeatAction = "left" | "right" | "down";

type TouchGesture = {
  pointerId: number;
  startX: number;
  startY: number;
  lastStepX: number;
  lastStepY: number;
  movedCols: number;
  softRows: number;
  consumed: boolean;
};

function readFolioSave(): FolioState {
  try {
    const raw = JSON.parse(localStorage.getItem(FOLIO_SAVE_KEY) ?? "null") as unknown;
    return hydrateFolioSave(raw);
  } catch {
    return createFolioState();
  }
}

function MiniTetromino({ kind }: { kind: TetrominoKind }) {
  const spec = PREVIEW_CELLS[kind];
  const color = KIND_COLOR[kind];
  const style: CSSProperties = {
    "--folio-p-rows": spec.rows,
    "--folio-p-cols": spec.cols
  } as CSSProperties;
  return <span className="folio-mini-grid" style={style} aria-hidden="true">
    {spec.cells.map(([r, c]) => (
      <span
        key={`${r}:${c}`}
        className={`folio-block color-${color}`}
        style={{ gridRow: r + 1, gridColumn: c + 1 }}
      />
    ))}
  </span>;
}

const CLEAR_LABELS = ["", "Single", "Double", "Triple", "Tetris!"] as const;

export function FolioGame() {
  const [state, setState] = useState<FolioState>(readFolioSave);
  const [paused, setPaused] = useState(false);
  const [pressedControl, setPressedControl] = useState<string | null>(null);
  const [clearFlash, setClearFlash] = useState<ClearFlash | null>(null);
  const [thumping, setThumping] = useState(false);
  const [popup, setPopup] = useState<ScorePopup | null>(null);
  const [scorePulse, setScorePulse] = useState(0);
  const [confirmReset, setConfirmReset] = useState(false);
  const [message, setMessage] = useState("Tap to rotate, slide to move, use the drop button to place.");

  const stateRef = useRef(state);
  const pausedRef = useRef(paused);
  pausedRef.current = paused;

  const wellRef = useRef<HTMLDivElement | null>(null);
  const gestureRef = useRef<TouchGesture | null>(null);
  const lockTimerRef = useRef(0);
  const lockResetsRef = useRef(0);
  const dropAccumRef = useRef(0);
  const flashTickRef = useRef(0);
  const thumpTimerRef = useRef<number | null>(null);
  const popupIdRef = useRef(0);
  const repeatRef = useRef<{ pointerId: number; delayId: number | null; intervalId: number | null } | null>(null);

  const commitState = useCallback((next: FolioState) => {
    stateRef.current = next;
    setState(next);
  }, []);

  const stopRepeat = useCallback(() => {
    const active = repeatRef.current;
    if (active) {
      if (active.delayId !== null) window.clearTimeout(active.delayId);
      if (active.intervalId !== null) window.clearInterval(active.intervalId);
      repeatRef.current = null;
    }
    setPressedControl(null);
  }, []);

  useEffect(() => {
    try {
      localStorage.setItem(FOLIO_SAVE_KEY, JSON.stringify(state));
    } catch { /* Keep playing when storage is unavailable. */ }
  }, [state]);

  useEffect(() => {
    if (!confirmReset) return;
    const timer = window.setTimeout(() => setConfirmReset(false), 3000);
    return () => window.clearTimeout(timer);
  }, [confirmReset]);

  // Stop any held-button repeat on pause, game over, blur, or unmount.
  useEffect(() => {
    if (paused || state.gameOver) stopRepeat();
  }, [paused, state.gameOver, stopRepeat]);

  useEffect(() => {
    const onVisibility = () => {
      if (document.hidden && !stateRef.current.gameOver) {
        stopRepeat();
        setPaused(true);
      }
    };
    const onBlur = () => stopRepeat();
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("blur", onBlur);
    return () => {
      stopRepeat();
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("blur", onBlur);
    };
  }, [stopRepeat]);

  const applyLockResult = useCallback((result: LockResult, hardDropped: boolean) => {
    commitState(result.state);
    lockTimerRef.current = 0;
    lockResetsRef.current = 0;
    dropAccumRef.current = 0;
    setConfirmReset(false);

    if (hardDropped) {
      if (thumpTimerRef.current !== null) window.clearTimeout(thumpTimerRef.current);
      setThumping(true);
      thumpTimerRef.current = window.setTimeout(() => {
        setThumping(false);
        thumpTimerRef.current = null;
      }, 110);
    }

    const cleared = result.clearedRows.length;
    if (cleared > 0) {
      haptic("medium");
      setScorePulse((count) => count + 1);
      flashTickRef.current += 1;
      const tick = flashTickRef.current;
      setClearFlash({ rows: result.clearedRows, tick });
      window.setTimeout(() => {
        setClearFlash((cur) => (cur?.tick === tick ? null : cur));
      }, 240);

      const id = ++popupIdRef.current;
      const label = CLEAR_LABELS[Math.min(4, cleared)];
      const text = result.state.combo > 1
        ? `${label} ×${result.state.combo} +${result.points}`
        : `${label} +${result.points}`;
      setPopup({ id, text, combo: cleared >= 2 || result.state.combo > 1 });
      window.setTimeout(() => {
        setPopup((cur) => (cur?.id === id ? null : cur));
      }, 850);
      setMessage(result.state.gameOver ? "Stack reached the top. Tap play again anytime." : text);
    } else {
      haptic(hardDropped ? "medium" : "light");
      if (hardDropped && result.points > 0) setScorePulse((count) => count + 1);
      if (result.state.gameOver) setMessage("Stack reached the top. Tap play again anytime.");
    }
  }, [commitState]);

  // Gentle gravity & lock-delay loop
  useEffect(() => {
    if (paused || state.gameOver) return;
    let rafId = 0;
    let lastTime = performance.now();

    const tick = (now: number) => {
      const dtMs = Math.min(now - lastTime, 80);
      lastTime = now;

      const cur = stateRef.current;
      if (!cur.gameOver && !pausedRef.current) {
        const grounded = !canFit(cur.board, cur.active.kind, cur.active.rot, cur.active.row + 1, cur.active.col);
        if (grounded) {
          lockTimerRef.current += dtMs;
          if (lockTimerRef.current >= LOCK_DELAY_MS) {
            applyLockResult(lockActive(cur), false);
          }
        } else {
          lockTimerRef.current = 0;
          dropAccumRef.current += dtMs;
          const interval = dropIntervalMs(cur.level);
          if (dropAccumRef.current >= interval) {
            dropAccumRef.current -= interval;
            const moved = moveActive(cur, 1, 0);
            if (moved) commitState(moved);
          }
        }
      }

      rafId = window.requestAnimationFrame(tick);
    };

    rafId = window.requestAnimationFrame(tick);
    return () => window.cancelAnimationFrame(rafId);
  }, [paused, state.gameOver, applyLockResult, commitState]);

  const nudgeLockReset = () => {
    if (lockTimerRef.current > 0 && lockResetsRef.current < MAX_LOCK_RESETS) {
      lockTimerRef.current = 0;
      lockResetsRef.current += 1;
    }
  };

  const stepMove = useCallback((dRow: number, dCol: number, softScore = false): boolean => {
    if (pausedRef.current || stateRef.current.gameOver) return false;
    const moved = moveActive(stateRef.current, dRow, dCol);
    if (!moved) return false;
    if (dCol !== 0) nudgeLockReset();
    if (dRow > 0) dropAccumRef.current = 0;
    commitState(
      softScore
        ? { ...moved, score: moved.score + 1, bestScore: Math.max(moved.bestScore, moved.score + 1) }
        : moved
    );
    return true;
  }, [commitState]);

  const stepRotate = useCallback((delta: 1 | -1 = 1) => {
    if (pausedRef.current || stateRef.current.gameOver) return;
    const rotated = rotateActive(stateRef.current, delta);
    if (!rotated) return;
    nudgeLockReset();
    haptic("light");
    commitState(rotated);
  }, [commitState]);

  const stepHardDrop = useCallback(() => {
    if (pausedRef.current || stateRef.current.gameOver) return;
    const result = hardDropActive(stateRef.current);
    if (result) applyLockResult(result, true);
  }, [applyLockResult]);

  const stepHold = useCallback(() => {
    if (pausedRef.current || stateRef.current.gameOver) return;
    const swapped = holdActive(stateRef.current);
    if (!swapped) return;
    lockTimerRef.current = 0;
    lockResetsRef.current = 0;
    dropAccumRef.current = 0;
    haptic("light");
    commitState(swapped);
    setMessage("Tucked into Hold.");
  }, [commitState]);

  const runRepeatAction = useCallback((action: RepeatAction, withHaptic: boolean) => {
    if (action === "left") {
      if (stepMove(0, -1) && withHaptic) haptic("light");
    } else if (action === "right") {
      if (stepMove(0, 1) && withHaptic) haptic("light");
    } else {
      if (stepMove(1, 0, true) && withHaptic) haptic("light");
    }
  }, [stepMove]);

  const startRepeat = (action: RepeatAction, pointerId: number, target: HTMLElement) => {
    if (pausedRef.current || stateRef.current.gameOver) return;
    stopRepeat();
    setPressedControl(action);
    target.setPointerCapture(pointerId);
    runRepeatAction(action, true);
    const intervalMs = action === "down" ? ARR_DOWN_MS : ARR_LR_MS;
    const delayId = window.setTimeout(() => {
      const current = repeatRef.current;
      if (!current || current.pointerId !== pointerId) return;
      current.delayId = null;
      runRepeatAction(action, false);
      current.intervalId = window.setInterval(() => {
        runRepeatAction(action, false);
      }, intervalMs);
    }, DAS_MS);
    repeatRef.current = { pointerId, delayId, intervalId: null };
  };

  const endRepeat = (pointerId: number) => {
    if (repeatRef.current?.pointerId === pointerId) stopRepeat();
  };

  const resetGame = (confirmed = false) => {
    if (!confirmed && state.score > 0 && !state.gameOver && !confirmReset) {
      setConfirmReset(true);
      setMessage("Tap again to start a fresh stack.");
      return;
    }
    stopRepeat();
    gestureRef.current = null;
    haptic("light");
    setConfirmReset(false);
    setPaused(false);
    setClearFlash(null);
    setPopup(null);
    lockTimerRef.current = 0;
    lockResetsRef.current = 0;
    dropAccumRef.current = 0;
    commitState(createFolioState(state.bestScore));
    setMessage("Fresh stack. Tap to rotate, slide to move, use the drop button to place.");
  };

  // Window-level drag tracking so swiping past the bounds of the well never
  // loses focus or stalls mid-gesture. Instant drop stays strictly on the drop button.
  useEffect(() => {
    const onPointerMove = (event: PointerEvent) => {
      const gesture = gestureRef.current;
      if (!gesture || gesture.pointerId !== event.pointerId || gesture.consumed) return;
      if (pausedRef.current || stateRef.current.gameOver) {
        gestureRef.current = null;
        return;
      }

      const wellWidth = wellRef.current?.getBoundingClientRect().width || 165;
      const colStep = Math.max(15, wellWidth / 9);
      const rowStep = Math.max(18, colStep * 1.15);

      const dxStep = event.clientX - gesture.lastStepX;
      if (Math.abs(dxStep) >= colStep) {
        const steps = Math.trunc(dxStep / colStep);
        const dir = Math.sign(steps);
        let movedAny = false;
        for (let s = 0; s < Math.abs(steps); s += 1) {
          if (stepMove(0, dir)) movedAny = true;
        }
        // If pinned against a wall, follow the finger so reversing responds immediately.
        gesture.lastStepX = movedAny ? gesture.lastStepX + steps * colStep : event.clientX;
        gesture.lastStepY = event.clientY;
        gesture.movedCols += Math.abs(steps);
        if (movedAny) haptic("light");
        return;
      }

      const dyFromStep = event.clientY - gesture.lastStepY;
      const totalDx = event.clientX - gesture.startX;
      const totalDy = event.clientY - gesture.startY;

      // Upward flick (when not sliding horizontally) swaps with Hold.
      if (gesture.movedCols === 0 && gesture.softRows === 0 && totalDy <= -38 && Math.abs(totalDy) > Math.abs(totalDx) * 1.35) {
        gesture.consumed = true;
        stepHold();
        return;
      }

      // Smooth downward soft drop once clearly pulling down.
      if (dyFromStep >= rowStep && dyFromStep > Math.abs(dxStep) * 1.35) {
        const steps = Math.trunc(dyFromStep / rowStep);
        for (let s = 0; s < steps; s += 1) {
          if (stepMove(1, 0, true)) gesture.softRows += 1;
        }
        gesture.lastStepY += steps * rowStep;
      }
    };

    const onPointerUp = (event: PointerEvent) => {
      const gesture = gestureRef.current;
      if (!gesture || gesture.pointerId !== event.pointerId) return;
      gestureRef.current = null;
      if (gesture.consumed || pausedRef.current || stateRef.current.gameOver) return;

      const totalDx = event.clientX - gesture.startX;
      const totalDy = event.clientY - gesture.startY;

      if (Math.hypot(totalDx, totalDy) < 14 && gesture.movedCols === 0 && gesture.softRows === 0) {
        stepRotate(1);
      }
    };

    const onPointerCancel = (event: PointerEvent) => {
      if (gestureRef.current?.pointerId === event.pointerId) gestureRef.current = null;
    };

    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerCancel);
    return () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerCancel);
    };
  }, [stepHold, stepMove, stepRotate]);

  const { activeMap, ghostSet } = useMemo(() => {
    const aMap = new Map<string, number>();
    const gSet = new Set<string>();
    const color = KIND_COLOR[state.active.kind];
    const ghostRow = computeGhostRow(state.board, state.active);
    for (const [r, c] of pieceCells(state.active.kind, state.active.rot, ghostRow, state.active.col)) {
      if (r >= 0 && r < FOLIO_ROWS) gSet.add(`${r}:${c}`);
    }
    for (const [r, c] of pieceCells(state.active.kind, state.active.rot, state.active.row, state.active.col)) {
      if (r >= 0 && r < FOLIO_ROWS) aMap.set(`${r}:${c}`, color);
    }
    return { activeMap: aMap, ghostSet: gSet };
  }, [state.active, state.board]);

  const flashRowSet = useMemo(() => new Set(clearFlash?.rows ?? []), [clearFlash]);
  const nextPieces = state.queue.slice(0, 3);
  const controlsDisabled = paused || state.gameOver;

  return <section className="game-card match-game folio-game" aria-label="Folio Tetris game">
    <div className="game-title-row">
      <span className="game-mark"><LayoutGrid size={22} /></span>
      <div><span className="section-label">Falling blocks</span><h2>Folio</h2></div>
      <span className="game-controls">
        <button
          className="game-reset"
          type="button"
          disabled={state.gameOver}
          onClick={() => {
            stopRepeat();
            haptic("light");
            setPaused((value) => !value);
          }}
          aria-label={paused ? "Resume Folio" : "Pause Folio"}
        >
          {paused ? <Play size={16} /> : <Pause size={16} />}
        </button>
        <button
          className={`game-reset ${confirmReset ? "armed" : ""}`}
          type="button"
          onClick={() => resetGame()}
          aria-label={confirmReset ? "Tap again to restart Folio" : "New game"}
        >
          <RotateCcw size={16} />
        </button>
      </span>
    </div>
    <div className="game-tallies">
      <div className="match-record">
        <span>Best · Lines</span>
        <strong>{state.bestScore} · {state.lines}</strong>
      </div>
      <div className="match-score">
        <span>Score</span>
        <strong className={scorePulse ? "score-bump" : ""} key={scorePulse}>{state.score}</strong>
      </div>
    </div>
    <div className="match-play-area">
      <div className="match-board-frame">
        <div
          className="match-board folio-board"
          tabIndex={0}
          role="application"
          aria-label={`Folio Tetris. Level ${state.level}, ${state.lines} lines, score ${state.score}. Arrow keys move, Up rotates, Space hard drops, C holds, P pauses.`}
          onKeyDown={(event) => {
            if (event.target !== event.currentTarget && (event.target as HTMLElement | null)?.closest("button, a, input, select, textarea")) {
              return;
            }
            if (event.key === "ArrowLeft") {
              event.preventDefault();
              if (stepMove(0, -1)) haptic("light");
            } else if (event.key === "ArrowRight") {
              event.preventDefault();
              if (stepMove(0, 1)) haptic("light");
            } else if (event.key === "ArrowDown") {
              event.preventDefault();
              stepMove(1, 0, true);
            } else if (event.key === "ArrowUp" || event.key.toLowerCase() === "x") {
              event.preventDefault();
              stepRotate(1);
            } else if (event.key.toLowerCase() === "z") {
              event.preventDefault();
              stepRotate(-1);
            } else if (event.key === " ") {
              event.preventDefault();
              stepHardDrop();
            } else if (event.key.toLowerCase() === "c" || event.key === "Shift") {
              event.preventDefault();
              stepHold();
            } else if (event.key.toLowerCase() === "p") {
              event.preventDefault();
              if (!stateRef.current.gameOver) setPaused((value) => !value);
            }
          }}
        >
          <div
            className="folio-play-row"
            onPointerDown={(event) => {
              if (event.pointerType === "mouse" && event.button !== 0) return;
              if (pausedRef.current || stateRef.current.gameOver || gestureRef.current) return;
              // Let Hold button clicks handle themselves.
              if ((event.target as HTMLElement | null)?.closest(".folio-side")) return;
              gestureRef.current = {
                pointerId: event.pointerId,
                startX: event.clientX,
                startY: event.clientY,
                lastStepX: event.clientX,
                lastStepY: event.clientY,
                movedCols: 0,
                softRows: 0,
                consumed: false
              };
            }}
          >
            <div
              className={`folio-well ${thumping ? "thump" : ""}`}
              ref={wellRef}
            >
              {state.board.map((rowValues, row) => rowValues.map((settledColor, col) => {
                const key = `${row}:${col}`;
                const activeColor = activeMap.get(key) ?? 0;
                const color = activeColor || settledColor;
                const isGhost = !color && ghostSet.has(key);
                const isFlashing = flashRowSet.has(row);
                return <span
                  key={key}
                  className={[
                    "folio-cell",
                    color ? `filled color-${color}` : "",
                    isGhost ? `ghost color-${KIND_COLOR[state.active.kind]}` : "",
                    isFlashing ? "clearing" : ""
                  ].filter(Boolean).join(" ")}
                  aria-hidden="true"
                />;
              }))}
              {popup && <span
                key={popup.id}
                className={`match-popup ${popup.combo ? "cascade" : ""}`}
                style={{ left: "50%", top: "42%" }}
                aria-hidden="true"
              >
                {popup.text}
              </span>}
            </div>

            <aside className="folio-side" aria-label="Hold and next pieces">
              <button
                type="button"
                className={`folio-panel-box folio-hold-box ${state.canHold ? "" : "used"}`}
                disabled={!state.canHold || controlsDisabled}
                onClick={stepHold}
                aria-label={state.hold ? `Hold slot: ${state.hold}. Tap to swap.` : "Hold slot empty. Tap to hold active piece."}
              >
                <span className="folio-panel-label">Hold</span>
                <span className="folio-panel-preview">
                  {state.hold ? <MiniTetromino kind={state.hold} /> : <span className="folio-empty-dash">—</span>}
                </span>
              </button>

              <div className="folio-panel-box folio-next-box" role="img" aria-label={`Next pieces: ${nextPieces.join(", ")}`}>
                <span className="folio-panel-label">Next</span>
                <div className="folio-next-list">
                  {nextPieces.map((kind, idx) => (
                    <span className="folio-panel-preview" key={`${idx}:${kind}`}>
                      <MiniTetromino kind={kind} />
                    </span>
                  ))}
                </div>
              </div>

              <div className="folio-panel-box folio-level-box" aria-label={`Level ${state.level}`}>
                <span className="folio-panel-label">Level</span>
                <strong className="folio-level-value">{state.level}</strong>
              </div>
            </aside>
          </div>

          <div className="folio-deck" role="group" aria-label="Block controls">
            <div className="folio-deck-move">
              <button
                type="button"
                className={`folio-pad-btn ${pressedControl === "left" ? "pressed" : ""}`}
                disabled={controlsDisabled}
                onPointerDown={(event) => {
                  if (event.pointerType === "mouse" && event.button !== 0) return;
                  startRepeat("left", event.pointerId, event.currentTarget);
                }}
                onPointerUp={(event) => endRepeat(event.pointerId)}
                onPointerCancel={(event) => endRepeat(event.pointerId)}
                onLostPointerCapture={(event) => endRepeat(event.pointerId)}
                onClick={(event) => { if (event.detail === 0) runRepeatAction("left", true); }}
                aria-label="Move left"
              >
                <ChevronLeft size={20} />
              </button>
              <button
                type="button"
                className={`folio-pad-btn ${pressedControl === "down" ? "pressed" : ""}`}
                disabled={controlsDisabled}
                onPointerDown={(event) => {
                  if (event.pointerType === "mouse" && event.button !== 0) return;
                  startRepeat("down", event.pointerId, event.currentTarget);
                }}
                onPointerUp={(event) => endRepeat(event.pointerId)}
                onPointerCancel={(event) => endRepeat(event.pointerId)}
                onLostPointerCapture={(event) => endRepeat(event.pointerId)}
                onClick={(event) => { if (event.detail === 0) runRepeatAction("down", true); }}
                aria-label="Soft drop"
              >
                <ArrowDown size={18} />
              </button>
              <button
                type="button"
                className={`folio-pad-btn ${pressedControl === "right" ? "pressed" : ""}`}
                disabled={controlsDisabled}
                onPointerDown={(event) => {
                  if (event.pointerType === "mouse" && event.button !== 0) return;
                  startRepeat("right", event.pointerId, event.currentTarget);
                }}
                onPointerUp={(event) => endRepeat(event.pointerId)}
                onPointerCancel={(event) => endRepeat(event.pointerId)}
                onLostPointerCapture={(event) => endRepeat(event.pointerId)}
                onClick={(event) => { if (event.detail === 0) runRepeatAction("right", true); }}
                aria-label="Move right"
              >
                <ChevronRight size={20} />
              </button>
            </div>

            <div className="folio-deck-action">
              <button
                type="button"
                className="folio-pad-btn drop"
                disabled={controlsDisabled}
                onPointerDown={(event) => {
                  if (event.pointerType === "mouse" && event.button !== 0) return;
                  stepHardDrop();
                }}
                onClick={(event) => { if (event.detail === 0) stepHardDrop(); }}
                aria-label="Hard drop"
              >
                <ArrowDownToLine size={18} />
              </button>
              <button
                type="button"
                className="folio-pad-btn accent"
                disabled={controlsDisabled}
                onPointerDown={(event) => {
                  if (event.pointerType === "mouse" && event.button !== 0) return;
                  stepRotate(1);
                }}
                onClick={(event) => { if (event.detail === 0) stepRotate(1); }}
                aria-label="Rotate"
              >
                <RotateCw size={19} />
              </button>
            </div>
          </div>

          {paused && !state.gameOver && <div className="shelf-done">
            <strong>Paused</strong>
            <span>Level {state.level} · {state.lines} lines</span>
            <button type="button" onClick={() => { haptic("light"); setPaused(false); }}>Resume</button>
          </div>}

          {state.gameOver && <div className="shelf-done">
            <strong>Stack full</strong>
            <span>Score {state.score} · Best {state.bestScore}</span>
            <button type="button" onClick={() => resetGame(true)}>Play again</button>
          </div>}
        </div>
      </div>
      <p className="game-message" aria-live="polite">{message}</p>
    </div>
  </section>;
}
