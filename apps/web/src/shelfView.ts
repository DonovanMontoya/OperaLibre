import { readStoredValue, writeStoredValue } from "./appStorage";

/**
 * How dense the shelf's rows are.
 *
 * "list" is the roomy default: a row per book with its runtime, read-along and
 * shared-reader badges, which is what browsing a shelf you can see all of wants.
 * "compact" keeps the same rows and takes the air out — title, byline, progress
 * — so a library of hundreds is a scroll rather than an expedition. "grid" is
 * covers.
 */
export type ShelfViewMode = "list" | "compact" | "grid";

const SHELF_VIEW_MODE_STORAGE_KEY = "operalibre.viewMode";

export const SHELF_VIEW_MODE_OPTIONS: { value: ShelfViewMode; label: string }[] = [
  { value: "list", label: "List view" },
  { value: "compact", label: "Compact view" },
  { value: "grid", label: "Grid view" }
];

/**
 * Density is a habit, not a per-visit decision — someone who runs a big shelf
 * compact wants it compact at the next launch too. Blocked site data reads as
 * nothing stored, and the shelf still has to paint, so that reads as the roomy
 * default.
 */
export function readStoredShelfViewMode(): ShelfViewMode {
  const stored = readStoredValue(SHELF_VIEW_MODE_STORAGE_KEY);
  return SHELF_VIEW_MODE_OPTIONS.some((option) => option.value === stored)
    ? (stored as ShelfViewMode)
    : "list";
}

export function writeStoredShelfViewMode(mode: ShelfViewMode): void {
  writeStoredValue(SHELF_VIEW_MODE_STORAGE_KEY, mode);
}
