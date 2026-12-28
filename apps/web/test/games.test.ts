import assert from "node:assert/strict";
import test from "node:test";
import {
  ORRERY_NOVA_BONUS,
  ORRERY_OVERFLOW_LIMIT,
  ORRERY_RIM_Y,
  ORRERY_TIERS,
  ORRERY_WELL_BOTTOM,
  ORRERY_WELL_LEFT,
  ORRERY_WELL_RIGHT,
  clampDropX,
  computeDropLandingY,
  createOrreryRestWatch,
  createOrreryState,
  dropOrreryOrb,
  hydrateOrrerySave,
  serializeOrreryState,
  stepOrrery,
  swapOrreryNext
} from "../src/orreryEngine.ts";
import {
  FOLIO_COLS,
  FOLIO_ROWS,
  TETROMINO_KINDS,
  computeGhostRow,
  createFolioState,
  dropIntervalMs,
  emptyFolioBoard,
  hardDropActive,
  holdActive,
  hydrateFolioSave,
  moveActive,
  rotateActive,
  shuffledBag
} from "../src/folioEngine.ts";
import {
  SHELF_CAPACITY,
  SLIDE_SIZES,
  cellsAreAdjacent,
  dealShelves,
  findMatches,
  hasLegalMove,
  makeMatchBoard,
  moveShelfBooks,
  shelfHasMove,
  shelfMoveCount,
  shelfSolution,
  shelvedCount,
  shelvesSolvable,
  shelvesSorted,
  shuffleSlide,
  slideFromArrow,
  slideSolvable,
  slideSolved,
  slideTiles,
  swapCells
} from "../src/games.ts";

test("dead boards are detected and never dealt", () => {
  // Period-2 rows cycling three disjoint kind pairs: no run exists and no
  // single swap can line up three of a kind.
  const pairs = [[0, 1], [2, 3], [4, 5]];
  const stuck = Array.from({ length: 7 }, (_, row) =>
    Array.from({ length: 7 }, (_, col) => pairs[row % 3][col % 2]));
  assert.equal(findMatches(stuck).size, 0);
  assert.equal(hasLegalMove(stuck), false);
  for (let round = 0; round < 25; round += 1) {
    assert.equal(hasLegalMove(makeMatchBoard()), true);
  }
});

test("finds horizontal and vertical runs", () => {
  const board = [
    [1, 1, 1, 2],
    [0, 2, 3, 2],
    [1, 3, 0, 2],
    [2, 0, 1, 3]
  ];
  assert.deepEqual([...findMatches(board)].sort(), ["0:0", "0:1", "0:2", "0:3", "1:3", "2:3"].sort());
});

test("only neighboring cells are valid swaps", () => {
  assert.equal(cellsAreAdjacent({ row: 1, col: 1 }, { row: 1, col: 2 }), true);
  assert.equal(cellsAreAdjacent({ row: 1, col: 1 }, { row: 2, col: 2 }), false);
  assert.deepEqual(swapCells([[0, 1], [2, 3]], { row: 0, col: 0 }, { row: 0, col: 1 }), [[1, 0], [2, 3]]);
});

test("a shelf move carries the whole top run, as far as there is room", () => {
  const stacks = [[0, 1, 1, 1], [2, 1], [3], []];
  assert.equal(shelfMoveCount(stacks, 0, 1), 2);
  assert.deepEqual(moveShelfBooks(stacks, 0, 1), [[0, 1], [2, 1, 1, 1], [3], []]);
  assert.equal(shelfMoveCount(stacks, 0, 3), 3);
  assert.equal(shelfMoveCount(stacks, 0, 2), 0, "a different colour on top refuses the books");
  assert.equal(shelfMoveCount(stacks, 3, 0), 0, "an empty stack has nothing to move");
  assert.equal(shelfMoveCount([[1], [1, 1, 1, 1]], 0, 1), 0, "a full stack takes nothing");
  assert.deepEqual(moveShelfBooks(stacks, 0, 2), stacks);
});

