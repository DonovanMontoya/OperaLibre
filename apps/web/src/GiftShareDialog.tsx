import { useEffect, useRef, useState } from "react";
import { AudioLines, BookOpen, Gift, Headphones, ImageIcon, Tag, X, type LucideIcon } from "lucide-react";
import { captureGiftOwnerSetupGuard as captureGiftServerGuard, createSelectedBookGift, getBookGiftInventory, revokePendingGift } from "./api";
import { ApiError } from "./apiError";
import { useModalFocus } from "./useModalFocus";
import { alignmentGiftSelection, defaultGiftSelection, giftAssetDisabledReason, giftSelectionSummary, giftSizeLabel, parseCreatedGift, parseGiftInventory, selectedGiftRequest, type CreatedGift, type GiftInventory, type GiftInventoryAsset, type SelectedGiftRequest, type SenderCreatedGift } from "./giftSelectionModel";
import { directGiftUrl } from "./giftAppLinks";
import "./giftShare.css";

export type GiftSenderApi = {
  captureGuard?: () => () => boolean;
  inventory(bookId: string, signal: AbortSignal): Promise<GiftInventory>;
  revokePending?(id: string, signal: AbortSignal): Promise<void>;
  create(input: SelectedGiftRequest, signal: AbortSignal): Promise<SenderCreatedGift>;
};
const senderApi: GiftSenderApi = { captureGuard: captureGiftServerGuard, inventory: getBookGiftInventory, create: createSelectedBookGift, revokePending: revokePendingGift };

// Readers choose parts of a book, not files; the file name stays as a hint.
const ASSET_NAMES: Record<GiftInventoryAsset["kind"], [string, LucideIcon]> = {
  metadata: ["Book details", Tag],
  ebook: ["Ebook", BookOpen],
  cover: ["Cover art", ImageIcon],
  audio: ["Audiobook", Headphones],
  alignment: ["Follow-along timing", AudioLines]
};

function expiryLabel(seconds: number) {
  const at = new Date(seconds * 1000);
  const sameDay = at.toDateString() === new Date().toDateString();
  return at.toLocaleString([], sameDay ? { hour: "numeric", minute: "2-digit" } : { weekday: "short", hour: "numeric", minute: "2-digit" });
}

const DURATION_REFUSED = "This broker declined the longer link. Choose 15 minutes and try again, or ask the server owner to update the gift broker.";

function creationError(failure: unknown, expiry: number) {
  if (failure instanceof ApiError) {
    if (failure.status === 409 && failure.message.startsWith("The gift broker rejected this link duration")) {
      return DURATION_REFUSED;
    }
    if (failure.status === 409 && failure.message.startsWith("The gift broker declined the reservation")) {
      return "The broker declined this gift. No link was created. Ask the server owner to run Check connection in Book gifts.";
    }
    if (failure.status === 429 && failure.message.startsWith("Too many retained share invitations")) {
      return "The gift slots are full. Revoke a waiting gift or ask the owner to choose Retry broker cleanup under Book gifts → Update setup → Maintenance.";
    }
    if (failure.status === 429 && failure.message.startsWith("Share transfer capacity is full")) {
      return "All gift transfers are busy. Revoke a waiting link or try again after a gift finishes or expires.";
    }
    if (failure.status === 503 && failure.message.startsWith("Broker room reservation failed") && expiry > 900) {
      return "The broker couldn’t reserve this link. Older brokers accept up to 15 minutes. Try a shorter link or ask the owner to update the broker and retry cleanup.";
    }
    if (failure.status === 400 && failure.message.startsWith("Could not prepare gift connection settings")) {
      return "The relay couldn’t prepare this gift. Ask the server owner to run Check connection in Book gifts.";
    }
  }
  return "Gift creation could not be confirmed. The server may be offline, or gifts may not be set up on it. An invitation might still exist until it expires, so check before trying again.";
}

