import { useMemo } from "react";
import { ChevronRight, LoaderCircle, Play, Scissors, Square } from "lucide-react";
import type { useBookClips } from "./useBookClips";
import { buildChapterSegments, chapterAtBookPosition } from "./chapters";
import { CLIP_LEAD_SECONDS, CLIP_TAIL_SECONDS, type Clip, clipName, clipSpan } from "./clips";
import { durationFromTracks, formatTime } from "./formatting";
import type { Book } from "./types";

type BookClipsState = ReturnType<typeof useBookClips>;

export function BookClips({ book, state, open, preview, stop, playingClipId, previewPending }: {
  book: Book;
  state: BookClipsState;
  open: (clipId?: string) => void;
  preview: (clip: Clip) => void;
  stop: () => void;
  playingClipId: string | null;
  previewPending: boolean;
}) {
  const { clips: passages, loading, error, supported } = state;
  const segments = useMemo(
    () => buildChapterSegments(book.chapters, book.durationSeconds ?? durationFromTracks(book)),
    [book]
  );
  return (
    <div className="book-clips">
      {loading ? <p role="status"><LoaderCircle size={16} className="spin" /> Loading clips…</p> : null}
      {error ? <div role="alert"><p>{error}</p><button type="button" className="download-btn" onClick={state.retry}>Try again</button></div> : null}
      {!loading && !error && !supported ? <p>Update your OperaLibre server to use clips.</p> : null}
      {!loading && !error && supported && passages.length === 0 ? (
        <div className="book-clips-empty">
          <span className="clip-ribbon-glyph" aria-hidden="true"><Scissors size={12} /></span>
          <div>
            <strong>No clips yet</strong>
            <p>In Now Playing, press the gold Clip ribbon on the cover to save the last {CLIP_LEAD_SECONDS} seconds and the next {CLIP_TAIL_SECONDS}.</p>
          </div>
        </div>
      ) : null}
      <ul className="book-clips-list">
        {passages.map((clip) => {
          const name = clipName(clip, chapterAtBookPosition(segments, clip.startSeconds)?.title);
          const span = clipSpan(clip);
          const range = `${formatTime(span.start)} – ${formatTime(span.end)}`;
          return (
            <li key={clip.id}>
              <button type="button" className="book-clip-play" disabled={previewPending}
                aria-label={playingClipId === clip.id ? "Stop clip preview" : `Preview ${name}`}
                onClick={() => playingClipId === clip.id ? stop() : preview(clip)}>
                {playingClipId === clip.id ? <Square size={15} fill="currentColor" /> : <Play size={16} fill="currentColor" />}
              </button>
              <button type="button" className="book-clip-detail" aria-label={`Edit ${name}`} onClick={() => open(clip.id)}>
                <span>
                  {/* As in the clips sheet: an unnamed clip leads with its time range. */}
                  {clip.title ? <strong>{name}</strong> : <strong className="clip-summary-range">{range}</strong>}
                  <small>{clip.title ? `${range} · ${span.length}` : `${span.length} · ${name}`}{clip.pending ? " · Waiting to sync" : ""}</small>
                  {clip.note ? <em className="book-clip-note">{clip.note}</em> : null}
                </span>
                <span className="clip-row-edit" aria-hidden="true">Edit <ChevronRight size={16} /></span>
              </button>
            </li>
          );
        })}
      </ul>
      {previewPending ? <p role="status">Opening this book for preview…</p> : null}
      {passages.length > 0 ? <button type="button" className="book-clips-manage" onClick={() => open()}>Manage clips <ChevronRight size={15} /></button> : null}
    </div>
  );
}