test("every dealt shelf is unsorted, complete and solvable", () => {
  for (const colors of [4, 5, 7]) {
    for (let round = 0; round < 6; round += 1) {
      const stacks = dealShelves(colors);
      assert.equal(stacks.length, colors + 2);
      assert.equal(shelvesSorted(stacks), false);
      assert.ok(shelvesSolvable(stacks));
      const counts = Array(colors).fill(0);
      stacks.flat().forEach((book) => { counts[book] += 1; });
      assert.deepEqual(counts, Array(colors).fill(SHELF_CAPACITY));
    }
  }
  assert.equal(shelvesSorted([[2, 2, 2, 2], [], [0, 0, 0, 0]]), true);
  assert.equal(shelvesSolvable([[0, 1, 0, 1], [1, 0, 1, 0]]), false, "with no free stack nothing can move");
});

test("a shelf solution is a run of legal moves that sorts the shelf", () => {
  for (const colors of [4, 7]) {
    let stacks = dealShelves(colors);
    const moves = shelfSolution(stacks);
    assert.ok(Array.isArray(moves) && moves.length > 0, "a dealt shelf has a solution");
    for (const move of moves) {
      assert.ok(shelfMoveCount(stacks, move.from, move.to) > 0, "every step is a legal move");
      stacks = moveShelfBooks(stacks, move.from, move.to);
    }
    assert.ok(shelvesSorted(stacks), `${colors} colours sorted by the solution`);
  }
  assert.deepEqual(shelfSolution([[0, 0, 0, 0], []]), [], "a sorted shelf needs no moves");
});

test("a shelf with no way forward is called stuck, not just hard", () => {
  const boxedIn = [[0, 1, 0, 1], [1, 0, 1, 0]];
  assert.equal(shelfHasMove(boxedIn), false);
  assert.equal(shelfSolution(boxedIn), "stuck");
  // Moves exist here, but every line of play ends boxed in.
  const dead = [[1, 0, 0, 0], [1, 2, 2, 1], [2, 0, 2], [1]];
  assert.equal(shelfHasMove(dead), true);
  assert.equal(shelfSolution(dead), "stuck");
  assert.equal(shelfSolution(dealShelves(7), 5), null, "a search out of budget proves nothing");
  assert.equal(shelvedCount([[0, 0, 0, 0], [1, 1, 1], [1], []]), 1);
});

// Every arrangement reachable from the solved board, by breadth-first search.
function reachable(size: number): Set<string> {
  const start = Array.from({ length: size * size }, (_, index) => index);
  const seen = new Set([start.join(",")]);
  const queue = [start];
  while (queue.length) {
    const tiles = queue.pop()!;
    for (const key of ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"]) {
      const from = slideFromArrow(tiles, size, key);
      const next = from === null ? null : slideTiles(tiles, size, from);
      if (next && !seen.has(next.join(","))) {
        seen.add(next.join(","));
        queue.push(next);
      }
    }
  }
  return seen;
}

test("a tapped piece slides the whole line toward the gap", () => {
  // 0 1 2 / 3 4 5 / 6 7 _ : the gap is piece 8.
  const solved = [0, 1, 2, 3, 4, 5, 6, 7, 8];
  assert.deepEqual(slideTiles(solved, 3, 6), [0, 1, 2, 3, 4, 5, 8, 6, 7], "two pieces move right together");
  assert.deepEqual(slideTiles(solved, 3, 2), [0, 1, 8, 3, 4, 2, 6, 7, 5], "two pieces move down together");
  assert.equal(slideTiles(solved, 3, 4), null, "off the gap's row and column nothing moves");
  assert.equal(slideTiles(solved, 3, 8), null, "the gap itself does not move");
  assert.equal(slideFromArrow(solved, 3, "ArrowRight"), 7, "right moves the piece left of the gap");
  assert.equal(slideFromArrow(solved, 3, "ArrowUp"), null, "nothing sits below the gap");
});

