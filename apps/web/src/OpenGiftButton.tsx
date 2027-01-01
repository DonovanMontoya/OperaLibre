import { useContext } from "react";
import { OpenGiftContext } from "./giftReceiving";

export function OpenGiftButton({ className, disabled }: { className?: string; disabled?: boolean }) {
  const open = useContext(OpenGiftContext);
  if (!open) return null;
  return <button type="button" className={className} disabled={disabled} onClick={open}>Open a gift</button>;
}
