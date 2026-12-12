import { type Dispatch, type RefObject, type SetStateAction, useEffect } from "react";
import { Capacitor } from "@capacitor/core";
import { getOfflineTrackUrl, offlineQueueLookup, releaseOfflineMediaUrl } from "./offline";
import { buildNativeQueue, canPublishNativeQueue, nativeQueueRefreshShouldResume, resolveLocalFirstSources } from "./offlinePlayback";
import type { Book, Track } from "./types";
import type { NativeAudioQueueTrack } from "./nativeAudio";
import { mediaUrl } from "./api";
import type { ChapterSegment } from "./chapters";

export function useAudioSource({
  activeTrackIndex,
  audioRef,
  chapterSegments,
  currentTrack,
  currentTrackKey,
  mediaCredentialReady,
  nativeAudio,
  nativeAudioQueueReady,
  nativeAudioQueueReadyKey,
  nativeAudioQueueRef,
  nativePlaybackPlayingRef,
  playWhenTrackLoads,
  playbackBook,
  playbackBookDownloaded,
  playbackBookKey,
  requiredNativeAudioQueueKey,
  setNativeAudioQueueReadyKey,
  setOfflineSource,
  setPlayPending,
  startPlaybackRef,
  streamUrl,
  wantsAutoplayRef
}: {
  activeTrackIndex: number;
  audioRef: RefObject<HTMLAudioElement | null>;
  chapterSegments: ChapterSegment[];
  currentTrack: Track | null;
  currentTrackKey: string | null;
  mediaCredentialReady: boolean;
  nativeAudio: boolean;
  nativeAudioQueueReady: boolean;
  nativeAudioQueueReadyKey: string | null;
  nativeAudioQueueRef: RefObject<NativeAudioQueueTrack[]>;
  nativePlaybackPlayingRef: RefObject<boolean>;
  playWhenTrackLoads: RefObject<boolean>;
  playbackBook: Book | null;
  playbackBookDownloaded: boolean;
  playbackBookKey: string | null;
  requiredNativeAudioQueueKey: string | null;
  setNativeAudioQueueReadyKey: Dispatch<SetStateAction<string | null>>;
  setOfflineSource: Dispatch<SetStateAction<{ trackId: string; url: string | null; } | null>>;
  setPlayPending: (pending: boolean, bookId?: string | null) => void;
  startPlaybackRef: RefObject<(audio: HTMLAudioElement | null | undefined, interruptRestore?: boolean) => void>;
  streamUrl: string;
  wantsAutoplayRef: RefObject<boolean>;
}) {
  useEffect(() => {
    let active = true;
    let resolvedUrl: string | null = null;
    setOfflineSource((source) => source?.trackId === currentTrack?.id ? source : null);
    if (Capacitor.isNativePlatform() && playbackBook && currentTrack) {
      const trackId = currentTrack.id;
      void getOfflineTrackUrl(playbackBook, currentTrack)
        .catch(() => null)
        .then((url) => {
          resolvedUrl = url;
          if (active) setOfflineSource({ trackId, url });
          else releaseOfflineMediaUrl(url);
        });
    }
    return () => {
      active = false;
      releaseOfflineMediaUrl(resolvedUrl);
    };
    // Keyed on ids: resetting offlineSource on identity churn blanked the
    // <audio> src mid-playback (native), stopping the book seconds after play.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- keyed on ids: resetting the offline source on identity churn blanked the native audio src mid-playback
  }, [currentTrackKey, playbackBookKey, playbackBookDownloaded]);

  useEffect(() => {
    let active = true;
    if (nativeQueueRefreshShouldResume(
      nativeAudio,
      nativePlaybackPlayingRef.current,
      requiredNativeAudioQueueKey,
      nativeAudioQueueReadyKey
    ) && playbackBook) {
      playWhenTrackLoads.current = true;
      wantsAutoplayRef.current = true;
      setPlayPending(true, playbackBook.id);
    }
    nativeAudioQueueRef.current = [];
    setNativeAudioQueueReadyKey(null);
    if (!nativeAudio || !playbackBook || !currentTrack) {
      return;
    }
    const queueKey = requiredNativeAudioQueueKey;
    if (!queueKey) return;
    const tracks = playbackBook.tracks.slice(activeTrackIndex);
    void (async () => {
      const lookup = await offlineQueueLookup(playbackBook, tracks);
      if (!active) return;
      const sources = await resolveLocalFirstSources(tracks, lookup, (track) => mediaUrl(track.streamUrl));
      if (!active || !canPublishNativeQueue(sources, mediaCredentialReady)) return;
      nativeAudioQueueRef.current = buildNativeQueue(playbackBook, activeTrackIndex, chapterSegments, sources);
      setNativeAudioQueueReadyKey(queueKey);
    })();
    return () => {
      active = false;
    };
    // Stable ids intentionally keep queue construction off progress-object
    // churn while still rebuilding it for a real track transition.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- stable ids keep native queue construction off progress-object churn while still rebuilding it for a real track change
  }, [
    activeTrackIndex,
    currentTrackKey,
    nativeAudio,
    playbackBookKey,
    playbackBookDownloaded,
    requiredNativeAudioQueueKey
  ]);

  useEffect(() => {
    if (!streamUrl || !nativeAudioQueueReady || !wantsAutoplayRef.current) {
      return;
    }
    // Metadata can start the player first, or the listener can take Play
    // back, before this task runs. Never start the replacement element.
    const timer = window.setTimeout(() => {
      if (!wantsAutoplayRef.current) return;
      wantsAutoplayRef.current = false;
      startPlaybackRef.current(audioRef.current);
    }, 0);
    return () => window.clearTimeout(timer);
  }, [audioRef, nativeAudioQueueReady, startPlaybackRef, streamUrl, wantsAutoplayRef]);
}
