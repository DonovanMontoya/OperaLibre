/** Unified EPUB archive and resource-substitution layer supporting both
 * whole-file ZIP ArrayBuffers and lazy authenticated streaming entry URLs. */

import { dirnamePosix, resolvePosix, type ManifestItem } from "./package.ts";
import { EpubAssetLimitError, ZipReader } from "./zip.ts";

export interface EpubArchive {
  /** The signal gives up on this read alone; an archive may finish it anyway. */
  getText(path: string, signal?: AbortSignal): Promise<string>;
  createUrl(path: string, mimeType?: string): Promise<string>;
  createCssUrl(text: string): string;
  revokeUrl(url: string): void;
  destroy(): void;
  hasFallback?: () => boolean;
  recoverAssets?: () => Promise<boolean>;
}

/** In-memory ZIP archive adapter backed by our bounded ZipReader. */
export class ZipEpubArchive implements EpubArchive {
  private readonly reader: ZipReader;
  private readonly cssUrls = new Set<string>();

  constructor(buffer: ArrayBuffer | Uint8Array) {
    this.reader = ZipReader.open(buffer);
  }

  getText(path: string): Promise<string> {
    return this.reader.getText(path);
  }

  createUrl(path: string, mimeType?: string): Promise<string> {
    return this.reader.createUrl(path, mimeType);
  }

  createCssUrl(text: string): string {
    const url = URL.createObjectURL(new Blob([text], { type: "text/css" }));
    this.cssUrls.add(url);
    return url;
  }

  revokeUrl(url: string): void {
    if (this.cssUrls.delete(url)) {
      URL.revokeObjectURL(url);
    } else {
      this.reader.revokeUrl(url);
    }
  }

  destroy(): void {
    for (const url of this.cssUrls) {
      URL.revokeObjectURL(url);
    }
    this.cssUrls.clear();
    this.reader.destroy();
  }
}

const MAX_CSS_BYTES = 16 * 1024 * 1024;
const MAX_REWRITE_GROWTH = 16 * 1024 * 1024;

function decodedPath(path: string): string {
  try {
    return decodeURIComponent(path);
  } catch {
    return path;
  }
}

/** Manages manifest asset replacement URLs and lazy CSS rewriting. */
export class EpubResources {
  readonly items: ManifestItem[];
  readonly urls: string[];
  readonly replacementUrls: Array<string | undefined>;
  private readonly archive: EpubArchive;
  private readonly cssIndices: number[];

  constructor(manifest: Record<string, ManifestItem>, archive: EpubArchive) {
    this.archive = archive;
    // Include all non-XHTML/HTML assets (images, CSS, fonts, SVG, media).
    this.items = Object.values(manifest).filter(
      (item) => item.mediaType !== "application/xhtml+xml" && item.mediaType !== "text/html"
    );
    this.urls = this.items.map((item) => item.href);
    this.replacementUrls = new Array<string | undefined>(this.items.length).fill(undefined);
    this.cssIndices = [];
    this.items.forEach((item, index) => {
      const path = decodedPath(item.resolvedPath);
      if (!this.indices.has(path)) this.indices.set(path, index);
      if (item.mediaType === "text/css" || item.href.toLowerCase().endsWith(".css")) {
        this.cssIndices.push(index);
      }
    });
  }

  private destroyed = false;
  private readonly indices = new Map<string, number>();

  private checkActive(): void {
    if (this.destroyed) throw new DOMException("Book closed", "AbortError");
  }

