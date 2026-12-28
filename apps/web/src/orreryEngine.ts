// Orrery — celestial drop-and-merge rigid-body physics engine.
// Uses a fixed 120Hz timestep with multi-iteration impulse + positional solver
// and true 2D rotational rolling friction so spheres feel weighty, rock-solid,
// and identical on 60Hz and 120Hz ProMotion screens.

export type OrreryTier = {
  readonly name: string;
  readonly radius: number;
  readonly score: number;
  readonly fill: string;
  readonly highlight: string;
  readonly rim: string;
  readonly glyph: string;
};

// Ten celestial bodies from tiny stardust up to a radiant golden sun.
// Every tier is distinguished by size, palette AND an engraved emblem so
// colour is never the sole cue.
export const ORRERY_TIERS: readonly OrreryTier[] = [
  { name: "Spark", radius: 13, score: 2, fill: "#d9b977", highlight: "#fff4d6", rim: "#8b6930", glyph: "dot" },
  { name: "Ember", radius: 17.5, score: 4, fill: "#c25b49", highlight: "#f0a18e", rim: "#752c21", glyph: "spark" },
  { name: "Pebble", radius: 22.5, score: 8, fill: "#5a8c6e", highlight: "#a8d4b7", rim: "#2c4f3b", glyph: "band" },
  { name: "Crescent", radius: 28, score: 16, fill: "#4b7b91", highlight: "#9ecae0", rim: "#264656", glyph: "crescent" },
  { name: "Copper", radius: 34, score: 32, fill: "#b5743c", highlight: "#e8b580", rim: "#683c19", glyph: "cross" },
  { name: "Pearl", radius: 40.5, score: 64, fill: "#c7beb2", highlight: "#faf6ee", rim: "#6f675d", glyph: "crater" },
  { name: "Amber", radius: 47.5, score: 128, fill: "#c79234", highlight: "#f5d487", rim: "#744f14", glyph: "stripes" },
  { name: "Indigo", radius: 55, score: 256, fill: "#545694", highlight: "#a1a4e0", rim: "#2b2d5c", glyph: "compass" },
  { name: "Saturn", radius: 63, score: 512, fill: "#874f78", highlight: "#d49ec5", rim: "#4d2543", glyph: "ring" },
  { name: "Sun", radius: 72, score: 1024, fill: "#d9a43b", highlight: "#fff2bd", rim: "#875b12", glyph: "sun" }
] as const;

const ORRERY_DROP_TIERS = 5;
export const ORRERY_WORLD_WIDTH = 400;
export const ORRERY_WORLD_HEIGHT = 352;
export const ORRERY_WELL_LEFT = 18;
export const ORRERY_WELL_RIGHT = 382;
export const ORRERY_WELL_BOTTOM = 342;
export const ORRERY_RIM_Y = 78;
export const ORRERY_DROP_Y = 38;
export const ORRERY_NOVA_BONUS = 2500;
export const ORRERY_OVERFLOW_LIMIT = 2.8;

const FIXED_DT = 1 / 120;
const MAX_SUBSTEPS = 8;
const SOLVER_ITERATIONS = 8;
const GRAVITY = 1750;
const LINEAR_DRAG = Math.exp(-0.22 * FIXED_DT);
const ANGULAR_DRAG = Math.exp(-1.1 * FIXED_DT);
const RESTITUTION = 0.16;
const RESTITUTION_SPEED_THRESHOLD = 65;
const PAIR_FRICTION = 0.24;
const FLOOR_FRICTION = 0.42;
const WALL_FRICTION = 0.26;
const COMBO_WINDOW = 1.25;
const GRACE_AGE = 1.15;

export type OrreryOrb = {
  id: number;
  tier: number;
  x: number;
  y: number;
  vx: number;
  vy: number;
  angle: number;
  omega: number;
  age: number;
  pop: number;
};

export type OrreryMergeEvent = {
  x: number;
  y: number;
  tier: number;
  nova: boolean;
  points: number;
  combo: number;
};

