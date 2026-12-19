import { useEffect, useMemo, useRef, useState } from "react";
import { listClips } from "./api";
import { type Clip, clipsForBook } from "./clips";
import { errorMessage } from "./formatting";
import type { Book } from "./types";
import type { useClips } from "./useClips";

/** Share the player collection. Only a separately browsed book needs its own request. */
export function useBookClips({ book, player }: { book: Book | null; player: ReturnType<typeof useClips> }) {
  const shared = book !== null && book.id === player.collectionBookId;
  const bookId = shared ? null : book?.id ?? null;
  const { pending, clipRevisions } = player;
  const revision = bookId ? clipRevisions.get(bookId) : undefined;
  const [saved, setSaved] = useState<Clip[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [supported, setSupported] = useState(true);
  const [retry, setRetry] = useState(0);
  const loadedBookId = useRef<string | null>(null);
  useEffect(() => {
    if (!bookId) return;
    let cancelled = false;
    // A reload of the same book keeps its list and count up until it answers.
    if (loadedBookId.current !== bookId) {
      setSaved([]);
      setLoading(true);
    }
    setError(null);
    void listClips(bookId).then((result) => {
      if (cancelled) return;
      loadedBookId.current = bookId;
      setSupported(result !== null);
      setSaved(result?.clips ?? []);
    }).catch((failure) => {
      if (!cancelled) setError(errorMessage(failure, "Saved clips could not be loaded."));
    }).finally(() => {
      if (!cancelled) setLoading(false);
    });
    return () => { cancelled = true; };
  }, [bookId, revision, retry]);
  const clips = useMemo(() => bookId ? clipsForBook(saved, pending, bookId) : [], [bookId, saved, pending]);
  if (shared) return {
    clips: player.clips,
    loading: player.loading,
    error: player.loadError,
    supported: player.supported,
    retry: player.refresh
  };
  return { clips, loading, error, supported, retry: () => setRetry((value) => value + 1) };
}
