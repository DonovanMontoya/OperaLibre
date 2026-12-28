import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowLeftRight, Orbit, RotateCcw } from "lucide-react";
import { createDrawLoop } from "./drawLoop";
import { haptic } from "./native";
import {
  ORRERY_DROP_Y,
  ORRERY_OVERFLOW_LIMIT,
  ORRERY_RIM_Y,
  ORRERY_TIERS,
  ORRERY_WELL_BOTTOM,
  ORRERY_WELL_LEFT,
  ORRERY_WELL_RIGHT,
  ORRERY_WORLD_HEIGHT,
  ORRERY_WORLD_WIDTH,
  clampDropX,
  computeDropLandingY,
  createOrreryRestWatch,
  createOrreryState,
  dropOrreryOrb,
  hydrateOrrerySave,
  isOrrerySettled,
  serializeOrreryState,
  stepOrrery,
  swapOrreryNext,
  type OrreryState
} from "./orreryEngine";

const ORRERY_SAVE_KEY = "operalibre.games.orrery";
const DROP_COOLDOWN_MS = 250;

// Subtle fixed starfield specks inside the nocturnal observatory well.
const STAR_SPECKS: readonly (readonly [number, number, number])[] = [
  [54, 118, 1.1], [118, 148, 0.85], [282, 124, 1.2], [346, 172, 0.9],
  [84, 214, 0.8], [208, 142, 1.0], [322, 240, 1.1], [148, 266, 0.85],
  [254, 206, 0.9], [68, 298, 0.95], [344, 304, 0.85], [196, 236, 0.75]
] as const;

type RingEffect = { x: number; y: number; radius: number; maxRadius: number; alpha: number; color: string };
type FloatPopup = { x: number; y: number; text: string; alpha: number; cascade: boolean };
type SparkParticle = { x: number; y: number; vx: number; vy: number; life: number; color: string };

const reducedMotionQuery = typeof window === "undefined" ? undefined : window.matchMedia?.("(prefers-reduced-motion: reduce)");

function readOrrerySave(): OrreryState {
  try {
    const raw = JSON.parse(localStorage.getItem(ORRERY_SAVE_KEY) ?? "null") as unknown;
    return hydrateOrrerySave(raw);
  } catch {
    return createOrreryState();
  }
}

function writeOrrerySave(state: OrreryState) {
  try {
    localStorage.setItem(ORRERY_SAVE_KEY, JSON.stringify(serializeOrreryState(state)));
  } catch { /* Keep playing when storage is unavailable. */ }
}

