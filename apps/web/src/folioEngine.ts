// Folio — chill, low-focus classic Tetris engine tuned for audiobook listening.
// 10×18 well, 7-bag randomizer, forgiving wall kicks, ghost projection, hold slot,
// and relaxed gravity pacing with zero external dependencies.

export const FOLIO_COLS = 10;
export const FOLIO_ROWS = 18;

export type TetrominoKind = "I" | "O" | "T" | "S" | "Z" | "J" | "L";
export type FolioBoard = number[][]; // 0 = empty, 1..7 = tetromino color index

export const TETROMINO_KINDS: readonly TetrominoKind[] = ["I", "O", "T", "S", "Z", "J", "L"] as const;

export const KIND_COLOR: Record<TetrominoKind, number> = {
  I: 1,
  O: 2,
  T: 3,
  S: 4,
  Z: 5,
  J: 6,
  L: 7
};

type CellOffset = readonly [number, number]; // [row, col]

// 4 clockwise rotation states per tetromino inside a compact local bounding box.
const ROTATIONS: Record<TetrominoKind, readonly (readonly CellOffset[])[]> = {
  I: [
    [[1, 0], [1, 1], [1, 2], [1, 3]],
    [[0, 2], [1, 2], [2, 2], [3, 2]],
    [[2, 0], [2, 1], [2, 2], [2, 3]],
    [[0, 1], [1, 1], [2, 1], [3, 1]]
  ],
  O: [
    [[0, 1], [0, 2], [1, 1], [1, 2]],
    [[0, 1], [0, 2], [1, 1], [1, 2]],
    [[0, 1], [0, 2], [1, 1], [1, 2]],
    [[0, 1], [0, 2], [1, 1], [1, 2]]
  ],
  T: [
    [[0, 1], [1, 0], [1, 1], [1, 2]],
    [[0, 1], [1, 1], [1, 2], [2, 1]],
    [[1, 0], [1, 1], [1, 2], [2, 1]],
    [[0, 1], [1, 0], [1, 1], [2, 1]]
  ],
  S: [
    [[0, 1], [0, 2], [1, 0], [1, 1]],
    [[0, 1], [1, 1], [1, 2], [2, 2]],
    [[1, 1], [1, 2], [2, 0], [2, 1]],
    [[0, 0], [1, 0], [1, 1], [2, 1]]
  ],
  Z: [
    [[0, 0], [0, 1], [1, 1], [1, 2]],
    [[0, 2], [1, 1], [1, 2], [2, 1]],
    [[1, 0], [1, 1], [2, 1], [2, 2]],
    [[0, 1], [1, 0], [1, 1], [2, 0]]
  ],
  J: [
    [[0, 0], [1, 0], [1, 1], [1, 2]],
    [[0, 1], [0, 2], [1, 1], [2, 1]],
    [[1, 0], [1, 1], [1, 2], [2, 2]],
    [[0, 1], [1, 1], [2, 0], [2, 1]]
  ],
  L: [
    [[0, 2], [1, 0], [1, 1], [1, 2]],
    [[0, 1], [1, 1], [2, 1], [2, 2]],
    [[1, 0], [1, 1], [1, 2], [2, 0]],
    [[0, 0], [0, 1], [1, 1], [2, 1]]
  ]
};

// Preview bounding coordinates normalized to [0..max] for clean mini previews.
export const PREVIEW_CELLS: Record<TetrominoKind, { rows: number; cols: number; cells: readonly CellOffset[] }> = {
  I: { rows: 1, cols: 4, cells: [[0, 0], [0, 1], [0, 2], [0, 3]] },
  O: { rows: 2, cols: 2, cells: [[0, 0], [0, 1], [1, 0], [1, 1]] },
  T: { rows: 2, cols: 3, cells: [[0, 1], [1, 0], [1, 1], [1, 2]] },
  S: { rows: 2, cols: 3, cells: [[0, 1], [0, 2], [1, 0], [1, 1]] },
  Z: { rows: 2, cols: 3, cells: [[0, 0], [0, 1], [1, 1], [1, 2]] },
  J: { rows: 2, cols: 3, cells: [[0, 0], [1, 0], [1, 1], [1, 2]] },
  L: { rows: 2, cols: 3, cells: [[0, 2], [1, 0], [1, 1], [1, 2]] }
};

export type ActivePiece = {
  readonly kind: TetrominoKind;
  readonly rot: number;
  readonly row: number;
  readonly col: number;
};

export type FolioState = {
  readonly board: FolioBoard;
  readonly active: ActivePiece;
  readonly hold: TetrominoKind | null;
  readonly canHold: boolean;
  readonly queue: readonly TetrominoKind[];
  readonly score: number;
  readonly bestScore: number;
  readonly lines: number;
  readonly level: number;
  readonly combo: number;
  readonly gameOver: boolean;
};

export type LockResult = {
  readonly state: FolioState;
  readonly clearedRows: readonly number[];
  readonly points: number;
};