export type OrreryState = {
  orbs: OrreryOrb[];
  nextId: number;
  currentTier: number;
  nextTier: number;
  canSwap: boolean;
  score: number;
  bestScore: number;
  highestTier: number;
  combo: number;
  comboTimer: number;
  overflowTimer: number;
  overflowed: boolean;
  accumulator: number;
};

export type OrrerySavedOrb = { tier: number; x: number; y: number; angle?: number };
export type OrrerySave = {
  orbs: OrrerySavedOrb[];
  currentTier: number;
  nextTier: number;
  canSwap: boolean;
  score: number;
  bestScore: number;
  highestTier: number;
};

function pickDropTier(random = Math.random, highestTier = 0): number {
  const maxPool = Math.min(ORRERY_DROP_TIERS, Math.max(3, highestTier + 1));
  const weights = [30, 27, 21, 14, 8].slice(0, maxPool);
  const total = weights.reduce((sum, weight) => sum + weight, 0);
  let cursor = random() * total;
  for (let tier = 0; tier < weights.length; tier += 1) {
    cursor -= weights[tier];
    if (cursor <= 0) return tier;
  }
  return 0;
}

export function clampDropX(x: number, tier: number): number {
  const radius = ORRERY_TIERS[Math.max(0, Math.min(ORRERY_TIERS.length - 1, tier))].radius;
  const minX = ORRERY_WELL_LEFT + radius + 3;
  const maxX = ORRERY_WELL_RIGHT - radius - 3;
  return Math.max(minX, Math.min(maxX, x));
}

/** Computes where a sphere dropped at `x` will first make contact so the aim line stops cleanly there. */
export function computeDropLandingY(state: OrreryState, x: number, tier: number): number {
  const radius = ORRERY_TIERS[Math.max(0, Math.min(ORRERY_TIERS.length - 1, tier))].radius;
  let landingY = ORRERY_WELL_BOTTOM - radius;
  for (const orb of state.orbs) {
    const combined = radius + ORRERY_TIERS[orb.tier].radius;
    const dx = Math.abs(x - orb.x);
    if (dx >= combined) continue;
    const contactY = orb.y - Math.sqrt(combined * combined - dx * dx);
    if (contactY >= ORRERY_DROP_Y && contactY < landingY) {
      landingY = contactY;
    }
  }
  return landingY;
}

export function createOrreryState(bestScore = 0, highestTier = 0, random = Math.random): OrreryState {
  return {
    orbs: [],
    nextId: 1,
    currentTier: pickDropTier(random, 0),
    nextTier: pickDropTier(random, 0),
    canSwap: true,
    score: 0,
    bestScore: Math.max(0, Math.floor(bestScore)),
    highestTier: Math.max(0, Math.min(ORRERY_TIERS.length - 1, Math.floor(highestTier))),
    combo: 0,
    comboTimer: 0,
    overflowTimer: 0,
    overflowed: false,
    accumulator: 0
  };
}

export function serializeOrreryState(state: OrreryState): OrrerySave {
  return {
    orbs: state.overflowed
      ? []
      : state.orbs.map((orb) => ({
          tier: orb.tier,
          x: Math.round(orb.x * 10) / 10,
          y: Math.round(orb.y * 10) / 10,
          angle: Math.round(orb.angle * 100) / 100
        })),
    currentTier: state.currentTier,
    nextTier: state.nextTier,
    canSwap: state.canSwap,
    score: state.overflowed ? 0 : state.score,
    bestScore: state.bestScore,
    highestTier: state.highestTier
  };
}

