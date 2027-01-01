import { useState } from "react";
import { parsePastedGiftUrl, type NativeGiftLaunch } from "./giftAppLinks";

export function GiftLinkForm({ onOpen, onClose }: { onOpen: (gift: NativeGiftLaunch) => void; onClose: () => void }) {
  const [value, setValue] = useState("");
  const [invalid, setInvalid] = useState(false);
  const gift = parsePastedGiftUrl(value);

  return <main className="gift-screen" aria-labelledby="gift-heading">
    <section className="gift-plain">
      <h1 id="gift-heading">Open a gift</h1>
      <p>Paste the private link from someone you trust. You can preview the book before you accept it.</p>
      <form className="gift-link-form" noValidate autoComplete="off" onSubmit={event => {
        event.preventDefault();
        if (gift) onOpen(gift);
        else setInvalid(true);
      }}>
        <label htmlFor="gift-link">Private gift link</label>
        <input
          id="gift-link" type="text" inputMode="url" value={value}
          autoComplete="off" autoCapitalize="none" autoCorrect="off" spellCheck={false}
          placeholder="https://…" aria-invalid={invalid} aria-describedby="gift-link-note"
          onChange={event => {
            // Keep one extra character so an oversized paste cannot become a valid prefix.
            setValue(event.currentTarget.value.slice(0, 16385));
            setInvalid(false);
          }}
        />
        <p id="gift-link-note" className="gift-fineprint" aria-live="polite">
          {invalid ? "Paste the complete HTTPS gift link from the sender."
            : gift ? <>Opening this gift contacts <strong>{new URL(gift.link.broker).host}</strong>.</>
            : "The link stays on this device until you open the gift."}
        </p>
        <div className="gift-actions">
          <button type="submit" className="gift-primary">Preview gift</button>
          <button type="button" className="gift-secondary" onClick={onClose}>Cancel</button>
        </div>
      </form>
    </section>
  </main>;
}
