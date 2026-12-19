/** Unified EPUB archive and resource-substitution layer supporting both
 * whole-file ZIP ArrayBuffers and lazy authenticated streaming entry URLs. */

import { dirnamePosix, relativePosix, type ManifestItem } from "./package.ts";
import { ZipReader } from "./zip.ts";

export interface EpubArchive {
  getText(path: string): Promise<string>;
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

/** Longest-first single-pass string substitution avoiding overlapping-substring corruption. */
export function substituteUrls(content: string, pairs: Array<[string, string]>): string {
  const map = new Map<string, string>();
  for (const [from, to] of pairs) {
    if (from && to) {
      map.set(from, to);
    }
  }
  if (map.size === 0) return content;
  const pattern = [...map.keys()]
    .sort((left, right) => right.length - left.length)
    .map((key) => key.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
    .join("|");
  return content.replace(new RegExp(pattern, "g"), (matched) => map.get(matched) ?? matched);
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
      if (item.mediaType === "text/css" || item.href.toLowerCase().endsWith(".css")) {
        this.cssIndices.push(index);
      }
    });
  }

  relativeTo(documentPath: string): string[] {
    const dir = dirnamePosix(documentPath);
    return this.items.map((item) => relativePosix(dir, item.resolvedPath));
  }

  substitute(content: string, documentPath?: string): string {
    const keys = documentPath ? this.relativeTo(documentPath) : this.urls;
    const pairs: Array<[string, string]> = [];
    for (let i = 0; i < keys.length; i += 1) {
      const target = this.replacementUrls[i];
      if (!target) continue;
      const key = keys[i];
      if (key) {
        pairs.push([key, target]);
        const encoded = encodeURI(key);
        if (encoded !== key) {
          pairs.push([encoded, target]);
        }
      }
    }
    return substituteUrls(content, pairs);
  }

  /** Builds replacement URLs for all non-CSS assets and rewrites CSS files. */
  async prepare(): Promise<void> {
    await this.buildAssetUrls();
    await this.rewriteCssFiles();
  }

  async buildAssetUrls(): Promise<void> {
    const cssSet = new Set(this.cssIndices);
    await Promise.all(
      this.items.map(async (item, index) => {
        if (cssSet.has(index)) return;
        const previous = this.replacementUrls[index];
        try {
          const next = await this.archive.createUrl(item.resolvedPath, item.mediaType || undefined);
          this.replacementUrls[index] = next;
          if (previous && previous !== next) {
            this.archive.revokeUrl(previous);
          }
        } catch (error) {
          if (error instanceof Error && error.name === "AbortError") throw error;
          // Missing optional asset should not abort opening the book.
        }
      })
    );
  }

  async rewriteCssFiles(): Promise<void> {
    await Promise.all(
      this.cssIndices.map(async (index) => {
        const item = this.items[index];
        const previous = this.replacementUrls[index];
        let text: string;
        try {
          text = await this.archive.getText(item.resolvedPath);
        } catch (error) {
          if (error instanceof Error && error.name === "AbortError") throw error;
          return;
        }
        const rewritten = this.substitute(text, item.resolvedPath);
        const next = this.archive.createCssUrl(rewritten);
        this.replacementUrls[index] = next;
        if (previous && previous !== next) {
          this.archive.revokeUrl(previous);
        }
      })
    );
  }

  destroy(): void {
    for (let i = 0; i < this.replacementUrls.length; i += 1) {
      const url = this.replacementUrls[i];
      if (url) {
        this.archive.revokeUrl(url);
        this.replacementUrls[i] = undefined;
      }
    }
  }
}