export function hydrateOrrerySave(raw: unknown, random = Math.random): OrreryState {
  if (!raw || typeof raw !== "object") return createOrreryState(0, 0, random);
  const data = raw as Partial<OrrerySave>;
  const bestScore = typeof data.bestScore === "number" && Number.isFinite(data.bestScore) && data.bestScore > 0
    ? Math.floor(data.bestScore)
    : 0;
  const highestTier = typeof data.highestTier === "number" && Number.isInteger(data.highestTier) && data.highestTier >= 0 && data.highestTier < ORRERY_TIERS.length
    ? data.highestTier
    : 0;
  const score = typeof data.score === "number" && Number.isFinite(data.score) && data.score > 0
    ? Math.floor(data.score)
    : 0;
  const validTier = (value: unknown): value is number =>
    typeof value === "number" && Number.isInteger(value) && value >= 0 && value < ORRERY_DROP_TIERS;
  const orbs: OrreryOrb[] = [];
  let nextId = 1;
  if (Array.isArray(data.orbs)) {
    for (const item of data.orbs.slice(0, 64)) {
      if (!item || typeof item !== "object") continue;
      const saved = item as Partial<OrrerySavedOrb>;
      if (
        typeof saved.tier !== "number" || !Number.isInteger(saved.tier) ||
        saved.tier < 0 || saved.tier >= ORRERY_TIERS.length ||
        typeof saved.x !== "number" || !Number.isFinite(saved.x) ||
        typeof saved.y !== "number" || !Number.isFinite(saved.y)
      ) continue;
      const radius = ORRERY_TIERS[saved.tier].radius;
      const x = Math.max(ORRERY_WELL_LEFT + radius, Math.min(ORRERY_WELL_RIGHT - radius, saved.x));
      const y = Math.max(ORRERY_DROP_Y, Math.min(ORRERY_WELL_BOTTOM - radius, saved.y));
      const angle = typeof saved.angle === "number" && Number.isFinite(saved.angle) ? saved.angle : 0;
      const age = y <= ORRERY_DROP_Y + 6 ? 0 : GRACE_AGE + 1;
      orbs.push({ id: nextId++, tier: saved.tier, x, y, vx: 0, vy: 0, angle, omega: 0, age, pop: 0 });
    }
  }
  return {
    orbs,
    nextId,
    currentTier: validTier(data.currentTier) ? data.currentTier : pickDropTier(random, highestTier),
    nextTier: validTier(data.nextTier) ? data.nextTier : pickDropTier(random, highestTier),
    canSwap: typeof data.canSwap === "boolean" ? data.canSwap : true,
    score,
    bestScore: Math.max(bestScore, score),
    highestTier: Math.max(highestTier, ...orbs.map((orb) => orb.tier)),
    combo: 0,
    comboTimer: 0,
    overflowTimer: 0,
    overflowed: false,
    accumulator: 0
  };
}

export function swapOrreryNext(state: OrreryState): boolean {
  if (state.overflowed || !state.canSwap) return false;
  [state.currentTier, state.nextTier] = [state.nextTier, state.currentTier];
  state.canSwap = false;
  return true;
}

export function dropOrreryOrb(state: OrreryState, x: number, random = Math.random): OrreryOrb | null {
  if (state.overflowed) return null;
  const tier = state.currentTier;
  const orb: OrreryOrb = {
    id: state.nextId++,
    tier,
    x: clampDropX(x, tier),
    y: ORRERY_DROP_Y,
    vx: (random() - 0.5) * 3,
    vy: 0,
    angle: 0,
    omega: 0,
    age: 0,
    pop: 0.25
  };
  state.orbs.push(orb);
  state.currentTier = state.nextTier;
  state.nextTier = pickDropTier(random, state.highestTier);
  state.canSwap = true;
  state.highestTier = Math.max(state.highestTier, tier);
  return orb;
}

export function isOrrerySettled(state: OrreryState): boolean {
  return state.orbs.every((orb) => Math.hypot(orb.vx, orb.vy) < 10 && Math.abs(orb.omega) < 0.2 && orb.age > 0.45);
}

const REST_SECONDS = 0.5;

/**
 * Watches for the moment the vessel is completely still, so its picture need
 * not be drawn again until a hand moves something. A crowded vessel may never
 * get there: its spheres can keep turning in place, and that motion stays.
 */
