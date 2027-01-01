export type GiftFailure = "expired" | "revoked" | "offline" | "unsupported" | "connection" | "save" | "unavailable";

export class GiftScreenError extends Error {
  readonly reason: GiftFailure;

  constructor(reason: GiftFailure) {
    super(reason);
    this.reason = reason;
  }
}