  private rewriter(documentPath: string) {
    const dir = dirnamePosix(documentPath);
    let growth = 0;
    const url = (original: string): string => {
      const value = original.trim();
      if (!value || /^(?:#|[a-z][a-z0-9+.-]*:|\/\/)/i.test(value)) return original;
      const index = this.indices.get(decodedPath(resolvePosix(dir, value)));
      const target = index === undefined ? undefined : this.replacementUrls[index];
      if (!target) return original;
      const fragment = value.indexOf("#");
      growth += Math.max(0, target.length - (fragment < 0 ? value.length : fragment));
      if (growth > MAX_REWRITE_GROWTH) throw new Error("EPUB resource expansion limit exceeded");
      return target + (fragment < 0 ? "" : value.slice(fragment));
    };
    const css = (text: string) => text.replace(
      /(\burl\(\s*|@import\s+)("[^"]*"|'[^']*'|[^\s)'"]+)/gi,
      (_match, prefix: string, token: string) => {
        const quote = /^['"]/.test(token) ? token[0] : "";
        return prefix + quote + url(quote ? token.slice(1, -1) : token) + quote;
      }
    );
    return { url, css };
  }

  private async prepareAsset(index: number, path: string, mediaType: string): Promise<void> {
    const previous = this.replacementUrls[index];
    try {
      const next = await this.archive.createUrl(path, mediaType || undefined);
      if (this.destroyed) this.archive.revokeUrl(next);
      this.checkActive();
      this.replacementUrls[index] = next;
      if (previous && previous !== next) this.archive.revokeUrl(previous);
    } catch (error) {
      if (error instanceof Error && error.name === "AbortError") throw error;
      if (error instanceof EpubAssetLimitError) throw error;
      // A missing optional asset should not abort opening the book.
    }
  }

  // Some conversions omit inline images from the OPF. Resolve only local
  // raster images through the same archive and budgets as declared assets.
  private async includeImage(src: string, documentPath: string): Promise<void> {
    const href = src.trim();
    if (!href || /^(?:[a-z][a-z0-9+.-]*:|[/\\]{2})/i.test(href)) return;
    const resolvedPath = resolvePosix(dirnamePosix(documentPath), href);
    const key = decodedPath(resolvedPath);
    const extension = /\.(png|gif|jpe?g|webp|avif)$/i.exec(key)?.[1]?.toLowerCase();
    if (!extension || this.indices.has(key) || this.items.length >= 50_000) return;
    this.checkActive();
    const mediaType = "image/" + (extension === "jpg" ? "jpeg" : extension);
    const index = this.items.length;
    this.indices.set(key, index);
    this.items.push({ id: "", href, resolvedPath, mediaType, properties: [] });
    this.urls.push(href);
    this.replacementUrls.push(undefined);
    await this.prepareAsset(index, resolvedPath, mediaType);
  }

  async substitute(content: string, documentPath: string): Promise<string> {
    const { url, css } = this.rewriter(documentPath);
    const parser = new DOMParser();
    let doc = parser.parseFromString(content, "application/xhtml+xml");
    if (doc.getElementsByTagName("parsererror").length) doc = parser.parseFromString(content, "text/html");
    for (const element of Array.from(doc.getElementsByTagName("*"))) {
      for (const attr of Array.from(element.attributes)) {
        const name = attr.name.toLowerCase();
        // Keep internal navigation in book coordinates, including image pages.
        if ((name === "href" || name === "xlink:href")
          && (element.localName === "a" || element.localName === "area")) continue;
        if (["src", "href", "xlink:href", "poster", "background"].includes(name)
          || (name === "data" && element.localName === "object")) {
          if (name === "src" && element.localName === "img") await this.includeImage(attr.value, documentPath);
          attr.value = url(attr.value);
        } else if (name === "style") {
          attr.value = css(attr.value);
        }
      }
      if (element.localName === "style") element.textContent = css(element.textContent ?? "");
    }
    return new XMLSerializer().serializeToString(doc);
  }

  /** Sequential preparation bounds concurrent inflaters and transient CSS buffers. */
  async prepare(): Promise<void> {
    const cssSet = new Set(this.cssIndices);
    for (const [index, item] of this.items.entries()) {
      this.checkActive();
      if (cssSet.has(index) || this.indices.get(decodedPath(item.resolvedPath)) !== index) continue;
      await this.prepareAsset(index, item.resolvedPath, item.mediaType);
    }
    let cssBytes = 0;
    for (const index of this.cssIndices) {
      this.checkActive();
      const path = this.items[index].resolvedPath;
      if (this.indices.get(decodedPath(path)) !== index) continue;
      let text: string;
      try {
        text = await this.archive.getText(path);
      } catch (error) {
        if (error instanceof Error && error.name === "AbortError") throw error;
        if (error instanceof EpubAssetLimitError) throw error;
        continue;
      }
      this.checkActive();
      const rewritten = this.rewriter(path).css(text);
      cssBytes += new Blob([rewritten]).size;
      if (cssBytes > MAX_CSS_BYTES) throw new Error("EPUB stylesheet size limit exceeded");
      const previous = this.replacementUrls[index];
      this.replacementUrls[index] = this.archive.createCssUrl(rewritten);
      if (previous) this.archive.revokeUrl(previous);
    }
    this.checkActive();
  }

  destroy(): void {
    this.destroyed = true;
    for (let i = 0; i < this.replacementUrls.length; i += 1) {
      const url = this.replacementUrls[i];
      if (url) {
        this.archive.revokeUrl(url);
        this.replacementUrls[i] = undefined;
      }
    }
  }
}
