/**
 * The first screens of a long shelf. A library of a thousand books is some
 * twenty thousand elements, and building them all before anything is painted
 * holds the first frame back by the whole of that work. The shelf paints
 * these rows, then adds the rest behind them.
 */
export const SHELF_FIRST_ROWS_PER_LEAF = 40;
/**
 * How many covers one page of the grid holds: about a phone's first screens,
 * rounded up to whole rows, since a page that ended partway along a row would
 * leave a gap. It is the same number at one to four across.
 */
export function coversPerPage(columns: number): number {
  return Math.ceil(36 / columns) * columns;
}
/**
 * Shelves shorter than this are drawn in one go. Staging costs a second pass
 * over the page, which only a long shelf earns back.
 */
export const SHELF_STAGING_MIN_ROWS = 200;

type Run<Item> = { items: Item[] };

export function shelfRowCount<R extends Run<unknown>>(columns: R[][]): number {
  let count = 0;
  for (const column of columns) for (const run of column) count += run.items.length;
  return count;
}

/**
 * Each leaf cut down to its first `perLeaf` rows. Whole runs are kept as they
 * are (the same objects), the run the limit falls in is shortened, and the
 * runs after it are left out. A shortened run carries its real size in
 * `total`, for a heading that counts its books. A collapsed run shows no rows
 * and costs nothing.
 */
export function firstShelfRows<Item, R extends Run<Item> & { collapsed?: boolean; total?: number }>(
  columns: R[][],
  perLeaf = SHELF_FIRST_ROWS_PER_LEAF
): R[][] {
  return columns.map((column) => {
    const kept: R[] = [];
    let rows = 0;
    for (const run of column) {
      if (rows >= perLeaf) break;
      if (run.collapsed) {
        kept.push(run);
        continue;
      }
      const room = perLeaf - rows;
      if (run.items.length <= room) {
        kept.push(run);
        rows += run.items.length;
      } else {
        kept.push({ ...run, items: run.items.slice(0, room), total: run.items.length });
        rows = perLeaf;
      }
    }
    return kept;
  });
}
