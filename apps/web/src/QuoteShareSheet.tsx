import { Share2, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { shareFile } from "./clipShare";
import { errorMessage } from "./formatting";
import { drawQuoteCard, loadQuoteFonts, QUOTE_HEIGHT, QUOTE_LOOKS, QUOTE_WIDTH, quoteFileName, type QuoteLook } from "./quoteCard";
import { useModalFocus } from "./useModalFocus";

/** A passage as a picture, in a look the reader picks, handed to the share sheet. */
export default function QuoteShareSheet({ text, title, author, loadCover, onClose }: {
  text: string;
  title: string;
  author: string | null;
  loadCover?: (signal: AbortSignal) => Promise<HTMLImageElement | null>;
  onClose: () => void;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const loadCoverRef = useRef(loadCover);
  loadCoverRef.current = loadCover;
  const [cover, setCover] = useState<HTMLImageElement | null>(null);
  const [picked, setPicked] = useState<QuoteLook | null>(null);
  const [fontsReady, setFontsReady] = useState(false);
  const [shortened, setShortened] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const look = picked ?? (cover ? "cover" : "paper");
  const looks = QUOTE_LOOKS.filter((entry) => entry.id !== "cover" || cover);

  useEffect(() => {
    const controller = new AbortController();
    void loadQuoteFonts().then(() => {
      if (!controller.signal.aborted) setFontsReady(true);
    });
    void loadCoverRef.current?.(controller.signal).then((image) => {
      if (!controller.signal.aborted) setCover(image);
    }).catch(() => undefined); // The card is complete without its cover.
    return () => controller.abort();
  }, []);

  useEffect(() => {
    const context = canvasRef.current?.getContext("2d");
    if (context && fontsReady) setShortened(drawQuoteCard(context, { text, title, author, look, cover }).shortened);
  }, [author, cover, fontsReady, look, text, title]);

  const share = async () => {
    const canvas = canvasRef.current;
    if (!canvas || busy) return;
    setBusy(true);
    setError(null);
    try {
      const image = await new Promise<Blob>((resolve, reject) => canvas.toBlob(
        (blob) => (blob ? resolve(blob) : reject(new Error("The picture could not be made."))), "image/png"));
      await shareFile(image, quoteFileName(title), title, "image/png");
    } catch (failure) {
      setError(errorMessage(failure, "The quote could not be shared."));
    } finally {
      setBusy(false);
    }
  };

  const sheetRef = useModalFocus<HTMLElement>(onClose);
  return (
    <div className="epub-sheet-layer epub-passage-layer" role="presentation">
      <button type="button" className="epub-sheet-scrim" aria-label="Close quote" tabIndex={-1} onClick={onClose} />
      <section className="epub-sheet epub-quote-sheet" ref={sheetRef} role="dialog" aria-modal="true" aria-label="Share quote" tabIndex={-1}>
        <header>
          <h2>Share quote</h2>
          <button type="button" className="epub-icon-button" aria-label="Close" onClick={onClose}><X size={18} /></button>
        </header>
        <canvas ref={canvasRef} width={QUOTE_WIDTH} height={QUOTE_HEIGHT} role="img" aria-label={`Quote from ${title}: ${text}`} />
        <div className="epub-quote-looks" role="group" aria-label="Look">
          {looks.map((entry) => (
            <button key={entry.id} type="button" aria-pressed={entry.id === look} onClick={() => setPicked(entry.id)}>
              <i aria-hidden="true" style={{ background: entry.swatch }} />
              <span>{entry.label}</span>
            </button>
          ))}
        </div>
        {shortened ? <p className="epub-sheet-hint">This passage is too long for one picture, so it ends early. Select less to show all of it.</p> : null}
        {error ? <p className="epub-sheet-hint" role="alert">{error}</p> : null}
        <button type="button" className="epub-passage-button primary" disabled={busy || !fontsReady} onClick={() => void share()}>
          <Share2 size={17} /><span>{busy ? "Preparing…" : "Share image"}</span>
        </button>
      </section>
    </div>
  );
}
