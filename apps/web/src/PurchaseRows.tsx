import type { ReactNode } from "react";
import { canPageLists, ShelfPage, useListEnd } from "./ShelfPage";
import { SHELF_FIRST_ROWS_PER_LEAF, SHELF_STAGING_MIN_ROWS } from "./shelfStaging";

/**
 * A store's purchases. A long list draws only the rows near the reader, in the
 * same pages as the shelf. Each page is a list of its own, so `list` styles a
 * page exactly as it styles a list drawn whole. `total` counts the purchases
 * before any search, so a search keeps the rows it has instead of rebuilding
 * its matches as a list drawn whole.
 */
export function PurchaseRows<T>({ rows, total, paged, view, list }: {
  rows: T[];
  total: number;
  paged: boolean;
  view: string;
  list: (rows: T[]) => ReactNode;
}) {
  const long = paged && canPageLists && total >= SHELF_STAGING_MIN_ROWS;
  const end = useListEnd(long, rows.length);
  if (!long) return list(rows);
  return (
    <div className="purchase-pages" {...end}>
      {Array.from({ length: Math.ceil(rows.length / SHELF_FIRST_ROWS_PER_LEAF) }, (_, index) => {
        const start = index * SHELF_FIRST_ROWS_PER_LEAF;
        const page = rows.slice(start, start + SHELF_FIRST_ROWS_PER_LEAF);
        return <ShelfPage key={`${view}-${start}-${page.length}`} start={start} count={page.length} render={() => list(page)} />;
      })}
    </div>
  );
}
