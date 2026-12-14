// The lifecycle and follow-along specs reach into epub.js through
// window.__operalibreReader. epub.js 0.3's bundled types disagree with its
// runtime in the places listed here, so these declarations add the runtime
// shapes. Interface merging puts these overloads ahead of the bundled ones.
import type { Location } from 'epubjs';
import type Contents from 'epubjs/types/contents';
import type Manager from 'epubjs/types/managers/manager';

declare module 'epubjs/types/rendition' {
  export default interface Rendition {
    // Created when the rendition attaches; not declared upstream.
    manager?: Manager & { container: HTMLElement; updateLayout(): void };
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