export function createOrreryRestWatch(): (state: OrreryState, dt: number) => boolean {
  let pose: number[] = [];
  let still = 0;
  return (state, dt) => {
    const next = state.orbs.flatMap((orb) => [orb.id, orb.x, orb.y, orb.angle, orb.pop]);
    // Exactly equal, not close: a slow roll can still end in a merge.
    const same = next.length === pose.length && next.every((value, index) => value === pose[index]);
    pose = next;
    still = same ? still + dt : 0;
    return still >= REST_SECONDS
      && state.comboTimer === 0
      && state.overflowTimer === 0
      && state.orbs.every((orb) => orb.age > GRACE_AGE);
  };
}

function solveWalls(orb: OrreryOrb, applyVelocity: boolean) {
  const r = ORRERY_TIERS[orb.tier].radius;
  const mass = r * r;
  const invMass = 1 / mass;
  const invInertia = 2 / (mass * r * r);

  // Floor
  if (orb.y + r > ORRERY_WELL_BOTTOM) {
    orb.y = ORRERY_WELL_BOTTOM - r;
    if (applyVelocity && orb.vy > 0) {
      const e = orb.vy > RESTITUTION_SPEED_THRESHOLD ? RESTITUTION : 0;
      const jn = -(1 + e) * orb.vy / invMass;
      orb.vy += jn * invMass;
      // Tangential rolling friction along floor: contact vel = vx - omega * r
      const vt = orb.vx - orb.omega * r;
      const effInv = invMass + r * r * invInertia;
      const maxJt = Math.abs(jn) * FLOOR_FRICTION + (GRAVITY * FIXED_DT * mass) * FLOOR_FRICTION;
      const jt = Math.max(-maxJt, Math.min(maxJt, -vt / effInv));
      orb.vx += jt * invMass;
      orb.omega -= jt * r * invInertia;
    }
  }

  // Left wall
  if (orb.x - r < ORRERY_WELL_LEFT) {
    orb.x = ORRERY_WELL_LEFT + r;
    if (applyVelocity && orb.vx < 0) {
      const e = -orb.vx > RESTITUTION_SPEED_THRESHOLD ? RESTITUTION : 0;
      const jn = -(1 + e) * orb.vx / invMass;
      orb.vx += jn * invMass;
      const vt = orb.vy + orb.omega * r;
      const effInv = invMass + r * r * invInertia;
      const maxJt = Math.abs(jn) * WALL_FRICTION;
      const jt = Math.max(-maxJt, Math.min(maxJt, -vt / effInv));
      orb.vy += jt * invMass;
      orb.omega += jt * r * invInertia;
    }
  }

  // Right wall
  if (orb.x + r > ORRERY_WELL_RIGHT) {
    orb.x = ORRERY_WELL_RIGHT - r;
    if (applyVelocity && orb.vx > 0) {
      const e = orb.vx > RESTITUTION_SPEED_THRESHOLD ? RESTITUTION : 0;
      const jn = -(1 + e) * orb.vx / invMass;
      orb.vx += jn * invMass;
      const vt = orb.vy - orb.omega * r;
      const effInv = invMass + r * r * invInertia;
      const maxJt = Math.abs(jn) * WALL_FRICTION;
      const jt = Math.max(-maxJt, Math.min(maxJt, -vt / effInv));
      orb.vy += jt * invMass;
      orb.omega -= jt * r * invInertia;
    }
  }
}

