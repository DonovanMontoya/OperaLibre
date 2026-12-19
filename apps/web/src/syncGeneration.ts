import type { Book } from "./types";

export function hasPreciseSync(book: Pick<Book, "syncFile"> | null | undefined): boolean {
  return book?.syncFile?.source === "sidecar" || book?.syncFile?.source === "generated";
}
