import { pendingGiftImportId } from "./giftDeviceImport";
import { createStagedGiftTracker } from "./giftStagedCleanup";

// Check for abandoned downloads on every launch. Only an expired entry
// needs the native archive code.
export const deviceStagedGifts = createStagedGiftTracker(
  () => localStorage,
  async giftId => (await import("./giftNativeStaging")).cleanupNativeGiftStaging(giftId),
  giftId => pendingGiftImportId(localStorage) === giftId
);
