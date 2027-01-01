import { useCallback, useRef } from "react";
import type { StagedGiftTracker } from "./giftStagedCleanup";
import { deviceStagedGifts } from "./deviceStagedGifts";
import { compareAndSwapNativeGiftRecoveryState, loadOptionalNativeGiftRecoveryState } from "./giftNativeRecovery";
import { createNativeGiftStaging, recoverNativeGiftStaging } from "./giftNativeStaging";
import { createPersistentGiftTransport } from "./giftPersistentTransport";
import { fetchVerifiedGiftPreview } from "./giftPreviewSource";
import { GiftScreen, type GiftDownloadProgress, type GiftPreview } from "./GiftScreen";
import { GiftScreenError } from "./giftFailure.ts";
import { importNativeGift, type NativeGiftAsset, type GiftMetadata } from "./giftDeviceImport";
import "./giftScreen.css";
import type { GiftLink } from "./giftAppLinks";
export type { GiftLink };

export type GiftDetails = { preview: GiftPreview; giftId: string; assets: NativeGiftAsset[]; metadata: GiftMetadata };
export type GiftTransport = {
  /** Retrieve only bounded preview data; do not receive book assets. */
  preview(link: GiftLink, signal: AbortSignal): Promise<GiftDetails>;
  /** Receive an archive into app-private staging after explicit acceptance. */
  receive(link: GiftLink, details: GiftDetails, signal: AbortSignal, onProgress?: GiftDownloadProgress): Promise<void>;
};

const nativeTransport = createPersistentGiftTransport(fetchVerifiedGiftPreview, {
  storage: { loadOptional: loadOptionalNativeGiftRecoveryState, compareAndSwap: compareAndSwapNativeGiftRecoveryState },
  stages: { create: createNativeGiftStaging, recover: recoverNativeGiftStaging }
});

export function ExperimentalGiftRoute({ link, transport = nativeTransport, onClose, importGift = importNativeGift, staged = deviceStagedGifts }: {
  link: GiftLink;
  transport?: GiftTransport;
  onClose: () => void;
  importGift?: typeof importNativeGift;
  staged?: StagedGiftTracker;
}) {
  const details = useRef<GiftDetails | null>(null);
  const received = useRef<GiftDetails | null>(null);
  // The gift whose download is staged but not yet in the library.
  const unfinished = useRef<string | null>(null);
  const loadPreview = useCallback(async (signal: AbortSignal) => {
    details.current = null;
    const value = await transport.preview(link, signal);
    if (signal.aborted) throw new GiftScreenError("unavailable");
    details.current = value;
    return value.preview;
  }, [link, transport]);
  const accept = useCallback(async (signal: AbortSignal, onProgress: GiftDownloadProgress) => {
    const value = details.current;
    if (!value) throw new GiftScreenError("unavailable");
    unfinished.current = value.giftId;
    staged.note(value.giftId);
    // The sender can retire a one-time gift as soon as it confirms the
    // receipt. Local extraction retries must use that verified copy.
    if (received.current !== value) {
      await transport.receive(link, value, signal, onProgress);
      received.current = value;
    }
    if (signal.aborted) throw new GiftScreenError("unavailable");
    try {
      await importGift(value.giftId, value.assets, value.metadata);
    } catch {
      throw new GiftScreenError("save");
    }
    received.current = null;
    unfinished.current = null;
    await staged.finish(value.giftId);
  }, [link, transport, importGift, staged]);
  // Leaving a gift that did not arrive gives up on resuming it.
  const close = useCallback(() => {
    if (unfinished.current) void staged.finish(unfinished.current);
    onClose();
  }, [onClose, staged]);
  return <GiftScreen loadPreview={loadPreview} accept={accept} onClose={close} />;
}
