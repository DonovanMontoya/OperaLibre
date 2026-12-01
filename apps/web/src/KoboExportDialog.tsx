import { Capacitor } from "@capacitor/core";
import { Directory, Filesystem } from "@capacitor/filesystem";
import { Share } from "@capacitor/share";
import { Usb, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { getServerUrl, getStoredToken, mediaUrl } from "./api";
import { writeKoboEpub } from "./koboTransfer";
import { useModalFocus } from "./useModalFocus";

declare global {
  interface Window {
    showSaveFilePicker?: (options: {
      id: string;
      suggestedName: string;
      types: { description: string; accept: Record<string, string[]> }[];
    }) => Promise<FileSystemFileHandle>;
  }
}

type Transfer =
  | { phase: "ready" | "preparing" | "saved" | "download" | "shared" }
  | { phase: "writing"; percent: number | null }
  | { phase: "error"; message: string };

function epubName(title: string) {
  const stem = title.replace(/[\\/:*?"<>|\u0000-\u001f]/g, " ").trim().slice(0, 100).replace(/[. ]+$/, "");
  return `${stem || "Audiobook"}.epub`;
}

// Android's receiving app can still be reading the shared file when the sheet
// closes. Keep the last export in cache until the next handoff.
let sharing = false;
async function shareNativeEpub(bookId: string, title: string, signal: AbortSignal) {
  if (sharing) throw new Error("A Kobo export is already being prepared.");
  sharing = true;
  const directory = Directory.Cache;
  const folder = "kobo-export";
  const path = `${folder}/${epubName(title)}`;
  try {
    await Filesystem.rmdir({ path: folder, directory, recursive: true }).catch(() => undefined);
    await Filesystem.mkdir({ path: folder, directory, recursive: true });
    const token = getStoredToken();
    await Filesystem.downloadFile({
      url: `${getServerUrl()}/api/books/${encodeURIComponent(bookId)}/readalong.epub`,
      headers: token ? { Authorization: `Bearer ${token}` } : {},
      path, directory
    });
    signal.throwIfAborted();
    const { uri } = await Filesystem.getUri({ path, directory });
    signal.throwIfAborted();
    await Share.share({ files: [uri], title });
  } catch (error) {
    await Filesystem.deleteFile({ path, directory }).catch(() => undefined);
    throw error;
  } finally {
    sharing = false;
  }
}

export function KoboExportDialog({ bookId, title, path, onClose }: {
  bookId: string; title: string; path: string; onClose: () => void;
}) {
  const [transfer, setTransfer] = useState<Transfer>({ phase: "ready" });
  const active = useRef<AbortController | null>(null);
  const dialogRef = useModalFocus<HTMLElement>(onClose);
  useEffect(() => () => active.current?.abort(), []);
  const mobileApp = Capacitor.isNativePlatform();
  const macApp = window.__OPERALIBRE_NATIVE_SHELL__ === true;
  const picker = window.showSaveFilePicker;
  const busy = transfer.phase === "preparing" || transfer.phase === "writing";
  const fileName = epubName(title);

  async function save() {
    if (active.current) return;
    const request = new AbortController();
    active.current = request;
    try {
      if (mobileApp) {
        setTransfer({ phase: "preparing" });
        await shareNativeEpub(bookId, title, request.signal);
        if (!request.signal.aborted) setTransfer({ phase: "shared" });
      } else if (picker) {
        // Opening the picker must be the first async step of the click. The
        // stable ID lets the browser remember the Kobo folder on later books.
        const file = await picker.call(window, {
          id: "operalibre-kobo", suggestedName: fileName,
          types: [{ description: "Read-along EPUB", accept: { "application/epub+zip": [".epub"] } }]
        });
        request.signal.throwIfAborted();
        setTransfer({ phase: "preparing" });
        const response = await fetch(mediaUrl(path), { credentials: "include", signal: request.signal });
        await writeKoboEpub(response, file, request.signal, percent => setTransfer({ phase: "writing", percent }));
        setTransfer({ phase: "saved" });
      }
    } catch (error) {
      if (!request.signal.aborted) {
        if (error instanceof Error && (error.name === "AbortError" || /cancel/i.test(error.message))) {
          setTransfer({ phase: "ready" });
        } else {
          setTransfer({ phase: "error", message: error instanceof Error ? error.message : "Could not save the EPUB. Check the connection and free space, then try again." });
        }
      }
    } finally {
      request.abort();
      active.current = null;
    }
  }

  const finished = transfer.phase === "saved" || transfer.phase === "download" || transfer.phase === "shared";
  return (
    <div className="modal-scrim unplayed-confirm-scrim" role="presentation">
      <section ref={dialogRef} tabIndex={-1} className="modal-card unplayed-confirm-card"
        role="dialog" aria-modal="true" aria-labelledby="kobo-export-title">
        <div className="modal-head"><h2 id="kobo-export-title">Send to Kobo</h2>
          <button type="button" className="icon-button" aria-label="Close Kobo export" onClick={onClose}><X size={18} /></button>
        </div>
        <p className="unplayed-confirm-copy"><strong>{title}</strong></p>
        {!finished && <p>Plug in your Kobo by USB and tap <strong>Connect</strong> on its screen.
          {mobileApp ? " In the share sheet, save the EPUB to the connected drive if it appears in Files."
            : picker || macApp ? " Choose KOBOeReader as the save location."
            : " Download the EPUB, then copy it from Downloads to the KOBOeReader drive."}</p>}
        <p>For synchronized playback, open the EPUB in KOReader with the <a href="https://github.com/stradichenko/audiobook.koplugin#quick-start" target="_blank" rel="noreferrer">Audiobook Read-Along plugin</a>.</p>
        <div role="status" aria-live="polite">
          {transfer.phase === "preparing" && "Preparing the EPUB on your server…"}
          {transfer.phase === "writing" && `Saving EPUB${transfer.percent === null ? "…" : ` · ${transfer.percent}%`}`}
          {transfer.phase === "saved" && "EPUB saved. If you saved it on the Kobo, you can eject the drive now."}
          {transfer.phase === "download" && "When the download finishes, copy the EPUB to KOBOeReader if you saved it elsewhere. Eject the drive once the copy finishes."}
          {transfer.phase === "shared" && "After Files finishes copying the EPUB to your Kobo, eject the drive."}
        </div>
        {transfer.phase === "error" && <p role="alert">{transfer.message}</p>}
        <div className="unplayed-confirm-actions">
          {finished ? <button type="button" className="unplayed-confirm-submit" onClick={onClose}>Done</button> : <>
            {!busy && <a className="download-btn" href={mediaUrl(path)} download={fileName}
              target={macApp ? undefined : "_blank"} rel="noreferrer" onClick={() => setTransfer({ phase: "download" })}>
              {macApp ? "Choose save location…" : "Download EPUB"}</a>}
            {!busy && (picker || mobileApp) && <button type="button" className="unplayed-confirm-submit" data-modal-initial-focus onClick={() => void save()}>
              <Usb size={16} /> {mobileApp ? "Save or share EPUB…" : "Choose Kobo drive…"}</button>}
            {busy && <button type="button" className="unplayed-confirm-cancel" onClick={onClose}>{mobileApp ? "Close" : "Cancel transfer"}</button>}
          </>}
        </div>
      </section>
    </div>
  );
}
