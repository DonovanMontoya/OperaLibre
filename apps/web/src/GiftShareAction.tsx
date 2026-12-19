import { useEffect, useState } from "react";
import { Gift } from "lucide-react";
import { captureGiftOwnerSetupGuard as captureGiftServerGuard, getBookGiftsStatus, subscribeBookGiftsStatus } from "./api";

/** Whether to offer gifting here: the server's owner has turned the experiment
 * on, set up a broker, and allowed this account to send. */
export function useBookGiftSending(eligible: boolean): boolean {
  const [canSend, setCanSend] = useState(false);
  useEffect(() => {
    if (!eligible) { setCanSend(false); return; }
    let sequence = 0;
    const refresh = () => {
      const current = ++sequence;
      const sameServer = captureGiftServerGuard();
      setCanSend(false);
      void getBookGiftsStatus().then(status => {
        if (current === sequence && sameServer()) setCanSend(status.canSend);
      });
    };
    const unsubscribe = subscribeBookGiftsStatus(refresh);
    refresh();
    return () => { sequence++; unsubscribe(); };
  }, [eligible]);
  return eligible && canSend;
}

export function GiftShareAction({ enabled, onOpen }: { enabled: boolean; onOpen(): void }) {
  if (!enabled) return null;
  return <button className="book-action-item" type="button" onClick={onOpen} aria-haspopup="dialog"><Gift size={18} aria-hidden="true" /><span>Gift this book</span></button>;
}
