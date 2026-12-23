/** The games. */
import { int, list, odd, pick, r } from "./kit.mjs";
export default async function ({ rule, load }) {
  const g = await load("games"), f = await load("folioEngine"), o = await load("orreryEngine");
  const chance = (seed) => () => { seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }, seed = () => int(0, 2 ** 32 - 1);
  rule("chance", (s) => { const c = chance(s); return [c(), c(), c(), c(), c()]; }, { random: () => [seed()] });

  // matching: Blood numbers the 49 cells row by row
  const rows = (c) => Array.from({ length: 7 }, (_, i) => c.slice(i * 7, i * 7 + 7)), cell = (i) => ({ row: Math.floor(i / 7), col: i % 7 }), cells = () => { const kinds = pick(2, 3, 6, 6); return Array.from({ length: 49 }, () => int(0, kinds - 1)); }, seven = (b) => (b.length === 7 && b[0].length === 7 ? [b.flat()] : null);
  rule("cellsAreAdjacent", (a, b) => g.cellsAreAdjacent(cell(a), cell(b)), { random: () => { const a = int(0, 48); return [a, Math.max(0, Math.min(48, a + pick(1, -1, 7, -7, 6, 8, 0, 2)))]; }, recorded: () => null });
  rule("findMatches", (c) => [...g.findMatches(rows(c))].map((k) => { const [a, b] = k.split(":"); return a * 7 + +b; }).sort((a, b) => a - b), { random: () => [cells()], recorded: seven });
  rule("hasLegalMove", (c) => g.hasLegalMove(rows(c)), { random: () => { const k = r(); return [k < .5 ? cells() : Array.from({ length: 49 }, (_, i) => (i % 7 + 2 * Math.floor(i / 7)) % 5 + (r() < .03 ? 1 : 0))]; }, recorded: seven });
  rule("makeMatchBoard", (s) => g.makeMatchBoard(chance(s)).flat(), { random: () => [seed()], runs: 300, recorded: () => null }); rule("collapseMatches", (c, s) => g.collapseMatches(rows(c), g.findMatches(rows(c)), chance(s)).flat(), { random: () => [cells(), seed()] });

  const word = (s) => s.map((x) => x.join("")), stack = (s) => s.map((w) => [...w].map(Number)), stacks = () => { const n = int(2, 7), k = int(1, 5); return Array.from({ length: n }, () => Array.from({ length: pick(0, 1, 2, 3, 4, 4) }, () => (r() < .5 ? 0 : int(0, k))).join("")); }, fits = (s, ...a) => (s.length <= 9 && s.every((x) => x.length <= 4 && x.every((c) => c < 10)) ? [word(s), ...a] : null);
  rule("shelfMoveCount", (s, a, b) => g.shelfMoveCount(stack(s), a, b), { random: () => [stacks(), int(0, 7), int(0, 7)], recorded: fits }); rule("moveShelfBooks", (s, a, b) => word(g.moveShelfBooks(stack(s), a, b)), { random: () => [stacks(), int(0, 6), int(0, 6)], recorded: fits });
  rule("shelfWords", (s) => [g.shelvesSorted(stack(s)), g.shelvedCount(stack(s)), g.shelfHasMove(stack(s))], { random: () => [stacks()] });
  rule("shelfSolution", (s, n) => { const x = g.shelfSolution(stack(s), n); return Array.isArray(x) ? x.map((y) => [y.from, y.to]) : x; }, { random: () => [r() < .5 ? stacks() : word(g.dealShelves(int(3, 6), chance(seed()))), pick(40, 300, 3000)], runs: 400, recorded: (s, n) => fits(s, n ?? 40000) });
  rule("shelfColorsForLevel", g.shelfColorsForLevel, { fixed: Array.from({ length: 12 }, (_, i) => [i]) }); rule("dealShelves", (s, n) => word(g.dealShelves(n, chance(s))), { random: () => [seed(), int(4, 7)], runs: 200, recorded: () => null });

  const tiles = (n) => g.shuffled(Array.from({ length: n * n }, (_, i) => i), chance(seed())), size = () => pick(3, 4, 5);
  rule("slideTiles", g.slideTiles, { random: () => { const n = size(); return [tiles(n), n, int(-1, n * n)]; } }); rule("slideFromArrow", g.slideFromArrow, { random: () => { const n = size(); return [tiles(n), n, pick("ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Enter")]; } });
  rule("slideWords", (t, n) => [g.slideSolvable(t, n), g.slideSolved(t)], { random: () => { const n = size(); return [r() < .1 ? Array.from({ length: n * n }, (_, i) => i) : tiles(n), n]; } }); rule("shuffleSlide", (s, n) => g.shuffleSlide(n, chance(s)), { random: () => [seed(), size()] });

  // Folio
  rule("dropIntervalMs", f.dropIntervalMs, { random: () => [int(-2, 20)] });
  const state = (s) => ({ ...s, active: { ...s.active }, queue: [...s.queue] }), bits = (l) => l && [l.clearedRows.reduce((a, x) => a | (1 << x), 0), l.points];
  const play = (s, best, raw, steps) => {
    const c = chance(s); let x = best !== null ? f.createFolioState(best, c) : f.hydrateFolioSave(raw, c); const out = [state(x)];
    for (const [op, a, b] of steps) { let said; const take = (y) => { said = y !== null; if (y) x = y; }; if (op === "move") take(f.moveActive(x, a, b)); else if (op === "turn") take(f.rotateActive(x, a)); else if (op === "hold") take(f.holdActive(x, c)); else if (op === "ghost") said = f.computeGhostRow(x.board, x.active); else { const l = op === "lock" ? f.lockActive(x, a, c) : f.hardDropActive(x, c); said = bits(l); if (l) x = l.state; } out.push([said, state(x)]); }
    return out;
  };
  const steps = () => Array.from({ length: 160 }, () => pick(["move", 0, pick(-1, 1)], ["move", 0, pick(-1, 1)], ["move", 1, 0], ["turn", pick(1, -1)], ["hold"], ["ghost"], ["drop"], ["drop"], ...(r() < .05 ? [["lock", 3]] : []))), well = () => { const fill = r() * .95; return Array.from({ length: 18 }, (_, y) => Array.from({ length: 10 }, (_, x) => (y > 5 && r() < fill && x !== 4 ? int(1, 7) : 0))); }, K = [..."IOTSZJL"];
  const saved = () => { const s = { board: well(), active: { kind: pick(...K), rot: pick(0, 1, 5, -1), row: pick(0, 1, 9), col: pick(3, -1, 8) }, hold: pick(null, ...K, "Q"), canHold: pick(true, false, undefined), queue: Array.from({ length: pick(0, 3, 7, 13) }, () => pick(...K)), score: pick(0, 12.7, -4, "x"), bestScore: pick(0, 99.5, -1), lines: pick(0, 9, 10, 25, 1.5), level: 9, combo: pick(0, 3, -1), gameOver: pick(false, false, false, true) }; const k = r(); if (k < .05) s.board.pop(); else if (k < .1) s.board[3][3] = 8; else if (k < .15) s.board[2].push(0); else if (k < .2) s.queue.push("W"); else if (k < .25) delete s.active; else if (k < .3) return pick(null, 5, "x", [], {}); return JSON.parse(JSON.stringify(s)); };
  rule("folioScript", play, { random: () => (r() < .5 ? [seed(), pick(0, 500.5, -3), null, steps()] : [seed(), null, saved(), steps()]), runs: 120 });

  // Orrery: every place and speed must be the same to the last bit after minutes of play
  rule("BODIES", () => o.ORRERY_TIERS.map((t) => [t.name, t.radius, t.score, t.fill, t.highlight, t.rim, t.glyph]), { fixed: [[]] });
  const world = (s) => [s.orbs.map((x) => ({ ...x })), s.currentTier, s.nextTier, s.score, s.bestScore, s.highestTier, s.combo, s.comboTimer, s.overflowTimer, s.overflowed, s.accumulator];
  const run = (s, best, high, raw, ops) => {
    const c = chance(s), x = best !== null ? o.createOrreryState(best, high, c) : o.hydrateOrrerySave(raw, c), out = [world(x)];
    for (const [op, a, n] of ops) { if (op === "drop") { const y = o.computeDropLandingY(x, a, x.currentTier); out.push([o.dropOrreryOrb(x, a, c) !== null, y]); } else if (op === "swap") out.push(o.swapOrreryNext(x)); else if (op === "save") out.push(o.serializeOrreryState(x)); else { const all = []; for (let i = 0; i < n; i++) all.push(...o.stepOrrery(x, a)); out.push([all, o.isOrrerySettled(x), world(x)]); } }
    return out;
  };
  const ops = (n) => Array.from({ length: n }, () => pick(["drop", pick(200, r() * 440 - 20)], ["drop", r() * 400], ["swap"], ["step", pick(1 / 60, 1 / 120, .05, .3, 0, -1), int(1, 60)], ["step", 1 / 60, 60], ["save"])), sky = () => (r() < .1 ? pick(null, 5, {}, []) : JSON.parse(JSON.stringify({ orbs: list(20, () => ({ tier: pick(int(0, 9), int(0, 9), 1.5, -1), x: pick(r() * 400, -5, null), y: r() * 340, angle: pick(undefined, r()) })), currentTier: pick(0, 4, 5, "x"), nextTier: pick(1, 2, null), canSwap: pick(true, false, undefined), score: pick(0, 10.5), bestScore: pick(0, 7), highestTier: pick(0, 6, 10) })));
  rule("orreryScript", run, { random: () => (r() < .5 ? [seed(), pick(0, 99.9), pick(0, 3, 12), null, ops(80)] : [seed(), null, null, sky(), ops(80)]), runs: 60 });
}
