import type { KeyObject } from "node:crypto";

export type RootKey = { keyid: string; publicKey: string };
export type UpdateRoot = { type: "root"; version: number; threshold: number; keys: RootKey[] };
export type EnvelopeSignature = { keyid: string; sig: string };
export type SignedEnvelope = {
  payload: string;
  signatures: EnvelopeSignature[];
  roots?: Array<{ payload: string; signatures: EnvelopeSignature[] }>;
};
export type ReleaseTrust = {
  rootKeys: string[];
  rotations: Array<{ payload: string; signatures: EnvelopeSignature[] }>;
};

export const SIGNATURE_SUFFIX: string;
export const RELEASE_SIGNING_PUBLIC_KEY: string;
export function isLegacyUpdaterAsset(name: string): boolean;
export function signingMessage(tag: string, assetName: string, sha256Hex: string): Buffer;
export function envelopeMessage(type: string, payload: string): Buffer;
export function keyId(publicKeyBase64: string): string;
export function privateKeyFromSeed(seedBase64: string): KeyObject;
export function publicKeyBase64(privateKey: KeyObject): string;
export function readTrust(): Promise<ReleaseTrust>;
export function requireRootKey(privateKey: KeyObject): Promise<void>;
export function isValidRoot(root: unknown): root is UpdateRoot;
export function verifyManifestEnvelope(envelope: SignedEnvelope, rootKeys?: string[]): Promise<unknown>;
export function signEnvelope(privateKey: KeyObject, type: string, payload: string): EnvelopeSignature;
export function addSignature(envelope: SignedEnvelope, signature: EnvelopeSignature): SignedEnvelope;
export function fileSha256Hex(file: string): Promise<string>;
export function signAsset(privateKey: KeyObject, tag: string, assetName: string, sha256Hex: string): string;
export function signDirectory(directory: string, tag: string, privateKey: KeyObject): Promise<string[]>;
