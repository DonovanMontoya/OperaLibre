// The lifecycle and follow-along specs reach into epub.js through
// window.__operalibreReader. epub.js 0.3's bundled types disagree with its
// runtime in the places listed here, so these declarations add the runtime
// shapes. Interface merging puts these overloads ahead of the bundled ones.
import type { Location } from 'epubjs';
import type Contents from 'epubjs/types/contents';
import type Manager from 'epubjs/types/managers/manager';

// src/epubjsTypes.ts declares Rendition.manager as RenditionManager with only
// the members the app reads. The specs also reach these manager internals.
declare module '../src/epubjsTypes' {
  interface RenditionManager extends Pick<Manager, 'display'> {
    container: HTMLElement;
    updateLayout(): void;
  }
}

declare module 'epubjs/types/rendition' {
  export default interface Rendition {
    // Returns the start and end of the shown page, not a single location.
    currentLocation(): Location | undefined;
    // Returns one Contents per shown view.
    getContents(): Contents[];
    // The bundled types split string and number targets into two overloads.
    display(target?: string | number): Promise<void>;
  }
}

declare module 'epubjs/types/annotations' {
  export default interface Annotations {
    // Internal store keyed by annotation hash.
    _annotations: Record<string, { cfiRange: string }>;
  }
}
