import { registerPlugin } from "@capacitor/core";
import type { NativeGiftPlugin } from "./giftDeviceImport.ts";
import type { NativeGiftRecoveryBackend } from "./giftNativeRecovery.ts";
import type { NativeGiftStagingBackend } from "./giftNativeStaging.ts";

// Capacitor registers by name. Share one proxy across startup and the lazy gift screen.
export const nativeGift = registerPlugin<NativeGiftPlugin & NativeGiftRecoveryBackend & NativeGiftStagingBackend>("GiftImport");
