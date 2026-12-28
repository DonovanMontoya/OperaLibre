import { type Dispatch, type SetStateAction, useEffect, useState } from "react";
import { mediaUrl } from "./api";
import { displayCoverPath } from "./bookCover";
import { getOfflineCoverUrl } from "./offline";
import { errorMessage, trackOffsetSeconds } from "./formatting";
import { updateNativeAudioNowPlaying } from "./nativeAudio";
import type { Book, Track } from "./types";
import type { ChapterSegment } from "./chapters";

export function useNowPlaying({
  activeChapter,
  activeTrackIndex,
  chapterSegments,
  currentTrack,
  currentTrackChapterKey,
  currentTrackKey,
  native,
  nativeAudio,
  playbackBook,
  playbackBookKey,
  setPlaybackError
}: {
  activeChapter: ChapterSegment | null;
  activeTrackIndex: number;
  chapterSegments: ChapterSegment[];
  currentTrack: Track | null;
  currentTrackChapterKey: string;
  currentTrackKey: string | null;
  native: boolean;
  nativeAudio: boolean;
  playbackBook: Book | null;
  playbackBookKey: string | null;
  setPlaybackError: Dispatch<SetStateAction<string | null>>;
}) {
  const [mediaArtworkUrl, setMediaArtworkUrl] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const book = playbackBook;
    if (!book || (!book.coverArtUrl && !book.localCoverPath)) {
      setMediaArtworkUrl(null);
      return;
    }
    // The original can be megabytes, and it would load while the audio starts.
    const networkArtwork = book.coverArtUrl ? mediaUrl(displayCoverPath(book.coverArtUrl)) : null;
    if (!native) {
      setMediaArtworkUrl(networkArtwork);
      return;
    }
    setMediaArtworkUrl(networkArtwork);
    void getOfflineCoverUrl(book).then((localArtwork) => {
      if (active) setMediaArtworkUrl(localArtwork ?? networkArtwork);
    }).catch(() => undefined);
    return () => {
      active = false;
    };
    // Keyed on the fields the artwork comes from; a progress save replaces
    // playbackBook without changing its cover.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- keyed on the cover fields; a progress save replaces playbackBook without changing its cover
  }, [native, playbackBookKey, playbackBook?.coverArtUrl, playbackBook?.localCoverPath]);

  useEffect(() => {
    if (!playbackBook || !currentTrack) {
      return;
    }

    const trackOffset = trackOffsetSeconds(playbackBook, activeTrackIndex);
    const nowPlaying = {
      title: activeChapter?.title ?? currentTrack.title,
      artist: playbackBook.author ?? "Audiobook",
      album: playbackBook.title,
      artworkUrl: mediaArtworkUrl ?? undefined,
      chapterStartSeconds: activeChapter
        ? activeChapter.startSeconds - trackOffset
        : undefined,
      chapterDurationSeconds: activeChapter?.durationSeconds,
      chapters: chapterSegments
        .filter((chapter) => chapter.trackId === currentTrack.id)
        .map((chapter) => ({
          title: chapter.title,
          startSeconds: chapter.startSeconds - trackOffset,
          durationSeconds: chapter.durationSeconds
        }))
    };
    if (nativeAudio) {
      void updateNativeAudioNowPlaying(nowPlaying).catch((error) => {
        setPlaybackError(errorMessage(error, "Could not update iOS Now Playing."));
      });
      return;
    }
    if (!("mediaSession" in navigator)) return;

    // Resized covers are JPEG whatever the original was.
    const artworkType = mediaArtworkUrl?.includes("size=display") ? "image/jpeg" : playbackBook.coverArtContentType ?? "image/jpeg";
    navigator.mediaSession.metadata = new MediaMetadata({
      title: nowPlaying.title,
      artist: nowPlaying.artist,
      album: nowPlaying.album,
      artwork: mediaArtworkUrl
        ? [
            { src: mediaArtworkUrl, sizes: "512x512", type: artworkType }
          ]
        : undefined
    });
    // Keyed on the fields shown, not on playbackBook: a progress save
    // replaces the book every few seconds without changing them.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- keyed on the fields shown; a progress save replaces playbackBook every few seconds without changing them
  }, [
    activeChapter?.id,
    currentTrackChapterKey,
    currentTrackKey,
    mediaArtworkUrl,
    nativeAudio,
    playbackBookKey,
    playbackBook?.title,
    playbackBook?.author
  ]);
}