export function GiftShareDialog({ bookId, api = senderApi, alignmentReady = false, onClose }: { bookId: string; api?: GiftSenderApi; alignmentReady?: boolean; onClose(): void }) {
  const [inventory, setInventory] = useState<GiftInventory | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [message, setMessage] = useState("");
  const [permission, setPermission] = useState(false);
  const [useBroker, setUseBroker] = useState(false);
  const [expiry, setExpiry] = useState(900);
  const [phase, setPhase] = useState<"loading" | "ready" | "creating" | "created" | "load-error">("loading");
  const [error, setError] = useState("");
  const [status, setStatus] = useState("");
  const notice = useRef<HTMLParagraphElement>(null);
  useEffect(() => { if (error || status) notice.current?.scrollIntoView({ block: "start" }); }, [error, status]);
  const [created, setCreated] = useState<CreatedGift | null>(null);
  const originalUrl = created?.giftUrl ?? "";
  const appUrl = import.meta.env.VITE_DIRECT_GIFT_LINKS === "false" ? originalUrl : directGiftUrl(originalUrl);
  const shareUrl = useBroker ? originalUrl : appUrl;
  const [revocation, setRevocation] = useState<"idle" | "pending" | "done">("idle");
  const [confirmId, setConfirmId] = useState<string | null>(null);
  const revokeGift = useRef<SenderCreatedGift["revoke"]>(undefined);
  const [reload, setReload] = useState(0);
  const controller = useRef<AbortController | null>(null);
  const pending = useRef(new Set<AbortController>());
  const creating = useRef(false);
  const attempt = useRef(0);
  const sameServer = useRef<(() => boolean) | null>(null);
  const summary = inventory ? giftSelectionSummary(inventory, selected, { alignmentReady }) : null;
  const messageLength = Array.from(message).length;
  const stopCreation = () => {
    controller.current?.abort(); attempt.current++;
    creating.current = false;
    setPhase("ready");
    setError("Stopped waiting. The server may have created the gift anyway, and it would stay valid until it expires. Stopping does not revoke it. Trying again can create another invitation.");
  };
  const dismiss = () => {
    if (phase === "creating") stopCreation();
    else if (revocation === "pending") { controller.current?.abort(); setRevocation("idle"); setError("Stopped waiting for revocation. The server may have revoked the gift already. Revoke again to be sure."); }
    else { controller.current?.abort(); onClose(); }
  };
  const dialogRef = useModalFocus<HTMLFormElement>(dismiss);

  useEffect(() => {
    sameServer.current = api.captureGuard?.() ?? (() => true);
    const active = new AbortController(); controller.current = active;
    const requests = pending.current; requests.add(active);
    const sequence = ++attempt.current;
    setPermission(false);
    setInventory(null); setPhase("loading"); setError(""); setConfirmId(null);
    void api.inventory(bookId, active.signal).then(value => {
      if (active.signal.aborted || sequence !== attempt.current) return;
      const parsed = parseGiftInventory(value, bookId);
      setInventory(parsed); setSelected(defaultGiftSelection(parsed)); setPhase("ready");
    }).catch(() => { if (!active.signal.aborted && sequence === attempt.current) { setPhase("load-error"); setError("Gift inventory is unavailable. This server may not support gifts, or your account may not be allowed to send them. No link was created."); } }).finally(() => requests.delete(active));
    return () => { for (const request of requests) request.abort(); requests.clear(); };
  }, [api, bookId, reload]);

  async function create() {
    if (!inventory || !permission || phase !== "ready" || creating.current) return;
    if (!sameServer.current?.()) { setError("The connected server or sign-in changed. Close this and open it again before creating a link."); return; }
    let input: SelectedGiftRequest;
    try { input = selectedGiftRequest(inventory, selected, message, expiry, { alignmentReady }); }
    catch (failure) { setError(failure instanceof Error ? failure.message : "Check the selected contents."); return; }
    const active = new AbortController(); controller.current = active;
    creating.current = true;
    pending.current.add(active);
    const sequence = ++attempt.current;
    setPhase("creating"); setError(""); setStatus("");
    try {
      const response = await api.create(input, active.signal);
      const result = parseCreatedGift(response);
      if (!active.signal.aborted && sequence === attempt.current) {
        revokeGift.current = response.revoke;
        // Keep the management token only in the API's private bound callback,
        // never in rendered state, copied gift text or persistent storage.
        setCreated({ giftUrl: result.giftUrl, expiresAt: result.expiresAt, relayConfigured: result.relayConfigured }); setPhase("created"); setMessage("");
      }
    } catch (failure) {
      if (!active.signal.aborted && sequence === attempt.current) {
        setPhase("ready");
        setError(creationError(failure, expiry));
      }
    } finally { pending.current.delete(active); if (sequence === attempt.current) creating.current = false; }
  }

  async function revoke(pendingId?: string) {
    if (revocation !== "idle" || creating.current) return;
    if (pendingId && !sameServer.current?.()) { setError("The server or sign-in changed. Reopen this sheet before revoking a gift."); return; }
    const cancel = pendingId ? api.revokePending?.bind(api, pendingId) : revokeGift.current;
    if (!cancel) return;
    creating.current = true;
    const active = new AbortController(); controller.current = active; pending.current.add(active);
    setRevocation("pending"); setError(""); setStatus("");
    try {
      await cancel(active.signal);
      if (active.signal.aborted) return;
      if (pendingId) {
        setInventory(current => current && ({ ...current, pendingGifts: current.pendingGifts?.filter(gift => gift.id !== pendingId) }));
        setConfirmId(null);
        setRevocation("idle");
      } else setRevocation("done");
      setStatus("Gift revoked. The link no longer opens. Downloaded or offline copies cannot be recalled.");
    } catch (failure) {
      if (active.signal.aborted) return;
      setRevocation("idle");
      setError(failure instanceof ApiError && failure.status === 503 && failure.message.startsWith("Share revoked locally")
        ? "The server stopped this gift. Ask the owner to retry broker cleanup before sending another."
        : "Revocation could not be confirmed by the original server. It may be offline, or your sign-in there may have expired. Try again before assuming the link has stopped working.");
    }
    finally { pending.current.delete(active); creating.current = false; }
  }

  const feedback = <>
    {error ? <p ref={notice} role="alert" className="gift-share-alert">{error}</p> : null}
    {!error && status ? <p ref={notice} role="status" className="gift-share-status">{status}</p> : null}
  </>;
  const busy = phase === "creating" || revocation === "pending";
  const audioCount = inventory?.assets.filter(asset => asset.kind === "audio").length ?? 0;
  return <div className="gift-share-scrim">
    <form ref={dialogRef} tabIndex={-1} className="gift-share-dialog" role="dialog" aria-modal="true" aria-labelledby="gift-share-title" onSubmit={event => { event.preventDefault(); void create(); }}>
      <header className="gift-share-head">
        <h2 id="gift-share-title">{created ? "Your gift link" : "Give this book"}</h2>
        <button type="button" className="gift-share-close" aria-label={busy ? "Stop waiting for gift operation" : "Close gift sharing"} onClick={dismiss}><X size={20} aria-hidden="true" /></button>
      </header>
      <div className="gift-share-body" key={created ? "link" : "selection"}>
        {(created?.relayConfigured ?? inventory?.relayConfigured) === false && revocation !== "done" ? <p className="gift-share-alert gift-share-network" role="note">
          <strong>No gift relay.</strong> On cellular or another Wi-Fi network, the cover may load while the download fails. Ask the owner to enable the relay in Administration → Experiments → Book gifts, then create a new link.
        </p> : null}
        {phase === "loading" ? <p className="gift-share-quiet" role="status">Checking what this book can include…</p> : null}
        {phase === "load-error" ? <button type="button" className="gift-share-secondary" onClick={() => setReload(value => value + 1)}>Reload contents</button> : null}
        {inventory && !created ? <>
          <div className="gift-share-book">
            <span className="gift-share-book-mark" aria-hidden="true"><Gift size={22} /></span>
            <div><h3>{inventory.title}</h3><p>Choose what to send. They keep their own copy on their device.</p></div>
          </div>
          {feedback}
          <div className="gift-share-timing">
            <label className="gift-share-note-label" htmlFor="gift-expiry">Link works for</label>
            <select id="gift-expiry" className="gift-share-expiry" disabled={busy} value={expiry} onChange={event => {
              setExpiry(Number(event.currentTarget.value));
              if (error === DURATION_REFUSED) setError("");
            }}>
              {[[300, "5 minutes"], [900, "15 minutes"], [3600, "1 hour"], [21600, "6 hours"], [86400, "24 hours"]].map(([seconds, label]) => <option key={seconds} value={seconds}>{label}</option>)}
            </select>
          </div>
          {api.revokePending && !!inventory.pendingGifts?.length ? <details className="gift-share-pending">
            <summary>Your pending gifts ({inventory.pendingGifts.length})</summary>
            <p className="gift-share-quiet">Each link uses a transfer slot. Revoking one stops any download still in progress.</p>
            {inventory.pendingGifts.map(gift => <div className="gift-share-pending-row" key={gift.id}>
              <div><strong>{gift.title}</strong><p className="gift-share-quiet">Expires {expiryLabel(gift.expiresAt)}</p></div>
              {confirmId === gift.id ? <div className="gift-share-actions">
                <button type="button" className="gift-share-secondary" disabled={busy} onClick={() => setConfirmId(null)}>Keep</button>
                <button type="button" className="gift-share-secondary gift-share-danger" disabled={busy} onClick={() => void revoke(gift.id)}>{revocation === "pending" ? "Revoking…" : "Confirm revoke"}</button>
              </div> : <button type="button" className="gift-share-secondary gift-share-danger" disabled={busy} aria-label={`Revoke ${gift.title}`} onClick={() => setConfirmId(gift.id)}>Revoke</button>}
            </div>)}
          </details> : null}
          <fieldset className="gift-share-group" disabled={phase === "creating"}>
            <legend>What to include</legend>
            <ul className="gift-share-assets">
              {inventory.assets.map((asset, index) => {
                const reason = giftAssetDisabledReason(asset, alignmentReady);
                const descriptionId = `gift-asset-reason-${index}`;
                const [name, Icon] = ASSET_NAMES[asset.kind];
                const note = reason ?? (asset.kind === "metadata" ? "Title, author and chapters. Always included." : asset.kind === "alignment" ? `Adds the ebook and ${audioCount === 1 ? "the audiobook" : `all ${audioCount} audio files`} so the text can follow the narration.` : null);
                const locked = asset.kind === "metadata" || !!reason;
                return <li className="gift-share-asset" data-locked={locked || undefined} key={asset.id}>
                  <label>
                    <input type="checkbox" checked={selected.includes(asset.id)} disabled={locked} aria-describedby={note ? descriptionId : undefined} onChange={event => {
                      const checked = event.currentTarget.checked;
                      if (checked && asset.kind === "alignment") {
                        try { const plan = alignmentGiftSelection(inventory, asset.id, selected, { alignmentReady }); if (plan.disabledReason) throw new Error(plan.disabledReason); setSelected(plan.selectedAssetIds); }
                        catch (failure) { setError(failure instanceof Error ? failure.message : "Alignment dependencies are unavailable."); }
                      } else setSelected(current => checked ? [...current, asset.id] : current.filter(id => id !== asset.id));
                    }} />
                    <Icon className="gift-share-asset-icon" size={18} aria-hidden="true" />
                    <span className="gift-share-asset-name"><strong>{name}</strong><small>{asset.fileName}</small></span>
                    <span className="gift-share-asset-size">{giftSizeLabel(asset.sizeBytes)}</span>
                  </label>
                  {note ? <p className="gift-share-asset-note" id={descriptionId}>{note}</p> : null}
                </li>;
              })}
            </ul>
          </fieldset>
          <fieldset className="gift-share-group" disabled={phase === "creating"}>
            <label className="gift-share-note-label" htmlFor="gift-share-note">Personal message (optional)</label>
            <textarea id="gift-share-note" className="gift-share-note" value={message} maxLength={4000} rows={4} placeholder="Write something for the inside cover" aria-describedby="gift-message-help" onChange={event => setMessage(event.currentTarget.value)} />
            <small id="gift-message-help" className="gift-share-quiet" data-over={messageLength > 1000 || undefined}>{messageLength}/1000. Only the person who opens the gift sees this.</small>
            {messageLength > 1000 ? <p role="alert" className="gift-share-alert">Shorten the message to 1000 characters or fewer.</p> : null}
          </fieldset>
          <p className="gift-share-quiet">The recipient needs a recent OperaLibre phone app with book gifts. They can accept without a server account. Keep your server online until the download finishes.</p>
          <p className="gift-share-quiet">No DRM removal is provided. Protected files are left out when the server recognizes them, but this is not a guarantee of DRM detection.</p>
          <label className="gift-share-check">
            <input type="checkbox" checked={permission} disabled={busy} onChange={event => setPermission(event.currentTarget.checked)} />
            I have the right to share this book and the selected files.
          </label>
        </> : null}
        {created ? <section className="gift-share-created" aria-label="Created gift link">
          <p>Send this in a private message. Anyone with the link can open the gift until <strong>{expiryLabel(created.expiresAt)}</strong>.</p>
          {appUrl !== originalUrl ? <label className="gift-share-check">
            <input type="checkbox" checked={useBroker} onChange={event => { setUseBroker(event.currentTarget.checked); setStatus(""); }} />
            Use the sender’s link instead of gift.operalibre.com
          </label> : null}
          <label className="gift-share-link-label" htmlFor="gift-share-link">Private gift URL</label>
          <textarea id="gift-share-link" className="gift-share-link" readOnly rows={3} value={shareUrl} onFocus={event => event.currentTarget.select()} />
          <button type="button" className="gift-share-primary" disabled={revocation !== "idle"} onClick={() => {
            if (!navigator.clipboard?.writeText) { setStatus("Select the link above and copy it."); return; }
            void navigator.clipboard.writeText(shareUrl).then(() => setStatus("Link copied. Paste it into a private message.")).catch(() => setStatus("Could not copy. Select the link above and copy it."));
          }}>Copy gift link</button>
          <div className="gift-share-revoke">
            <p>Changed your mind? Revoking stops the link from opening. A copy someone already accepted stays with them.</p>
            <button type="button" className="gift-share-secondary gift-share-danger" disabled={!revokeGift.current || revocation !== "idle"} onClick={() => void revoke()}>{revocation === "pending" ? "Revoking gift…" : revocation === "done" ? "Gift revoked" : "Revoke gift"}</button>
            {!revokeGift.current ? <p className="gift-share-quiet">This server can't revoke gifts. The link stops working when it expires.</p> : null}
          </div>
        </section> : null}
        {!inventory || created ? feedback : null}
      </div>
      <footer className="gift-share-foot">
        {inventory && !created && summary ? <div className="gift-share-total" aria-live="polite" aria-label="Selected gift contents">
          <span>Gift size: {giftSizeLabel(summary.sizeBytes)}</span>
          <small>Up to {giftSizeLabel(inventory.maxBytes)}</small>
          {summary.errors.length ? <ul className="gift-share-problems">{summary.errors.map(problem => <li key={problem}>{problem}</li>)}</ul> : null}
        </div> : null}
        <div className="gift-share-actions">
          <button type="button" className="gift-share-secondary" onClick={dismiss}>{busy ? "Stop waiting" : created ? "Done" : "Cancel"}</button>
          {inventory && !created ? <button type="submit" className="gift-share-primary" disabled={!permission || busy || phase !== "ready" || !!summary?.errors.length || messageLength > 1000}>{phase === "creating" ? "Creating gift…" : "Create gift link"}</button> : null}
        </div>
      </footer>
    </form>
  </div>;
}
