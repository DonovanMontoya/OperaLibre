import { Image as ImageIcon, Share2, Video, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type CSSProperties, type SyntheticEvent } from "react";
import { shareFile } from "./clipShare";
import { loadImage } from "./coverPicture";
import { createDrawLoop, type DrawLoop } from "./drawLoop";
import { errorMessage } from "./formatting";
import { createWrappedRenderer, type WrappedRenderer } from "./wrappedGl";
import { bookOfTheYear, cssColour, PALETTES, prefersReducedMotion, rankedBooks, type WrappedSummary } from "./wrappedModel";
import type { WrappedMusic } from "./wrappedMusic";
import { useModalFocus } from "./useModalFocus";
import { pauseBookForOverlay } from "./immersiveOverlay";
import {
  CARD_HEIGHT,
  CARD_WIDTH,
  drawPlainBackdrop,
  drawShareCard,
  loadCardFonts,
  SHARE_CARD_LABELS,
  SHARE_LOOKS,
  SHARE_VIDEO_SECONDS,
  shareCardsFor,
  shareMood,
  storyLook,
  videoRecordingType,
  type ShareCardKind,
  type ShareLook
} from "./wrappedShare";

// The preview and the video run at 720 by 1280: sharp on a phone and light
// enough to encode as it plays. A still image is drawn again at full size.
const PREVIEW_WIDTH = 720;
const PREVIEW_HEIGHT = 1280;
/** Where the backdrop's clock starts, so a card never opens on an empty scene. */
const CLOCK_START = 6;

type Props = {
  summary: WrappedSummary;
  username: string;
  /** Same-origin cover images by book id. */
  covers: Record<string, string>;
  initialCard: ShareCardKind;
  music: WrappedMusic | null;
  onClose: () => void;
};

type Busy = { kind: "image" } | { kind: "video"; seconds: number } | null;

function swatch(look: ShareLook): CSSProperties {
  const [deep, mid, bright] = PALETTES[look.palette].map(cssColour);
  return { background: `linear-gradient(135deg, ${deep} 0%, ${mid} 55%, ${bright} 100%)` };
}

/** Keep taps and keys inside the sheet from reaching the story beneath it. */
const stop = (event: SyntheticEvent) => event.stopPropagation();