function stepFixed(state: OrreryState, events: OrreryMergeEvent[]) {
  if (state.comboTimer > 0) {
    state.comboTimer = Math.max(0, state.comboTimer - FIXED_DT);
    if (state.comboTimer === 0) state.combo = 0;
  }

  // 1. Integrate forces & velocities
  for (const orb of state.orbs) {
    orb.age += FIXED_DT;
    if (orb.pop > 0) orb.pop = Math.max(0, orb.pop - FIXED_DT * 5.5);
    orb.vy += GRAVITY * FIXED_DT;
    orb.vx *= LINEAR_DRAG;
    orb.vy *= LINEAR_DRAG;
    orb.omega *= ANGULAR_DRAG;
    orb.x += orb.vx * FIXED_DT;
    orb.y += orb.vy * FIXED_DT;
    orb.angle += orb.omega * FIXED_DT;
  }

  // 2. Detect & process same-tier merges before constraint solving so the solver
  //    smoothly settles neighbours around the newly grown sphere.
  const mergedIds = new Set<number>();
  const spawned: OrreryOrb[] = [];

  for (let i = 0; i < state.orbs.length; i += 1) {
    const left = state.orbs[i];
    if (mergedIds.has(left.id)) continue;
    const leftRadius = ORRERY_TIERS[left.tier].radius;

    for (let j = i + 1; j < state.orbs.length; j += 1) {
      const right = state.orbs[j];
      if (mergedIds.has(right.id) || left.tier !== right.tier) continue;
      const rightRadius = ORRERY_TIERS[right.tier].radius;
      const dx = right.x - left.x;
      const dy = right.y - left.y;
      const mergeDist = leftRadius + rightRadius + 1.2;
      if (dx * dx + dy * dy > mergeDist * mergeDist) continue;

      mergedIds.add(left.id);
      mergedIds.add(right.id);
      const midX = (left.x + right.x) * 0.5;
      const midY = (left.y + right.y) * 0.5;
      const isNova = left.tier >= ORRERY_TIERS.length - 1;

      state.combo = state.comboTimer > 0 ? state.combo + 1 : 1;
      state.comboTimer = COMBO_WINDOW;
      const basePoints = isNova ? ORRERY_NOVA_BONUS : ORRERY_TIERS[left.tier + 1].score;
      const points = Math.round(basePoints * (1 + (state.combo - 1) * 0.35));
      state.score += points;
      if (state.score > state.bestScore) state.bestScore = state.score;

      if (!isNova) {
        const nextTier = left.tier + 1;
        const nextRadius = ORRERY_TIERS[nextTier].radius;
        spawned.push({
          id: state.nextId++,
          tier: nextTier,
          x: Math.max(ORRERY_WELL_LEFT + nextRadius, Math.min(ORRERY_WELL_RIGHT - nextRadius, midX)),
          y: Math.min(ORRERY_WELL_BOTTOM - nextRadius, midY),
          vx: (left.vx + right.vx) * 0.35,
          vy: Math.min((left.vy + right.vy) * 0.35, 0),
          angle: (left.angle + right.angle) * 0.5,
          omega: (left.omega + right.omega) * 0.3,
          age: Math.max(left.age, right.age),
          pop: 1
        });
        state.highestTier = Math.max(state.highestTier, nextTier);
      }

      events.push({
        x: midX,
        y: midY,
        tier: isNova ? left.tier : left.tier + 1,
        nova: isNova,
        points,
        combo: state.combo
      });
      break;
    }
  }

  if (mergedIds.size) {
    state.orbs = state.orbs.filter((orb) => !mergedIds.has(orb.id));
    state.orbs.push(...spawned);
  }

  // 3. Multi-iteration rigid-body velocity & position solver
  for (let iter = 0; iter < SOLVER_ITERATIONS; iter += 1) {
    const firstIter = iter === 0;
    for (let i = 0; i < state.orbs.length; i += 1) {
      const a = state.orbs[i];
      const rA = ORRERY_TIERS[a.tier].radius;
      const mA = rA * rA;
      const invMA = 1 / mA;
      const invIA = 2 / (mA * rA * rA);

      for (let j = i + 1; j < state.orbs.length; j += 1) {
        const b = state.orbs[j];
        const rB = ORRERY_TIERS[b.tier].radius;
        const minDist = rA + rB;
        const dx = b.x - a.x;
        const dy = b.y - a.y;
        const distSq = dx * dx + dy * dy;
        if (distSq >= minDist * minDist) continue;

        const dist = Math.sqrt(distSq);
        const nx = dist > 0.0001 ? dx / dist : 0;
        const ny = dist > 0.0001 ? dy / dist : -1;
        const overlap = minDist - dist;

        const mB = rB * rB;
        const invMB = 1 / mB;
        const invIB = 2 / (mB * rB * rB);
        const totalInvMass = invMA + invMB;

        // Positional separation
        const sep = Math.max(overlap - 0.04, 0) * 0.65 / totalInvMass;
        a.x -= nx * sep * invMA;
        a.y -= ny * sep * invMA;
        b.x += nx * sep * invMB;
        b.y += ny * sep * invMB;

        // Normal impulse + Coulomb rotational friction
        const rvx = b.vx - a.vx;
        const rvy = b.vy - a.vy;
        const velNormal = rvx * nx + rvy * ny;
        if (velNormal < 0) {
          const e = firstIter && -velNormal > RESTITUTION_SPEED_THRESHOLD ? RESTITUTION : 0;
          const jn = -(1 + e) * velNormal / totalInvMass;
          a.vx -= jn * nx * invMA;
          a.vy -= jn * ny * invMA;
          b.vx += jn * nx * invMB;
          b.vy += jn * ny * invMB;

          const tx = -ny;
          const ty = nx;
          const vt = (b.vx - a.vx) * tx + (b.vy - a.vy) * ty - b.omega * rB - a.omega * rA;
          const effTangentInv = totalInvMass + rA * rA * invIA + rB * rB * invIB;
          const maxJt = jn * PAIR_FRICTION;
          const jt = Math.max(-maxJt, Math.min(maxJt, -vt / effTangentInv));

          a.vx -= jt * tx * invMA;
          a.vy -= jt * ty * invMA;
          a.omega -= jt * rA * invIA;
          b.vx += jt * tx * invMB;
          b.vy += jt * ty * invMB;
          b.omega -= jt * rB * invIB;
        }
      }
      solveWalls(a, iter < 2);
    }
  }

  // 4. Micro-sleep damping for calm resting stacks
  for (const orb of state.orbs) {
    if (orb.age > 0.35 && Math.hypot(orb.vx, orb.vy) < 4.5 && Math.abs(orb.omega) < 0.08) {
      orb.vx *= 0.82;
      orb.vy *= 0.82;
      orb.omega *= 0.8;
    }
  }

  // 5. Overflow check (only settled spheres past drop grace count)
  const breaching = state.orbs.some((orb) => {
    const radius = ORRERY_TIERS[orb.tier].radius;
    return orb.age > GRACE_AGE && orb.y - radius < ORRERY_RIM_Y && Math.hypot(orb.vx, orb.vy) < 110;
  });
  if (breaching) {
    state.overflowTimer += FIXED_DT;
    if (state.overflowTimer >= ORRERY_OVERFLOW_LIMIT) {
      state.overflowed = true;
    }
  } else {
    state.overflowTimer = Math.max(0, state.overflowTimer - FIXED_DT * 2);
  }
}

/**
 * Advances the simulation by `rawDt` seconds using a fixed 120Hz accumulator
 * and returns any merge events that occurred during the frame.
 */
export function stepOrrery(state: OrreryState, rawDt: number): OrreryMergeEvent[] {
  if (state.overflowed) return [];
  const clampedDt = Math.min(Math.max(rawDt, 0), 0.05);
  if (clampedDt <= 0) return [];

  state.accumulator += clampedDt;
  const events: OrreryMergeEvent[] = [];
  let steps = 0;
  while (state.accumulator >= FIXED_DT && steps < MAX_SUBSTEPS && !state.overflowed) {
    stepFixed(state, events);
    state.accumulator -= FIXED_DT;
    steps += 1;
  }
  return events;
}
