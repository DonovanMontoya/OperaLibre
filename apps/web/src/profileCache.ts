import type { Book, ProfileStats } from "./types";

export type CachedProfileStats = {
  cachedAt: string;
  stats: ProfileStats;
};

type ProfileCacheStorage = Pick<Storage, "getItem" | "setItem">;

export function profileStatsStorageKey(serverScope: string, userId: string): string {
  return `${serverScope}:profileStats:${userId}`;
}

export function isProfileStats(value: unknown): value is ProfileStats {
  if (!value || typeof value !== "object") return false;
  const candidate = value as Partial<ProfileStats>;
  return typeof candidate.totalHoursRead === "number"
    && typeof candidate.booksFinished === "number"
    && Array.isArray(candidate.streakCalendar)
    && Array.isArray(candidate.recentBooks);
}

function isCachedProfileStats(value: unknown): value is CachedProfileStats {
  return !!value && typeof value === "object"
    && "cachedAt" in value && typeof value.cachedAt === "string"
    && "stats" in value && isProfileStats(value.stats);
}

export function readCachedProfileStats(
  storage: ProfileCacheStorage,
  serverScope: string,
  userId: string,
  widget: CachedProfileStats | null = null
): CachedProfileStats | null {
  try {
    const parsed = JSON.parse(storage.getItem(profileStatsStorageKey(serverScope, userId)) ?? "null") as unknown;
    if (!isCachedProfileStats(parsed)) return widget;
    return widget && Date.parse(widget.cachedAt) > Date.parse(parsed.cachedAt) ? widget : parsed;
  } catch {
    return widget;
  }
}

export function writeCachedProfileStats(
  storage: ProfileCacheStorage,
  serverScope: string,
  userId: string,
  stats: ProfileStats,
  cachedAt = new Date().toISOString()
): CachedProfileStats {
  const snapshot = { cachedAt, stats };
  try {
    storage.setItem(profileStatsStorageKey(serverScope, userId), JSON.stringify(snapshot));
  } catch {
    // A full or unavailable localStorage must not stop the live ledger from rendering.
  }
  return snapshot;
}

/**
 * A server measures listening sessions and streaks; an offline-only device does
 * not. Build only the facts its saved book positions can actually support.
 */
export function deriveDeviceProfileStats(books: Book[]): ProfileStats {
  const status = (book: Book) => {
    const value = book.progress?.status;
    return value === "inProgress" || value === "finished" ? value : "notStarted";
  };
  const updatedAtMillis = (value: string | undefined) => {
    if (!value) return 0;
    const numeric = Number(value);
    if (Number.isFinite(numeric) && numeric > 0) {
      return numeric < 1_000_000_000_000 ? numeric * 1000 : numeric;
    }
    const parsed = Date.parse(value);
    return Number.isFinite(parsed) ? parsed : 0;
  };
  const booksWithProgress = books
    .filter((book) => status(book) !== "notStarted")
    .sort((left, right) =>
      updatedAtMillis(right.progress?.updatedAt) - updatedAtMillis(left.progress?.updatedAt)
    );
  const totalPositionSeconds = booksWithProgress.reduce(
    (total, book) => total + Math.max(0, book.progress?.bookPositionSeconds ?? 0),
    0
  );

  return {
    totalHoursRead: totalPositionSeconds / 3600,
    booksFinished: books.filter((book) => status(book) === "finished").length,
    totalTracksCompleted: 0,
    currentStreakDays: 0,
    longestStreakDays: 0,
    avgDailyMinutes: 0,
    lastListenedAt: booksWithProgress[0]?.progress?.updatedAt ?? null,
    favoriteNarrator: null,
    favoriteGenre: null,
    daysActive: 0,
    memberSince: "",
    streakCalendar: [],
    recentBooks: booksWithProgress.slice(0, 8).map((book) => ({
      id: book.id,
      title: book.title,
      coverArtUrl: book.coverArtUrl,
      hoursRead: Math.max(0, book.progress?.bookPositionSeconds ?? 0) / 3600,
      finished: status(book) === "finished",
      updatedAt: book.progress?.updatedAt ?? ""
    })),
    measuringSince: null
  };
}
