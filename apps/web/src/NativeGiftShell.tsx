import type { ReactNode } from "react";
import { GiftAppBoundary } from "./GiftAppBoundary";
import { deviceGiftReceiving } from "./giftReceiving";

export default function NativeGiftShell({ children }: { children: ReactNode }) {
  return <GiftAppBoundary enabled native receiving={deviceGiftReceiving}>
    {children}
  </GiftAppBoundary>;
}
