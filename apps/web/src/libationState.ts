import type { LibationBook, LibationStatus } from "./types";

export function isLibationAdding({
  isLocal,
  confirmationPending,
  confirmationFailed
}: {
  isLocal: boolean;
  confirmationPending: boolean;
  confirmationFailed: boolean;
}) {
  return !isLocal && confirmationPending && !confirmationFailed;
}

/**
 * Whether refreshing Get books should ask Libation to check Audible. Without
 * a signed-in account, during a sign-in (which holds Libation), or with a
 * check already running, the refresh only rereads the last scan.
 */
export function canCheckAudible(status: LibationStatus | null, checkRunning: boolean) {
  if (!status?.enabled || checkRunning || status.pendingLogin) return false;
  if (status.accounts.some((account) => account.connectionState === "signing_in")) return false;
  // Reader status omits account details; its aggregate flag carries access.
  return status.accounts.length === 0
    ? status.authenticated === true
    : status.accounts.some((account) => account.authenticated);
}

/** A download belongs to a specific account. Any local row for that catalog ID confirms it. */
export function localLibationCatalogIds(
  books: readonly Pick<LibationBook, "catalogId" | "localBookId">[],
  pendingIds: ReadonlySet<string>
) {
  const confirmed = new Set<string>();
  // Keep short-circuiting lookups for small batches to avoid hashing every row.
  if (pendingIds.size <= 6) {
    for (const id of pendingIds) {
      if (books.some((book) => book.catalogId === id && !!book.localBookId)) confirmed.add(id);
    }
    return confirmed;
  }

  for (const book of books) {
    if (!book.localBookId || !pendingIds.has(book.catalogId)) continue;
    confirmed.add(book.catalogId);
    if (confirmed.size === pendingIds.size) break;
  }
  return confirmed;
}