test("the solvability check agrees with every board a player can reach", () => {
  for (const size of [2, 3]) {
    const reach = reachable(size);
    let seed = 11;
    const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
    for (let round = 0; round < 300; round += 1) {
      const tiles = Array.from({ length: size * size }, (_, index) => index);
      for (let index = tiles.length - 1; index > 0; index -= 1) {
        const swap = Math.floor(random() * (index + 1));
        [tiles[index], tiles[swap]] = [tiles[swap], tiles[index]];
      }
      assert.equal(slideSolvable(tiles, size), reach.has(tiles.join(",")), tiles.join(","));
    }
  }
});

test("every shuffle is solvable, unsolved and well mixed", () => {
  for (const size of SLIDE_SIZES) {
    for (let round = 0; round < 20; round += 1) {
      const tiles = shuffleSlide(size);
      assert.deepEqual([...tiles].sort((left, right) => left - right), Array.from({ length: size * size }, (_, index) => index));
      assert.ok(slideSolvable(tiles, size));
      assert.equal(slideSolved(tiles), false);
    }
  }
  const reach = reachable(3);
  for (let round = 0; round < 20; round += 1) assert.ok(reach.has(shuffleSlide(3).join(",")));
});

// --- Orrery -----------------------------------------------------------------

test("orrery merges two touching spheres of the same tier and awards score", () => {
  const state = createOrreryState(0, 0, () => 0);
  state.currentTier = 1;
  state.nextTier = 1;
  dropOrreryOrb(state, 200, () => 0.5);
  state.orbs[0].y = ORRERY_WELL_BOTTOM - ORRERY_TIERS[1].radius;
  state.orbs[0].vy = 0;
  dropOrreryOrb(state, 200, () => 0.5);
  state.orbs[1].y = state.orbs[0].y - ORRERY_TIERS[1].radius * 1.9;
  state.orbs[1].vy = 40;

  const events = stepOrrery(state, 0.03);
  assert.equal(events.length, 1);
  assert.equal(events[0].tier, 2);
  assert.equal(events[0].nova, false);
  assert.equal(state.orbs.length, 1);
  assert.equal(state.orbs[0].tier, 2);
  assert.equal(state.score, ORRERY_TIERS[2].score);
  assert.equal(state.highestTier, 2);
});

test("orrery fuses two suns in a solar nova and clears space", () => {
  const state = createOrreryState(0, 9, () => 0);
  const sunTier = ORRERY_TIERS.length - 1;
  const sunR = ORRERY_TIERS[sunTier].radius;
  state.orbs = [
    { id: 1, tier: sunTier, x: 160, y: ORRERY_WELL_BOTTOM - sunR, vx: 10, vy: 0, angle: 0, omega: 0, age: 5, pop: 0 },
    { id: 2, tier: sunTier, x: 160 + sunR * 1.9, y: ORRERY_WELL_BOTTOM - sunR, vx: -10, vy: 0, angle: 0, omega: 0, age: 5, pop: 0 }
  ];
  const events = stepOrrery(state, 0.02);
  assert.equal(events.length, 1);
  assert.equal(events[0].nova, true);
  assert.equal(state.orbs.length, 0);
  assert.equal(state.score, ORRERY_NOVA_BONUS);
  const restored = hydrateOrrerySave(serializeOrreryState(state));
  assert.equal(restored.orbs.length, 0);
  assert.equal(restored.score, ORRERY_NOVA_BONUS);
  assert.equal(restored.bestScore, ORRERY_NOVA_BONUS);
});