const LINE_SCORES = [0, 100, 300, 500, 800] as const;

export function emptyFolioBoard(): FolioBoard {
  return Array.from({ length: FOLIO_ROWS }, () => Array<number>(FOLIO_COLS).fill(0));
}

export function pieceCells(kind: TetrominoKind, rot: number, row: number, col: number): CellOffset[] {
  const state = ROTATIONS[kind][((rot % 4) + 4) % 4];
  return state.map(([dr, dc]) => [row + dr, col + dc] as const);
}

export function canFit(board: FolioBoard, kind: TetrominoKind, rot: number, row: number, col: number): boolean {
  for (const [r, c] of pieceCells(kind, rot, row, col)) {
    if (c < 0 || c >= FOLIO_COLS || r >= FOLIO_ROWS) return false;
    if (r >= 0 && board[r][c] !== 0) return false;
  }
  return true;
}

export function shuffledBag(random = Math.random): TetrominoKind[] {
  const bag: TetrominoKind[] = [...TETROMINO_KINDS];
  for (let i = bag.length - 1; i > 0; i -= 1) {
    const j = Math.floor(random() * (i + 1));
    [bag[i], bag[j]] = [bag[j], bag[i]];
  }
  return bag;
}

function ensureQueue(queue: readonly TetrominoKind[], random: () => number): TetrominoKind[] {
  const copy = [...queue];
  while (copy.length < 7) copy.push(...shuffledBag(random));
  return copy;
}

function spawnPiece(kind: TetrominoKind): ActivePiece {
  return { kind, rot: 0, row: kind === "I" ? -1 : 0, col: 3 };
}

/** Relaxed gravity interval (ms per row), tuned to stay meditative while listening. */
export function dropIntervalMs(level: number): number {
  return Math.max(240, 860 - (Math.max(1, level) - 1) * 55);
}

export function createFolioState(bestScore = 0, random = Math.random): FolioState {
  const board = emptyFolioBoard();
  const bag = ensureQueue([], random);
  const [first, ...queue] = bag;
  return {
    board,
    active: spawnPiece(first),
    hold: null,
    canHold: true,
    queue,
    score: 0,
    bestScore: Math.max(0, Math.floor(bestScore)),
    lines: 0,
    level: 1,
    combo: 0,
    gameOver: false
  };
}

export function computeGhostRow(board: FolioBoard, active: ActivePiece): number {
  let row = active.row;
  while (canFit(board, active.kind, active.rot, row + 1, active.col)) row += 1;
  return row;
}

export function moveActive(state: FolioState, dRow: number, dCol: number): FolioState | null {
  if (state.gameOver) return null;
  const nextRow = state.active.row + dRow;
  const nextCol = state.active.col + dCol;
  if (!canFit(state.board, state.active.kind, state.active.rot, nextRow, nextCol)) return null;
  return {
    ...state,
    active: { ...state.active, row: nextRow, col: nextCol }
  };
}

export function rotateActive(state: FolioState, delta: 1 | -1 = 1): FolioState | null {
  if (state.gameOver) return null;
  const nextRot = ((state.active.rot + delta) % 4 + 4) % 4;
  // Generous wall & floor kick candidates so rotations feel silky near edges.
  const kicks: readonly CellOffset[] = state.active.kind === "I"
    ? [[0, 0], [0, -1], [0, 1], [0, -2], [0, 2], [-1, 0], [-2, 0]]
    : [[0, 0], [0, -1], [0, 1], [-1, 0], [-1, -1], [-1, 1], [0, -2], [0, 2]];

  for (const [dr, dc] of kicks) {
    const row = state.active.row + dr;
    const col = state.active.col + dc;
    if (canFit(state.board, state.active.kind, nextRot, row, col)) {
      return {
        ...state,
        active: { ...state.active, rot: nextRot, row, col }
      };
    }
  }
  return null;
}

export function holdActive(state: FolioState, random = Math.random): FolioState | null {
  if (state.gameOver || !state.canHold) return null;
  if (state.hold) {
    const nextActive = spawnPiece(state.hold);
    if (!canFit(state.board, nextActive.kind, nextActive.rot, nextActive.row, nextActive.col)) return null;
    return {
      ...state,
      active: nextActive,
      hold: state.active.kind,
      canHold: false
    };
  }
  const fullQueue = ensureQueue(state.queue, random);
  const [nextKind, ...rest] = fullQueue;
  const nextActive = spawnPiece(nextKind);
  if (!canFit(state.board, nextActive.kind, nextActive.rot, nextActive.row, nextActive.col)) return null;
  return {
    ...state,
    active: nextActive,
    hold: state.active.kind,
    canHold: false,
    queue: rest
  };
}

