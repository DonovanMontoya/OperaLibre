/// <reference types="vite/client" />

declare const __OPERALIBRE_FRONTEND_VERSION__: string;
declare const __OPERALIBRE_DEV_PROXY_PORT__: string;

interface Window {
  // Injected by apps/macos before any page script runs; see main.swift.
  readonly __OPERALIBRE_NATIVE_SHELL__?: boolean;
  // Safari before 14.1 and older WebKit web views name AudioContext this way.
  webkitAudioContext?: typeof AudioContext;
  // Development builds log each reader open here; see EpubReadalong.tsx.
  __operalibreReaderOpens?: string[];
}
