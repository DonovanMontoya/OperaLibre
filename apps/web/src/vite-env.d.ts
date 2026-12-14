/// <reference types="vite/client" />

declare const __OPERALIBRE_FRONTEND_VERSION__: string;
declare const __OPERALIBRE_DEV_PROXY_PORT__: string;

// What the dev-only reader debug hook in EpubReadalong exposes. Lifecycle and
// follow-along tests drive the reader through it.
interface OperaLibreReaderDebug {
  book: import("epubjs").Book;
  rendition: import("epubjs").Rendition;
}

interface Window {
  // Injected by apps/macos before any page script runs; see main.swift.
  readonly __OPERALIBRE_NATIVE_SHELL__?: boolean;
  // Set by EpubReadalong in development builds only.
  __operalibreReader?: OperaLibreReaderDebug;
  __operalibreReaderOpens?: string[];
}
