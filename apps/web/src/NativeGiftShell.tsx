import type { ReactNode } from "react";
import { GiftAppBoundary } from "./GiftAppBoundary";
import { compareAndSwapNativeGiftRecoveryState, loadOptionalNativeGiftRecoveryState } from "./giftNativeRecovery";
import { createNativeGiftStaging, recoverNativeGiftStaging } from "./giftNativeStaging";
import { createPersistentGiftTransport } from "./giftPersistentTransport";
import { fetchVerifiedGiftPreview } from "./giftPreviewSource";
import { deviceGiftReceiving } from "./giftReceiving";

// Gift links open only in the phone apps, which can store the book, and only
// after the device's owner turns receiving on. This module is loaded only
// there, so a browser never downloads the gift receiving screens.
const experimentalGiftTransport = createPersistentGiftTransport(fetchVerifiedGiftPreview, {
  storage: { loadOptional: loadOptionalNativeGiftRecoveryState, compareAndSwap: compareAndSwapNativeGiftRecoveryState },
  stages: { create: createNativeGiftStaging, recover: recoverNativeGiftStaging }
});

export default function NativeGiftShell({ children }: { children: ReactNode }) {
  return <GiftAppBoundary enabled native transport={experimentalGiftTransport} receiving={deviceGiftReceiving}>
    {children}
  </GiftAppBoundary>;
}