test("orrery physics are frame-rate independent (60Hz vs 120Hz) and impart rolling spin", () => {
  const runSim = (dt: number, frames: number) => {
    const state = createOrreryState(0, 0, () => 0.5);
    state.orbs = [
      { id: 1, tier: 2, x: 200, y: ORRERY_WELL_BOTTOM - ORRERY_TIERS[2].radius, vx: 0, vy: 0, angle: 0, omega: 0, age: 2, pop: 0 },
      { id: 2, tier: 1, x: 215, y: 200, vx: 0, vy: 0, angle: 0, omega: 0, age: 0, pop: 0 }
    ];
    for (let i = 0; i < frames; i += 1) stepOrrery(state, dt);
    return state.orbs[1];
  };
  const at60 = runSim(1 / 60, 30);
  const at120 = runSim(1 / 120, 60);
  assert.ok(Math.abs(at60.x - at120.x) < 0.01, "60Hz and 120Hz must produce identical trajectories");
  assert.ok(Math.abs(at60.y - at120.y) < 0.01);
  assert.ok(at120.x > 215, "off-center hit rolls off to the right");
  assert.ok(at120.angle > 0, "rolling off-center imparts real angular rotation");
});

test("orrery rests only once nothing in the vessel can move", () => {
  const frame = 1 / 60;
  const state = createOrreryState(0, 0, () => 0);
  const isAtRest = createOrreryRestWatch();
  const framesToRest = (limit: number) => {
    for (let count = 1; count <= limit; count += 1) {
      stepOrrery(state, frame);
      if (isAtRest(state, frame)) return count;
    }
    return null;
  };
  // An empty vessel is still after half a second.
  const empty = framesToRest(60);
  assert.ok(empty !== null && empty >= 30 && empty <= 32, String(empty));

  // A falling sphere wakes it, and it rests with the sphere on the floor.
  dropOrreryOrb(state, 120, () => 0.9);
  stepOrrery(state, frame);
  assert.equal(isAtRest(state, frame), false);
  assert.notEqual(framesToRest(600), null);
  assert.equal(state.orbs[0].y, ORRERY_WELL_BOTTOM - ORRERY_TIERS[state.orbs[0].tier].radius);
  // Drawing on would show the very same picture.
  const before = JSON.stringify(serializeOrreryState(state));
  for (let count = 0; count < 600; count += 1) stepOrrery(state, frame);
  assert.equal(JSON.stringify(serializeOrreryState(state)), before);

  // A combo still counting down, or a sphere over the rim, keeps it awake.
  state.comboTimer = 0.4;
  assert.equal(isAtRest(state, frame), false);
  state.comboTimer = 0;
  state.overflowTimer = 0.4;
  assert.equal(isAtRest(state, frame), false);
});

test("orrery never rests while a sphere turns in place, however slowly", () => {
  const state = createOrreryState(0, 0, () => 0);
  const isAtRest = createOrreryRestWatch();
  dropOrreryOrb(state, 200, () => 0.5);
  state.orbs[0].age = 5;
  state.orbs[0].pop = 0;
  for (let count = 0; count < 300; count += 1) {
    state.orbs[0].angle += 1e-9;
    assert.equal(isAtRest(state, 1 / 60), false);
  }
});

test("orrery swap-next works once per drop and resets on drop", () => {
  const state = createOrreryState(0, 0, () => 0);
  state.currentTier = 0;
  state.nextTier = 3;
  assert.equal(swapOrreryNext(state), true);
  assert.equal(state.currentTier, 3);
  assert.equal(state.nextTier, 0);
  assert.equal(swapOrreryNext(state), false, "cannot swap twice before dropping");
  dropOrreryOrb(state, 200, () => 0.5);
  assert.equal(state.canSwap, true, "dropping unlocks the next swap");
});