function drawEmblem(ctx: CanvasRenderingContext2D, glyph: string, radius: number, highlight: string, rim: string) {
  ctx.save();
  ctx.strokeStyle = highlight;
  ctx.fillStyle = highlight;
  ctx.globalAlpha = 0.9;
  ctx.lineWidth = Math.max(1.4, radius * 0.072);
  ctx.lineCap = "round";
  ctx.shadowColor = "rgba(0, 0, 0, 0.28)";
  ctx.shadowBlur = 2;

  switch (glyph) {
    case "dot": {
      ctx.beginPath();
      ctx.arc(0, 0, radius * 0.24, 0, Math.PI * 2);
      ctx.fill();
      break;
    }
    case "spark": {
      const r = radius * 0.46;
      ctx.beginPath();
      ctx.moveTo(0, -r);
      ctx.quadraticCurveTo(0, 0, r, 0);
      ctx.quadraticCurveTo(0, 0, 0, r);
      ctx.quadraticCurveTo(0, 0, -r, 0);
      ctx.quadraticCurveTo(0, 0, 0, -r);
      ctx.fill();
      break;
    }
    case "band": {
      ctx.beginPath();
      ctx.ellipse(0, 0, radius * 0.7, radius * 0.24, -0.32, 0, Math.PI * 2);
      ctx.stroke();
      break;
    }
    case "crescent": {
      ctx.beginPath();
      ctx.arc(-radius * 0.06, 0, radius * 0.42, 0.45, Math.PI * 2 - 0.45);
      ctx.arc(radius * 0.16, 0, radius * 0.32, Math.PI * 2 - 0.65, 0.65, true);
      ctx.closePath();
      ctx.fill();
      break;
    }
    case "cross": {
      const arm = radius * 0.46;
      ctx.beginPath();
      ctx.arc(0, 0, arm * 0.54, 0, Math.PI * 2);
      ctx.moveTo(-arm, 0);
      ctx.lineTo(arm, 0);
      ctx.moveTo(0, -arm);
      ctx.lineTo(0, arm);
      ctx.stroke();
      break;
    }
    case "crater": {
      ctx.strokeStyle = rim;
      ctx.shadowBlur = 0;
      ctx.globalAlpha = 0.55;
      ctx.beginPath();
      ctx.arc(-radius * 0.24, -radius * 0.14, radius * 0.2, 0, Math.PI * 2);
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(radius * 0.22, radius * 0.18, radius * 0.14, 0, Math.PI * 2);
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(radius * 0.14, -radius * 0.28, radius * 0.09, 0, Math.PI * 2);
      ctx.stroke();
      break;
    }
    case "stripes": {
      ctx.beginPath();
      ctx.moveTo(-radius * 0.68, -radius * 0.18);
      ctx.quadraticCurveTo(0, -radius * 0.02, radius * 0.68, -radius * 0.18);
      ctx.moveTo(-radius * 0.66, radius * 0.2);
      ctx.quadraticCurveTo(0, radius * 0.34, radius * 0.66, radius * 0.2);
      ctx.stroke();
      break;
    }
    case "compass": {
      const outer = radius * 0.52;
      const inner = radius * 0.16;
      ctx.beginPath();
      for (let point = 0; point < 8; point += 1) {
        const angle = (point * Math.PI) / 4 - Math.PI / 2;
        const dist = point % 2 === 0 ? outer : inner;
        const px = Math.cos(angle) * dist;
        const py = Math.sin(angle) * dist;
        if (point === 0) ctx.moveTo(px, py);
        else ctx.lineTo(px, py);
      }
      ctx.closePath();
      ctx.stroke();
      break;
    }
    case "ring": {
      ctx.lineWidth = Math.max(2.2, radius * 0.085);
      ctx.beginPath();
      ctx.ellipse(0, 0, radius * 0.84, radius * 0.26, -0.28, 0, Math.PI * 2);
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(0, 0, radius * 0.16, 0, Math.PI * 2);
      ctx.fill();
      break;
    }
    case "sun": {
      const core = radius * 0.32;
      const tip = radius * 0.64;
      ctx.beginPath();
      ctx.arc(0, 0, core, 0, Math.PI * 2);
      ctx.stroke();
      for (let ray = 0; ray < 12; ray += 1) {
        const angle = (ray * Math.PI) / 6;
        ctx.beginPath();
        ctx.moveTo(Math.cos(angle) * (core + 5), Math.sin(angle) * (core + 5));
        ctx.lineTo(Math.cos(angle) * tip, Math.sin(angle) * tip);
        ctx.stroke();
      }
      break;
    }
    default:
      break;
  }
  ctx.restore();
}

function drawOrb(
  ctx: CanvasRenderingContext2D,
  tierIndex: number,
  x: number,
  y: number,
  scale = 1,
  alpha = 1,
  angle = 0
) {
  const tier = ORRERY_TIERS[tierIndex];
  const radius = tier.radius * scale;
  ctx.save();
  ctx.translate(x, y);
  ctx.globalAlpha = alpha;

  // Radiant golden corona for the Sun tier
  if (tierIndex === ORRERY_TIERS.length - 1) {
    const corona = ctx.createRadialGradient(0, 0, radius * 0.78, 0, 0, radius * 1.24);
    corona.addColorStop(0, "rgba(255, 240, 178, 0.34)");
    corona.addColorStop(1, "rgba(255, 210, 100, 0)");
    ctx.beginPath();
    ctx.arc(0, 0, radius * 1.24, 0, Math.PI * 2);
    ctx.fillStyle = corona;
    ctx.fill();
  }

  // Soft contact shadow
  ctx.beginPath();
  ctx.arc(0, radius * 0.08, radius * 0.99, 0, Math.PI * 2);
  ctx.fillStyle = "rgba(0, 0, 0, 0.3)";
  ctx.fill();

  // Porcelain-enamel sphere gradient (overhead light fixed while emblem rotates)
  const gradient = ctx.createRadialGradient(
    -radius * 0.32, -radius * 0.34, radius * 0.08,
    0, 0, radius
  );
  gradient.addColorStop(0, tier.highlight);
  gradient.addColorStop(0.36, tier.fill);
  gradient.addColorStop(0.88, tier.rim);
  gradient.addColorStop(1, tier.fill);

  ctx.beginPath();
  ctx.arc(0, 0, radius, 0, Math.PI * 2);
  ctx.fillStyle = gradient;
  ctx.fill();

  // Subtle upper-left specular glass glint
  ctx.save();
  ctx.translate(-radius * 0.3, -radius * 0.34);
  ctx.rotate(-0.65);
  ctx.beginPath();
  ctx.ellipse(0, 0, radius * 0.24, radius * 0.11, 0, 0, Math.PI * 2);
  ctx.fillStyle = "rgba(255, 255, 255, 0.32)";
  ctx.fill();
  ctx.restore();

  // Crisp outer contour so adjacent spheres stay cleanly separated
  ctx.beginPath();
  ctx.arc(0, 0, radius - 0.6, 0, Math.PI * 2);
  ctx.lineWidth = 1.4;
  ctx.strokeStyle = "rgba(14, 10, 8, 0.42)";
  ctx.stroke();

  // Delicate inner warm rim
  ctx.beginPath();
  ctx.arc(0, 0, radius - 1.8, 0, Math.PI * 2);
  ctx.lineWidth = 0.9;
  ctx.strokeStyle = "rgba(255, 244, 214, 0.28)";
  ctx.stroke();

  // Engraved astronomical emblem rolls with the rigid body's spin
  ctx.rotate(angle);
  drawEmblem(ctx, tier.glyph, radius, tier.highlight, tier.rim);
  ctx.restore();
}