export default function WrappedShareSheet({ summary, username, covers, initialCard, music, onClose }: Props) {
  const cards = useMemo(() => shareCardsFor(summary), [summary]);
  const [card, setCard] = useState<ShareCardKind>(cards.includes(initialCard) ? initialCard : "year");
  const [lookId, setLookId] = useState("story");
  const [format, setFormat] = useState<"image" | "video">("image");
  const [withMusic, setWithMusic] = useState(() => Boolean(music && !music.isMuted));
  const [busy, setBusy] = useState<Busy>(null);
  const [error, setError] = useState<string | null>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const rendererRef = useRef<WrappedRenderer | null>(null);
  const imagesRef = useRef(new Map<string, HTMLImageElement>());
  const startRef = useRef(performance.now());
  const recordingRef = useRef(false);
  // With reduced motion the preview is a still picture, drawn again only through this.
  const redrawRef = useRef(() => {});
  const canRecord = useMemo(() => videoRecordingType(false) !== null, []);
  const reducedMotion = useMemo(prefersReducedMotion, []);

  const looks = useMemo(() => [storyLook(card, summary), ...SHARE_LOOKS], [card, summary]);
  const look = looks.find((entry) => entry.id === lookId) ?? looks[0];
  const coverUrl = look.scene === "cover" ? covers[bookOfTheYear(summary)?.book.bookId ?? ""] ?? null : null;

  // The backdrop gets its own renderer at a fixed size, drawn only on demand.
  useEffect(() => {
    const canvas = document.createElement("canvas");
    const renderer = createWrappedRenderer(canvas, {
      reducedMotion: false,
      size: { width: PREVIEW_WIDTH, height: PREVIEW_HEIGHT },
      manual: true,
      onStale: () => redrawRef.current()
    });
    rendererRef.current = renderer;
    return () => {
      renderer?.dispose();
      rendererRef.current = null;
    };
  }, []);

  useEffect(() => {
    let live = true;
    for (const book of [...summary.topBooks.slice(0, 5), ...rankedBooks(summary).slice(0, 5)]) {
      const url = covers[book.bookId];
      if (!url || imagesRef.current.has(book.bookId)) continue;
      void loadImage(url).then((image) => {
        if (!live) return;
        imagesRef.current.set(book.bookId, image);
        redrawRef.current();
      }).catch(() => undefined);
    }
    return () => {
      live = false;
    };
  }, [covers, summary]);

  // A new card or look starts its entrance again, with its own soundtrack.
  useEffect(() => {
    rendererRef.current?.show(look.scene, look.palette, coverUrl, true);
    startRef.current = performance.now();
  }, [look.scene, look.palette, coverUrl]);

  useEffect(() => {
    music?.setMood(shareMood(card, summary));
    startRef.current = performance.now();
  }, [card, music, summary]);

  const scene = useMemo(
    () => ({ card, summary, username, palette: look.palette, covers: imagesRef.current }),
    [card, look.palette, summary, username]
  );

  /** Draw one frame of the card: backdrop, then text, at `t` seconds in. */
  const compose = (context: CanvasRenderingContext2D, width: number, height: number, t: number) => {
    const backdrop = rendererRef.current?.renderAt(CLOCK_START + t);
    context.save();
    context.scale(width / CARD_WIDTH, height / CARD_HEIGHT);
    if (backdrop) context.drawImage(backdrop, 0, 0, CARD_WIDTH, CARD_HEIGHT);
    else drawPlainBackdrop(context, look.palette, t);
    drawShareCard(context, scene, t);
    context.restore();
  };
  const composeRef = useRef(compose);
  composeRef.current = compose;

  // The preview plays the card's entrance and holds it, then plays it again.
  useEffect(() => {
    const canvas = canvasRef.current;
    const context = canvas?.getContext("2d");
    if (!canvas || !context) return;
    let loop: DrawLoop | null = null;
    let stopped = false;
    const redraw = () => loop?.wake();
    void loadCardFonts().then(() => {
      if (stopped) return;
      loop = createDrawLoop((now) => {
        let t = (now - startRef.current) / 1000;
        if (!recordingRef.current && t > SHARE_VIDEO_SECONDS) {
          startRef.current = now;
          t = 0;
        }
        composeRef.current(context, canvas.width, canvas.height, reducedMotion && !recordingRef.current ? 30 : t);
        return !reducedMotion || recordingRef.current;
      });
      redraw();
    });
    redrawRef.current = redraw;
    document.fonts?.addEventListener?.("loadingdone", redraw);
    document.addEventListener("visibilitychange", redraw);
    canvas.addEventListener("contextrestored", redraw);
    return () => {
      stopped = true;
      loop?.stop();
      redrawRef.current = () => {};
      document.fonts?.removeEventListener?.("loadingdone", redraw);
      document.removeEventListener("visibilitychange", redraw);
      canvas.removeEventListener("contextrestored", redraw);
    };
  }, [reducedMotion]);

  // Whatever this render changed (the card, its look, the reader's name) shows.
  useEffect(() => redrawRef.current());

  const fileBase = `operalibre-wrapped-${summary.year}-${card}`;
  const title = `My ${summary.year} in audiobooks`;

  const shareImage = async () => {
    const canvas = document.createElement("canvas");
    canvas.width = CARD_WIDTH;
    canvas.height = CARD_HEIGHT;
    const context = canvas.getContext("2d");
    if (!context) throw new Error("Could not draw the card.");
    await loadCardFonts();
    // Everything arrived, over the backdrop as it looks right now.
    const held = Math.min((performance.now() - startRef.current) / 1000, SHARE_VIDEO_SECONDS);
    composeRef.current(context, CARD_WIDTH, CARD_HEIGHT, Math.max(held, 30));
    const blob = await new Promise<Blob>((resolve, reject) =>
      canvas.toBlob((result) => (result ? resolve(result) : reject(new Error("Could not draw the card."))), "image/png")
    );
    await shareFile(blob, `${fileBase}.png`, title, "image/png");
  };

  const shareVideo = async () => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const audio = withMusic ? music?.recordingStream() ?? null : null;
    const type = videoRecordingType(Boolean(audio)) ?? videoRecordingType(false);
    if (!type) throw new Error("This browser cannot record video.");
    const wasMuted = music?.isMuted ?? true;
    if (audio && music && wasMuted) {
      // The soundtrack becomes audible, so the book stops, as it does in the story.
      pauseBookForOverlay();
      music.setMuted(false);
    }
    if (audio) music?.resume();
    const stream = canvas.captureStream(30);
    for (const track of audio?.getAudioTracks() ?? []) stream.addTrack(track);
    const recorder = new MediaRecorder(stream, { mimeType: type, videoBitsPerSecond: 6_000_000 });
    const chunks: Blob[] = [];
    recorder.ondataavailable = (event) => {
      if (event.data.size > 0) chunks.push(event.data);
    };
    const finished = new Promise<void>((resolve, reject) => {
      recorder.onstop = () => resolve();
      recorder.onerror = () => reject(new Error("The recording stopped early."));
    });
    // A hidden page stops the music and may stop drawing, so the clip would come out
    // silent or frozen. Stop and ask for another try instead.
    let interrupted = false;
    const onVisibility = () => {
      if (!document.hidden || recorder.state !== "recording") return;
      interrupted = true;
      recorder.stop();
    };
    document.addEventListener("visibilitychange", onVisibility);
    recordingRef.current = true;
    startRef.current = performance.now();
    redrawRef.current();
    recorder.start(250);
    const ticker = window.setInterval(() => {
      const elapsed = (performance.now() - startRef.current) / 1000;
      const seconds = Math.max(0, Math.ceil(SHARE_VIDEO_SECONDS - elapsed));
      setBusy((current) => (current?.kind === "video" && current.seconds === seconds ? current : { kind: "video", seconds }));
      if (elapsed >= SHARE_VIDEO_SECONDS && recorder.state === "recording") recorder.stop();
    }, 200);
    try {
      await finished;
    } finally {
      window.clearInterval(ticker);
      document.removeEventListener("visibilitychange", onVisibility);
      recordingRef.current = false;
      for (const track of stream.getVideoTracks()) track.stop();
      if (audio && music && wasMuted) music.setMuted(true);
    }
    if (interrupted) throw new Error("Recording stopped when the app went to the background. Try again.");
    const blob = new Blob(chunks, { type: type.split(";")[0] });
    if (blob.size === 0) throw new Error("The recording came out empty.");
    await shareFile(blob, `${fileBase}.${type.startsWith("video/mp4") ? "mp4" : "webm"}`, title, blob.type);
  };

  const go = async () => {
    if (busy) return;
    setError(null);
    setBusy(format === "video" ? { kind: "video", seconds: SHARE_VIDEO_SECONDS } : { kind: "image" });
    try {
      if (format === "video") await shareVideo();
      else await shareImage();
    } catch (reason) {
      setError(errorMessage(reason, "Could not share this card."));
    } finally {
      setBusy(null);
    }
  };

  // Escape waits until a recording finishes.
  const sheetRef = useModalFocus<HTMLDivElement>(() => {
    if (!recordingRef.current) onClose();
  });

  const recording = busy?.kind === "video";
  return (
    <div
      ref={sheetRef}
      className="wrapped-share"
      role="dialog"
      aria-modal="true"
      aria-label="Share your Wrapped"
      onPointerDown={stop}
      onPointerUp={stop}
      onPointerMove={stop}
      onClick={stop}
    >
      <div className="wrapped-share-head">
        <h2>Share</h2>
        <button type="button" onClick={onClose} aria-label="Close sharing" disabled={recording}>
          <X size={20} />
        </button>
      </div>

      <div className="wrapped-share-preview">
        <canvas ref={canvasRef} width={PREVIEW_WIDTH} height={PREVIEW_HEIGHT} role="img" aria-label={`${SHARE_CARD_LABELS[card]} card, ${look.label} look`} />
        {recording ? <span className="wrapped-share-recording" role="status">Recording · {busy.seconds}s</span> : null}
      </div>

      <div className="wrapped-share-row" role="group" aria-label="Card">
        {cards.map((entry) => (
          <button
            key={entry}
            type="button"
            className="wrapped-share-chip"
            aria-pressed={entry === card}
            disabled={Boolean(busy)}
            onClick={() => {
              setCard(entry);
              setLookId("story");
            }}
          >
            {SHARE_CARD_LABELS[entry]}
          </button>
        ))}
      </div>

      <div className="wrapped-share-row" role="group" aria-label="Look">
        {looks.map((entry) => (
          <button
            key={entry.id}
            type="button"
            className="wrapped-share-swatch"
            style={swatch(entry)}
            aria-pressed={entry.id === look.id}
            aria-label={entry.label}
            title={entry.label}
            disabled={Boolean(busy)}
            onClick={() => setLookId(entry.id)}
          />
        ))}
      </div>

      <div className="wrapped-share-actions">
        <div className="wrapped-share-format" role="group" aria-label="Format">
          <button type="button" aria-pressed={format === "image"} disabled={Boolean(busy)} onClick={() => setFormat("image")}>
            <ImageIcon size={16} />
            <span>Image</span>
          </button>
          {canRecord ? (
            <button type="button" aria-pressed={format === "video"} disabled={Boolean(busy)} onClick={() => setFormat("video")}>
              <Video size={16} />
              <span>Video</span>
            </button>
          ) : null}
        </div>
        {format === "video" && music ? (
          <label className="wrapped-share-music">
            <input type="checkbox" checked={withMusic} disabled={Boolean(busy)} onChange={(event) => setWithMusic(event.target.checked)} />
            <span>Music</span>
          </label>
        ) : null}
        <button type="button" className="wrapped-share-go" onClick={() => void go()} disabled={Boolean(busy)}>
          <Share2 size={18} />
          <span>
            {busy?.kind === "image" ? "Preparing…" : recording ? "Recording…" : format === "video" ? `Record ${SHARE_VIDEO_SECONDS}s video` : "Share image"}
          </span>
        </button>
      </div>
      {error ? <p className="wrapped-share-error" role="alert">{error}</p> : null}
    </div>
  );
}