export function lockActive(state: FolioState, dropBonus = 0, random = Math.random): LockResult {
  const nextBoard = state.board.map((row) => [...row]);
  const color = KIND_COLOR[state.active.kind];
  let toppedOut = false;

  for (const [r, c] of pieceCells(state.active.kind, state.active.rot, state.active.row, state.active.col)) {
    if (r < 0) {
      toppedOut = true;
    } else if (r < FOLIO_ROWS && c >= 0 && c < FOLIO_COLS) {
      nextBoard[r][c] = color;
    }
  }

  const clearedRows: number[] = [];
  for (let r = 0; r < FOLIO_ROWS; r += 1) {
    if (nextBoard[r].every((cell) => cell !== 0)) clearedRows.push(r);
  }

  const remainingRows = nextBoard.filter((_, rowIndex) => !clearedRows.includes(rowIndex));
  while (remainingRows.length < FOLIO_ROWS) {
    remainingRows.unshift(Array<number>(FOLIO_COLS).fill(0));
  }

  const count = clearedRows.length;
  const nextLines = state.lines + count;
  const nextLevel = 1 + Math.floor(nextLines / 10);
  const nextCombo = count > 0 ? state.combo + 1 : 0;
  const linePts = LINE_SCORES[Math.min(4, count)] * state.level;
  const comboPts = count > 0 && nextCombo > 1 ? (nextCombo - 1) * 50 * state.level : 0;
  const points = linePts + comboPts + dropBonus;
  const nextScore = state.score + points;

  const fullQueue = ensureQueue(state.queue, random);
  const [nextKind, ...rest] = fullQueue;
  const nextActive = spawnPiece(nextKind);
  const blocked = toppedOut || !canFit(remainingRows, nextActive.kind, nextActive.rot, nextActive.row, nextActive.col);

  return {
    clearedRows,
    points,
    state: {
      board: remainingRows,
      active: nextActive,
      hold: state.hold,
      canHold: true,
      queue: rest,
      score: nextScore,
      bestScore: Math.max(state.bestScore, nextScore),
      lines: nextLines,
      level: nextLevel,
      combo: nextCombo,
      gameOver: blocked
    }
  };
}

export function hardDropActive(state: FolioState, random = Math.random): LockResult | null {
  if (state.gameOver) return null;
  const targetRow = computeGhostRow(state.board, state.active);
  const distance = Math.max(0, targetRow - state.active.row);
  const landed: FolioState = {
    ...state,
    active: { ...state.active, row: targetRow }
  };
  return lockActive(landed, distance * 2, random);
}

function validKind(value: unknown): value is TetrominoKind {
  return typeof value === "string" && value in KIND_COLOR;
}

export function hydrateFolioSave(raw: unknown, random = Math.random): FolioState {
  if (!raw || typeof raw !== "object") return createFolioState(0, random);
  const data = raw as Partial<FolioState>;
  const bestScore = typeof data.bestScore === "number" && Number.isFinite(data.bestScore) && data.bestScore > 0
    ? Math.floor(data.bestScore)
    : 0;
  const validBoard = Array.isArray(data.board) && data.board.length === FOLIO_ROWS &&
    data.board.every((row) => Array.isArray(row) && row.length === FOLIO_COLS &&
      row.every((cell) => Number.isInteger(cell) && cell >= 0 && cell <= 7));
  if (!validBoard || data.gameOver) return createFolioState(bestScore, random);

  const board = (data.board as FolioBoard).map((row) => [...row]);
  const rawActive = data.active as Partial<ActivePiece> | undefined;
  const queue = Array.isArray(data.queue) && data.queue.every(validKind)
    ? ensureQueue(data.queue, random)
    : ensureQueue([], random);

  let active: ActivePiece;
  if (
    rawActive &&
    validKind(rawActive.kind) &&
    typeof rawActive.rot === "number" && Number.isInteger(rawActive.rot) &&
    typeof rawActive.row === "number" && Number.isInteger(rawActive.row) &&
    typeof rawActive.col === "number" && Number.isInteger(rawActive.col) &&
    canFit(board, rawActive.kind, rawActive.rot, rawActive.row, rawActive.col)
  ) {
    active = { kind: rawActive.kind, rot: ((rawActive.rot % 4) + 4) % 4, row: rawActive.row, col: rawActive.col };
  } else {
    active = spawnPiece(queue[0]);
    if (!canFit(board, active.kind, active.rot, active.row, active.col)) {
      return createFolioState(bestScore, random);
    }
  }

  const score = typeof data.score === "number" && Number.isFinite(data.score) && data.score > 0
    ? Math.floor(data.score)
    : 0;
  const lines = typeof data.lines === "number" && Number.isInteger(data.lines) && data.lines > 0 ? data.lines : 0;
  const level = Math.max(1, 1 + Math.floor(lines / 10));

  return {
    board,
    active,
    hold: validKind(data.hold) ? data.hold : null,
    canHold: typeof data.canHold === "boolean" ? data.canHold : true,
    queue,
    score,
    bestScore: Math.max(bestScore, score),
    lines,
    level,
    combo: typeof data.combo === "number" && Number.isInteger(data.combo) && data.combo > 0 ? data.combo : 0,
    gameOver: false
  };
}