function viewportTransform(width: number, height: number) {
  const scale = Math.min(width / ORRERY_WORLD_WIDTH, height / ORRERY_WORLD_HEIGHT);
  const offsetX = (width - ORRERY_WORLD_WIDTH * scale) * 0.5;
  const offsetY = (height - ORRERY_WORLD_HEIGHT * scale) * 0.5;
  return { scale, offsetX, offsetY };
}

export function OrreryGame() {
  const engineRef = useRef<OrreryState | null>(null);
  if (!engineRef.current) engineRef.current = readOrrerySave();

  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const aimXRef = useRef(ORRERY_WORLD_WIDTH / 2);
  const pointerIdRef = useRef<number | null>(null);
  const lastDropRef = useRef(0);
  const ringsRef = useRef<RingEffect[]>([]);
  const popupsRef = useRef<FloatPopup[]>([]);
  const sparksRef = useRef<SparkParticle[]>([]);
  const dirtySaveRef = useRef(false);
  // The drawing loop stops while the vessel is still, so every change calls this.
  const wakeRef = useRef(() => {});

  const [hud, setHud] = useState(() => ({
    score: engineRef.current!.score,
    bestScore: engineRef.current!.bestScore,
    highestTier: engineRef.current!.highestTier,
    currentTier: engineRef.current!.currentTier,
    nextTier: engineRef.current!.nextTier,
    canSwap: engineRef.current!.canSwap,
    overflowed: engineRef.current!.overflowed
  }));
  const [scorePulse, setScorePulse] = useState(0);
  const [message, setMessage] = useState("Slide across the glass and lift to drop.");
  const [confirmReset, setConfirmReset] = useState(false);

  const syncHud = useCallback((pulse = false) => {
    const state = engineRef.current!;
    setHud({
      score: state.score,
      bestScore: state.bestScore,
      highestTier: state.highestTier,
      currentTier: state.currentTier,
      nextTier: state.nextTier,
      canSwap: state.canSwap,
      overflowed: state.overflowed
    });
    if (pulse) setScorePulse((count) => count + 1);
  }, []);

  useEffect(() => {
    if (!confirmReset) return;
    const timer = window.setTimeout(() => setConfirmReset(false), 3000);
    return () => window.clearTimeout(timer);
  }, [confirmReset]);

  useEffect(() => {
    let lastTime = performance.now();
    let saveTick = 0;
    let resting = false;
    const isAtRest = createOrreryRestWatch();
    // Without a way to hear about a new size, the loop keeps checking for one.
    const canRest = typeof ResizeObserver !== "undefined";

    const renderFrame = (now: number) => {
      const dt = Math.max(0, Math.min((now - lastTime) / 1000, 0.05));
      lastTime = now;

      const state = engineRef.current!;
      const wasOverflowed = state.overflowed;
      const merges = stepOrrery(state, dt);

      if (merges.length) {
        const reduced = Boolean(reducedMotionQuery?.matches);
        let bestMerge = merges[0];
        for (const merge of merges) {
          if (merge.tier > bestMerge.tier || merge.nova) bestMerge = merge;
          const tier = ORRERY_TIERS[merge.tier];
          ringsRef.current.push({
            x: merge.x,
            y: merge.y,
            radius: tier.radius * 0.65,
            maxRadius: tier.radius * (merge.nova ? 2.8 : 1.75),
            alpha: 0.92,
            color: merge.nova ? "#fff2bd" : tier.highlight
          });
          popupsRef.current.push({
            x: merge.x,
            y: Math.max(ORRERY_RIM_Y + 18, merge.y - 10),
            text: merge.combo > 1 ? `×${merge.combo} +${merge.points}` : `+${merge.points}`,
            alpha: 1,
            cascade: merge.combo > 1 || merge.nova
          });
          if (!reduced) {
            const count = merge.nova ? 18 : 7;
            for (let index = 0; index < count; index += 1) {
              const angle = (Math.PI * 2 * index) / count + Math.random() * 0.4;
              const speed = (merge.nova ? 140 : 75) + Math.random() * 65;
              sparksRef.current.push({
                x: merge.x,
                y: merge.y,
                vx: Math.cos(angle) * speed,
                vy: Math.sin(angle) * speed - 20,
                life: 1,
                color: tier.highlight
              });
            }
          }
        }
        haptic(bestMerge.nova || bestMerge.combo >= 2 || bestMerge.tier >= 5 ? "medium" : "light");
        setMessage(
          bestMerge.nova
            ? `Solar Nova! Two suns fused for +${bestMerge.points}.`
            : bestMerge.combo > 1
              ? `${ORRERY_TIERS[bestMerge.tier].name} cascade ×${bestMerge.combo}!`
              : `Formed ${ORRERY_TIERS[bestMerge.tier].name} (+${bestMerge.points}).`
        );
        dirtySaveRef.current = true;
        syncHud(true);
      } else if (!wasOverflowed && state.overflowed) {
        haptic("medium");
        setMessage("The glass vessel is full. Pour a fresh run whenever you're ready.");
        writeOrrerySave(state);
        dirtySaveRef.current = false;
        syncHud(false);
      }

      saveTick += dt;
      if (dirtySaveRef.current && saveTick > 0.7 && isOrrerySettled(state)) {
        writeOrrerySave(state);
        dirtySaveRef.current = false;
        saveTick = 0;
      }

      for (const ring of ringsRef.current) {
        ring.radius += (ring.maxRadius - ring.radius) * Math.min(1, dt * 8);
        ring.alpha -= dt * 2.4;
      }
      ringsRef.current = ringsRef.current.filter((ring) => ring.alpha > 0.02);

      for (const popup of popupsRef.current) {
        popup.y -= dt * 36;
        popup.alpha -= dt * 1.15;
      }
      popupsRef.current = popupsRef.current.filter((popup) => popup.alpha > 0.02);

      for (const spark of sparksRef.current) {
        spark.x += spark.vx * dt;
        spark.y += spark.vy * dt;
        spark.vy += 180 * dt;
        spark.life -= dt * 2.1;
      }
      sparksRef.current = sparksRef.current.filter((spark) => spark.life > 0.02);

      const canvas = canvasRef.current;
      if (canvas) {
        const dpr = Math.min(window.devicePixelRatio || 1, 3);
        const rect = canvas.getBoundingClientRect();
        const pixelW = Math.max(1, Math.round(rect.width * dpr));
        const pixelH = Math.max(1, Math.round(rect.height * dpr));
        if (canvas.width !== pixelW || canvas.height !== pixelH) {
          canvas.width = pixelW;
          canvas.height = pixelH;
        }
        const ctx = canvas.getContext("2d");
        if (ctx) {
          const { scale, offsetX, offsetY } = viewportTransform(canvas.width, canvas.height);
          ctx.save();
          ctx.clearRect(0, 0, canvas.width, canvas.height);
          ctx.translate(offsetX, offsetY);
          ctx.scale(scale, scale);

          // Nocturnal glass vessel interior
          const wellGrad = ctx.createLinearGradient(0, ORRERY_RIM_Y, 0, ORRERY_WELL_BOTTOM);
          wellGrad.addColorStop(0, "rgba(255, 240, 204, 0.035)");
          wellGrad.addColorStop(0.65, "rgba(14, 12, 22, 0.34)");
          wellGrad.addColorStop(1, "rgba(8, 6, 14, 0.56)");
          ctx.beginPath();
          ctx.roundRect(
            ORRERY_WELL_LEFT,
            ORRERY_RIM_Y,
            ORRERY_WELL_RIGHT - ORRERY_WELL_LEFT,
            ORRERY_WELL_BOTTOM - ORRERY_RIM_Y,
            [6, 6, 22, 22]
          );
          ctx.fillStyle = wellGrad;
          ctx.fill();

          // Subtle observatory starlight specks inside vessel
          ctx.fillStyle = "rgba(245, 228, 186, 0.24)";
          for (const [sx, sy, sr] of STAR_SPECKS) {
            ctx.beginPath();
            ctx.arc(sx, sy, sr, 0, Math.PI * 2);
            ctx.fill();
          }

          // Delicate brass calibration ticks along inner walls
          ctx.strokeStyle = "rgba(229, 198, 134, 0.18)";
          ctx.lineWidth = 1;
          for (let tickY = ORRERY_RIM_Y + 48; tickY < ORRERY_WELL_BOTTOM - 28; tickY += 48) {
            ctx.beginPath();
            ctx.moveTo(ORRERY_WELL_LEFT + 2, tickY);
            ctx.lineTo(ORRERY_WELL_LEFT + 11, tickY);
            ctx.moveTo(ORRERY_WELL_RIGHT - 2, tickY);
            ctx.lineTo(ORRERY_WELL_RIGHT - 11, tickY);
            ctx.stroke();
          }

          // Horizontal brass carrier rail for the poised sphere
          ctx.save();
          ctx.beginPath();
          ctx.moveTo(ORRERY_WELL_LEFT + 6, ORRERY_DROP_Y);
          ctx.lineTo(ORRERY_WELL_RIGHT - 6, ORRERY_DROP_Y);
          ctx.strokeStyle = "rgba(229, 198, 134, 0.16)";
          ctx.lineWidth = 1.5;
          ctx.stroke();
          ctx.restore();

          // Open-top brass vessel frame
          ctx.beginPath();
          ctx.moveTo(ORRERY_WELL_LEFT, ORRERY_RIM_Y - 6);
          ctx.lineTo(ORRERY_WELL_LEFT, ORRERY_WELL_BOTTOM - 22);
          ctx.quadraticCurveTo(ORRERY_WELL_LEFT, ORRERY_WELL_BOTTOM, ORRERY_WELL_LEFT + 22, ORRERY_WELL_BOTTOM);
          ctx.lineTo(ORRERY_WELL_RIGHT - 22, ORRERY_WELL_BOTTOM);
          ctx.quadraticCurveTo(ORRERY_WELL_RIGHT, ORRERY_WELL_BOTTOM, ORRERY_WELL_RIGHT, ORRERY_WELL_BOTTOM - 22);
          ctx.lineTo(ORRERY_WELL_RIGHT, ORRERY_RIM_Y - 6);
          ctx.strokeStyle = "rgba(229, 198, 134, 0.56)";
          ctx.lineWidth = 2.2;
          ctx.lineCap = "round";
          ctx.stroke();

          // Rim line + smooth overflow warning meter
          const warnRatio = Math.min(1, state.overflowTimer / ORRERY_OVERFLOW_LIMIT);
          ctx.save();
          ctx.setLineDash([5, 6]);
          ctx.beginPath();
          ctx.moveTo(ORRERY_WELL_LEFT + 6, ORRERY_RIM_Y);
          ctx.lineTo(ORRERY_WELL_RIGHT - 6, ORRERY_RIM_Y);
          ctx.strokeStyle = warnRatio > 0.02
            ? "rgba(224, 114, 92, 0.4)"
            : "rgba(229, 198, 134, 0.24)";
          ctx.lineWidth = 1.3;
          ctx.stroke();
          if (warnRatio > 0.02) {
            const pulse = 0.72 + 0.28 * Math.sin(now * 0.014);
            const span = (ORRERY_WELL_RIGHT - ORRERY_WELL_LEFT - 12) * warnRatio;
            const centerX = (ORRERY_WELL_LEFT + ORRERY_WELL_RIGHT) * 0.5;
            ctx.setLineDash([]);
            ctx.beginPath();
            ctx.moveTo(centerX - span * 0.5, ORRERY_RIM_Y);
            ctx.lineTo(centerX + span * 0.5, ORRERY_RIM_Y);
            ctx.strokeStyle = `rgba(235, 112, 88, ${pulse.toFixed(2)})`;
            ctx.lineWidth = 3;
            ctx.stroke();
          }
          ctx.restore();

          // Aiming drop beam + ghost landing circle + poised sphere
          const readyToDrop = !state.overflowed && now - lastDropRef.current >= DROP_COOLDOWN_MS;
          if (!state.overflowed) {
            const aimX = clampDropX(aimXRef.current, state.currentTier);
            aimXRef.current = aimX;
            const currentSpec = ORRERY_TIERS[state.currentTier];
            const currentRadius = currentSpec.radius;
            const landingY = computeDropLandingY(state, aimX, state.currentTier);
            const activelyAiming = pointerIdRef.current !== null;

            ctx.save();
            ctx.setLineDash([3, 5]);
            ctx.beginPath();
            ctx.moveTo(aimX, ORRERY_DROP_Y + currentRadius + 4);
            ctx.lineTo(aimX, Math.max(ORRERY_DROP_Y + currentRadius + 4, landingY - currentRadius));
            ctx.strokeStyle = activelyAiming ? currentSpec.highlight : "rgba(240, 215, 156, 0.24)";
            ctx.globalAlpha = activelyAiming ? 0.52 : 1;
            ctx.lineWidth = activelyAiming ? 1.6 : 1.15;
            ctx.stroke();
            if (activelyAiming && landingY > ORRERY_RIM_Y) {
              ctx.setLineDash([4, 4]);
              ctx.beginPath();
              ctx.arc(aimX, landingY, currentRadius, 0, Math.PI * 2);
              ctx.strokeStyle = currentSpec.highlight;
              ctx.globalAlpha = 0.38;
              ctx.lineWidth = 1.5;
              ctx.stroke();
            }
            ctx.restore();

            drawOrb(ctx, state.currentTier, aimX, ORRERY_DROP_Y, readyToDrop ? 1 : 0.84, readyToDrop ? 1 : 0.45, 0);
          }

          // Active spheres inside vessel
          const reduced = Boolean(reducedMotionQuery?.matches);
          for (const orb of state.orbs) {
            const popScale = reduced || orb.pop <= 0
              ? 1
              : 1 + Math.sin(orb.pop * Math.PI) * 0.12;
            drawOrb(ctx, orb.tier, orb.x, orb.y, popScale, 1, orb.angle);
          }

          // Merge halos
          for (const ring of ringsRef.current) {
            ctx.save();
            ctx.beginPath();
            ctx.arc(ring.x, ring.y, ring.radius, 0, Math.PI * 2);
            ctx.strokeStyle = ring.color;
            ctx.globalAlpha = Math.max(0, ring.alpha);
            ctx.lineWidth = 2.6;
            ctx.stroke();
            ctx.restore();
          }

          // Subtle merge sparks
          for (const spark of sparksRef.current) {
            ctx.save();
            ctx.globalAlpha = Math.max(0, spark.life);
            ctx.fillStyle = spark.color;
            ctx.beginPath();
            ctx.arc(spark.x, spark.y, 2.2 * spark.life, 0, Math.PI * 2);
            ctx.fill();
            ctx.restore();
          }

          // Floating score popups
          for (const popup of popupsRef.current) {
            ctx.save();
            ctx.globalAlpha = Math.max(0, Math.min(1, popup.alpha * 1.4));
            ctx.font = popup.cascade
              ? "700 15px \"JetBrains Mono\", monospace"
              : "700 13px \"JetBrains Mono\", monospace";
            ctx.textAlign = "center";
            ctx.fillStyle = popup.cascade ? "#fff3c4" : "#f0d79c";
            ctx.shadowColor = "rgba(0, 0, 0, 0.72)";
            ctx.shadowBlur = 6;
            ctx.fillText(popup.text, popup.x, popup.y);
            ctx.restore();
          }

          ctx.restore();
        }
      }

      resting = isAtRest(state, dt)
        && canRest
        && !dirtySaveRef.current
        && now - lastDropRef.current >= DROP_COOLDOWN_MS
        && ringsRef.current.length + popupsRef.current.length + sparksRef.current.length === 0;
      return !resting;
    };

    const loop = createDrawLoop(renderFrame);
    const wake = () => {
      // The time spent resting is not time the spheres fell through.
      if (resting) lastTime = performance.now();
      resting = false;
      loop.wake();
    };
    wakeRef.current = wake;
    wake();

    const canvas = canvasRef.current;
    const resize = canRest && canvas ? new ResizeObserver(wake) : null;
    if (canvas) resize?.observe(canvas);
    const appearance = new MutationObserver(wake);
    appearance.observe(document.documentElement, {
      attributeFilter: ["class", "data-dark-theme", "data-light-theme"]
    });
    window.addEventListener("resize", wake);
    window.addEventListener("pageshow", wake);
    document.addEventListener("visibilitychange", wake);
    canvas?.addEventListener("contextrestored", wake);
    reducedMotionQuery?.addEventListener?.("change", wake);
    return () => {
      loop.stop();
      wakeRef.current = () => {};
      resize?.disconnect();
      appearance.disconnect();
      window.removeEventListener("resize", wake);
      window.removeEventListener("pageshow", wake);
      document.removeEventListener("visibilitychange", wake);
      canvas?.removeEventListener("contextrestored", wake);
      reducedMotionQuery?.removeEventListener?.("change", wake);
      if (engineRef.current) writeOrrerySave(engineRef.current);
    };
  }, [syncHud]);

  const toWorldX = (clientX: number) => {
    const canvas = canvasRef.current;
    if (!canvas) return ORRERY_WORLD_WIDTH / 2;
    const rect = canvas.getBoundingClientRect();
    if (!rect.width || !rect.height) return ORRERY_WORLD_WIDTH / 2;
    const { scale, offsetX } = viewportTransform(rect.width, rect.height);
    return (clientX - rect.left - offsetX) / scale;
  };

  const performDrop = (targetX: number) => {
    const state = engineRef.current!;
    const now = performance.now();
    if (state.overflowed || now - lastDropRef.current < DROP_COOLDOWN_MS) return;
    lastDropRef.current = now;
    const clamped = clampDropX(targetX, state.currentTier);
    aimXRef.current = clamped;
    const dropped = dropOrreryOrb(state, clamped);
    if (!dropped) return;
    haptic("light");
    dirtySaveRef.current = true;
    wakeRef.current();
    writeOrrerySave(state);
    syncHud(false);
  };

  const handleSwap = () => {
    const state = engineRef.current!;
    if (!swapOrreryNext(state)) return;
    aimXRef.current = clampDropX(aimXRef.current, state.currentTier);
    wakeRef.current();
    haptic("light");
    setMessage(`Swapped to ${ORRERY_TIERS[state.currentTier].name}.`);
    writeOrrerySave(state);
    syncHud(false);
  };

  const resetVessel = (confirmed = false) => {
    const state = engineRef.current!;
    if (!confirmed && state.orbs.length > 0 && !state.overflowed && !confirmReset) {
      setConfirmReset(true);
      setMessage("Tap again to pour a fresh vessel.");
      return;
    }
    haptic("light");
    setConfirmReset(false);
    ringsRef.current = [];
    popupsRef.current = [];
    sparksRef.current = [];
    engineRef.current = createOrreryState(state.bestScore, state.highestTier);
    aimXRef.current = ORRERY_WORLD_WIDTH / 2;
    wakeRef.current();
    writeOrrerySave(engineRef.current);
    setMessage("A fresh vessel. Slide to aim and lift to drop.");
    syncHud(false);
  };

  const nextTierSpec = ORRERY_TIERS[hud.nextTier];

  return <section className="game-card match-game orrery-game" aria-label="Orrery game">
    <div className="game-title-row">
      <span className="game-mark"><Orbit size={22} /></span>
      <div><span className="section-label">Celestial merge</span><h2>Orrery</h2></div>
      <span className="game-controls">
        <button
          type="button"
          className={`orrery-swap-pill ${hud.canSwap && !hud.overflowed ? "" : "used"}`}
          disabled={!hud.canSwap || hud.overflowed}
          onClick={handleSwap}
          aria-label={`Swap with next sphere: ${nextTierSpec.name}`}
        >
          <span
            className="orrery-next-orb"
            style={{
              background: `radial-gradient(circle at 32% 30%, ${nextTierSpec.highlight}, ${nextTierSpec.fill} 55%, ${nextTierSpec.rim})`
            }}
            aria-hidden="true"
          />
          <span className="orrery-next-label">
            <span>Next</span>
            <ArrowLeftRight size={11} />
          </span>
        </button>
        <button
          className={`game-reset ${confirmReset ? "armed" : ""}`}
          type="button"
          onClick={() => resetVessel()}
          aria-label={confirmReset ? "Tap again to restart Orrery" : "New vessel"}
        >
          <RotateCcw size={16} />
        </button>
      </span>
    </div>
    <div className="game-tallies">
      <div className="match-record">
        <span>Best · Highest</span>
        <strong>{hud.bestScore} · {ORRERY_TIERS[hud.highestTier].name}</strong>
      </div>
      <div className="match-score">
        <span>Score</span>
        <strong className={scorePulse ? "score-bump" : ""} key={scorePulse}>{hud.score}</strong>
      </div>
    </div>
    <div className="match-play-area">
      <div className="match-board-frame">
        <div
          className="match-board orrery-board"
          tabIndex={0}
          role="application"
          aria-label={`Orrery vessel. Holding ${ORRERY_TIERS[hud.currentTier].name}, next ${nextTierSpec.name}. Arrow keys aim, Space drops, S swaps.`}
          onKeyDown={(event) => {
            if (event.target !== event.currentTarget && (event.target as HTMLElement | null)?.closest("button, a, input, select, textarea")) {
              return;
            }
            if (event.key === "ArrowLeft") {
              event.preventDefault();
              aimXRef.current = clampDropX(aimXRef.current - 18, engineRef.current!.currentTier);
              wakeRef.current();
            } else if (event.key === "ArrowRight") {
              event.preventDefault();
              aimXRef.current = clampDropX(aimXRef.current + 18, engineRef.current!.currentTier);
              wakeRef.current();
            } else if (event.key === " " || event.key === "Enter") {
              event.preventDefault();
              performDrop(aimXRef.current);
            } else if (event.key.toLowerCase() === "s") {
              event.preventDefault();
              handleSwap();
            }
          }}
        >
          <div className="orrery-stage">
            <canvas
              ref={canvasRef}
              className="orrery-canvas"
              onPointerDown={(event) => {
                if (event.pointerType === "mouse" && event.button !== 0) return;
                if (pointerIdRef.current !== null || engineRef.current?.overflowed) return;
                pointerIdRef.current = event.pointerId;
                aimXRef.current = clampDropX(toWorldX(event.clientX), engineRef.current!.currentTier);
                wakeRef.current();
                event.currentTarget.setPointerCapture(event.pointerId);
              }}
              onPointerMove={(event) => {
                if (pointerIdRef.current !== event.pointerId) return;
                aimXRef.current = clampDropX(toWorldX(event.clientX), engineRef.current!.currentTier);
                wakeRef.current();
              }}
              onPointerUp={(event) => {
                if (pointerIdRef.current !== event.pointerId) return;
                pointerIdRef.current = null;
                wakeRef.current();
                performDrop(toWorldX(event.clientX));
              }}
              onPointerCancel={(event) => {
                if (pointerIdRef.current === event.pointerId) pointerIdRef.current = null;
                wakeRef.current();
              }}
              onLostPointerCapture={(event) => {
                if (pointerIdRef.current === event.pointerId) pointerIdRef.current = null;
                wakeRef.current();
              }}
            />
          </div>

          <div className="orrery-order" aria-hidden="true">
            {ORRERY_TIERS.map((tier, index) => {
              const diameter = Math.round(9 + index * 1.15);
              const discovered = index <= hud.highestTier;
              const held = index === hud.currentTier;
              return <span
                key={tier.name}
                className={[
                  "orrery-order-dot",
                  discovered ? "discovered" : "",
                  held ? "held" : ""
                ].filter(Boolean).join(" ")}
                style={{
                  width: `${diameter}px`,
                  height: `${diameter}px`,
                  background: `radial-gradient(circle at 32% 30%, ${tier.highlight}, ${tier.fill} 55%, ${tier.rim})`
                }}
              />;
            })}
          </div>

          {hud.overflowed && <div className="shelf-done">
            <strong>Vessel full</strong>
            <span>Score {hud.score} · Best {hud.bestScore}</span>
            <button type="button" onClick={() => resetVessel(true)}>Pour again</button>
          </div>}
        </div>
      </div>
      <p className="game-message" aria-live="polite">{message}</p>
    </div>
  </section>;
}
