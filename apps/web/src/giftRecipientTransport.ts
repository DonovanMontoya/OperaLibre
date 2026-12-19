import type { GiftDetails, GiftLink } from "./ExperimentalGiftRoute";

export type VerifiedRecipientDetails = GiftDetails & { connectivity?: RTCConfiguration; transfer: { room: string; size: number; sha256: string; expiresAt: number } };

/** No verifier is supplied by default: a caller must authenticate the preview
 * and bind its archive digest, size, room and selection before returning it. */
export type GiftPreviewAuthorization = { capability: { payload: string; signature: string }; recoverySecret: string };
export type VerifiedPreviewSource = (link: GiftLink, signal: AbortSignal, authorization?: GiftPreviewAuthorization) => Promise<VerifiedRecipientDetails>;
