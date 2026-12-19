export { EpubBook, EpubSection, EpubSpine, type EpubNavigation } from "./book.ts";
export { EpubResources, ZipEpubArchive, substituteUrls, type EpubArchive } from "./archive.ts";
export { EpubCFI, cfiFromElement, cfiFromRange, cfiSpineIndex, compareCfi, isCfiString, parseCfi, rangeFromCfi } from "./cfi.ts";
export { type EpubNavItem, type EpubPackaging, type ManifestItem, type SpineItemDescriptor } from "./package.ts";
export {
  EpubAnnotations,
  EpubQueue,
  EpubRendition,
  EpubThemes,
  type AnnotationEntry,
  type DisplayedLocation,
  type EpubContents,
  type EpubLocation,
  type RenditionManagerView,
  type RenditionOptions,
  type ThemeRuleMap
} from "./rendition.ts";
export { ZipReader } from "./zip.ts";

import { EpubBook } from "./book.ts";
import type { EpubArchive } from "./archive.ts";

export function openEpub(source: ArrayBuffer | EpubArchive): EpubBook {
  return new EpubBook(source);
}
