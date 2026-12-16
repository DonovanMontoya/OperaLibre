// Members of epub.js 0.3 that the reader uses but its bundled types leave out
// or get wrong. Each one below is checked against node_modules/epubjs/src.
// Import a type from this module (`import type`) wherever one of them is
// read, so the augmentation is part of every tsconfig that compiles the file.

import type Contents from "epubjs/types/contents";
import type View from "epubjs/types/managers/view";
import type { MarkedView } from "./readerAnnotations";

/** Rendition.views(): the manager's Views collection, or [] before a manager is attached. */
export interface RenditionViews {
  all(): View[];
}

/** The parts of the attached view manager the reader reads. */
export interface RenditionManager {
  layout?: { name?: string };
}

/** What Book.unarchive hands to Archive.open, which passes it to JSZip. */
export type EpubArchiveInput = ArrayBuffer | Blob | string;

declare module "epubjs/types/book" {
  export default interface Book {
    /** The bundled types name the DOM's WebSocket BinaryType here; the input is the EPUB's bytes. */
    unarchive(input: EpubArchiveInput, encoding?: string): Promise<unknown>;
  }
}

declare module "epubjs/types/rendition" {
  export default interface Rendition {
    /** Set once the rendition attaches; resize() throws before then. */
    manager?: RenditionManager;
    /** The bundled types say one Contents; it returns the manager's list, or []. */
    getContents(): Contents[];
    views(): RenditionViews | View[];
    /** The third argument is the place to turn to after the relayout. */
    resize(width: number, height: number, epubcfi?: string): void;
  }
}

declare module "epubjs/types/utils/queue" {
  export default interface Queue {
    /** false or undefined when idle; true or the task's promise while a task runs. */
    running?: boolean | Promise<unknown>;
  }
}

declare module "epubjs/types/managers/view" {
  export default interface View extends MarkedView {}
}