test("orrery clamps drops inside the glass walls, raycasts landing, detects overflow, and round-trips saves", () => {
  const r = ORRERY_TIERS[2].radius;
  assert.ok(clampDropX(0, 2) >= ORRERY_WELL_LEFT + r);
  assert.ok(clampDropX(999, 2) <= ORRERY_WELL_RIGHT - r);

  const state = createOrreryState(120, 4, () => 0);
  assert.equal(computeDropLandingY(state, 200, 1), ORRERY_WELL_BOTTOM - ORRERY_TIERS[1].radius);
  state.orbs = [{ id: 1, tier: 3, x: 200, y: ORRERY_RIM_Y + 4, vx: 0, vy: 0, angle: 0, omega: 0, age: 5, pop: 0 }];
  for (let frame = 0; frame < Math.ceil(ORRERY_OVERFLOW_LIMIT / 0.04) + 4; frame += 1) {
    state.orbs[0].y = ORRERY_RIM_Y + 4;
    state.orbs[0].vy = 0;
    stepOrrery(state, 0.04);
  }
  assert.equal(state.overflowed, true);

  const live = createOrreryState(50, 3, () => 0);
  live.score = 88;
  live.bestScore = 88;
  live.orbs = [
    { id: 1, tier: 2, x: 185, y: 310, vx: 0, vy: 0, angle: 0.7, omega: 0, age: 4, pop: 0 },
    { id: 2, tier: 4, x: 200, y: 52, vx: 0, vy: 0, angle: 0, omega: 0, age: 2, pop: 0 }
  ];
  const restored = hydrateOrrerySave(serializeOrreryState(live));
  assert.equal(restored.score, 88);
  assert.equal(restored.bestScore, 88);
  assert.equal(restored.orbs.length, 2);
  assert.equal(restored.orbs[0].tier, 2);
  assert.equal(restored.orbs[1].y, 52, "valid above-rim positions must be preserved on restore");
});

// --- Folio (Tetris) ---------------------------------------------------------

test("folio 7-bag deals every tetromino once and wall-kick rotation works cleanly against edges", () => {
  const bag = shuffledBag(() => 0.4);
  assert.deepEqual([...bag].sort(), [...TETROMINO_KINDS].sort());

  const state = createFolioState(0, () => 0.2);
  // Push active I-piece flush against the left wall and rotate vertically -> horizontally.
  const againstLeft = { ...state, active: { kind: "I" as const, rot: 1, row: 4, col: -2 } };
  const kicked = rotateActive(againstLeft, 1);
  assert.ok(kicked, "wall kick should pull I-piece back into the well");
  assert.equal(kicked.active.rot, 2);
  assert.ok(kicked.active.col >= 0);

  assert.ok(dropIntervalMs(1) > dropIntervalMs(5));
  assert.ok(dropIntervalMs(30) >= 240, "gravity stays capped at a chill flow pace");
});

test("folio hard drop clears completed rows, supports hold once per lock, and round-trips saves", () => {
  const board = emptyFolioBoard();
  // Fill bottom row except columns 3..6 so a horizontal I-piece clears it cleanly.
  for (let c = 0; c < FOLIO_COLS; c += 1) {
    if (c < 3 || c > 6) board[FOLIO_ROWS - 1][c] = 1;
  }
  const start = {
    ...createFolioState(250, () => 0.3),
    board,
    active: { kind: "I" as const, rot: 0, row: 0, col: 3 }
  };

  const ghostRow = computeGhostRow(start.board, start.active);
  assert.equal(ghostRow, FOLIO_ROWS - 2);

  const held = holdActive(start, () => 0.3);
  assert.ok(held);
  assert.equal(held.hold, "I");
  assert.equal(holdActive(held, () => 0.3), null, "cannot hold twice before locking");

  const moved = moveActive(start, 1, 0);
  assert.ok(moved);
  const dropped = hardDropActive(moved, () => 0.3);
  assert.ok(dropped);
  assert.deepEqual(dropped.clearedRows, [FOLIO_ROWS - 1]);
  assert.ok(dropped.state.lines === 1);
  assert.ok(dropped.state.score > 100);
  assert.ok(dropped.state.board[FOLIO_ROWS - 1].every((cell) => cell === 0));

  const restored = hydrateFolioSave(JSON.parse(JSON.stringify(dropped.state)));
  assert.equal(restored.score, dropped.state.score);
  assert.equal(restored.bestScore, Math.max(250, dropped.state.score));
  assert.equal(restored.lines, 1);
});
