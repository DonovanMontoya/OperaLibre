/** EPUB Book, Spine, and Section model. */

import { EpubResources, ZipEpubArchive, type EpubArchive } from "./archive.ts";
import { cfiFromElement, cfiSpineIndex, isCfiString, rangeFromCfi } from "./cfi.ts";
import {
  parseContainerXml,
  parseNavDocument,
  parseNcxDocument,
  parseOpfPackage,
  relativePosix,
  resolvePosix,
  type EpubNavItem,
  type EpubPackaging,
  type SpineItemDescriptor
} from "./package.ts";
import { EpubRendition, type RenditionOptions } from "./rendition.ts";

export type SpineContentHook = (document: Document, section: EpubSection) => void | Promise<void>;

export class HookList<T extends (...args: never[]) => unknown> {
  private readonly callbacks: T[] = [];

  register(fn: T): void {
    this.callbacks.push(fn);
  }

  async trigger(...args: Parameters<T>): Promise<void> {
    for (const fn of this.callbacks) {
      await fn(...args);
    }
  }
}

export class EpubSection {
  readonly index: number;
  readonly idref: string;
  readonly href: string;
  readonly url: string;
  readonly cfiBase: string;
  readonly mediaType: string;
  document?: Document;
  readonly linear: boolean;
  readonly fixedLayout: boolean;
  readonly rtl: boolean;
  private readonly book: EpubBook;

  constructor(descriptor: SpineItemDescriptor, book: EpubBook) {
    this.index = descriptor.index;
    this.linear = descriptor.linear;
    this.fixedLayout = descriptor.fixedLayout;
    this.rtl = descriptor.rtl;
    this.idref = descriptor.idref;
    this.href = descriptor.href;
    this.url = descriptor.url;
    this.cfiBase = descriptor.cfiBase;
    this.mediaType = descriptor.mediaType;
    this.book = book;
  }

  async load(loader?: (path: string) => Promise<Document>): Promise<Document> {
    const loadFn = loader ?? ((path: string) => this.book.load(path));
    const doc = await loadFn(this.url);
    this.document = doc;
    return doc;
  }

  async render(loader?: (path: string) => Promise<Document>): Promise<string> {
    let html: string;
    if (loader) {
      const doc = await loader(this.url);
      this.document = doc;
      await this.book.spine.hooks.content.trigger(doc, this);
      html = new XMLSerializer().serializeToString(doc);
    } else {
      html = await this.book.readSectionHtml(this);
    }
    // If fetching the chapter itself triggered offline cache recovery, refresh
    // asset URLs to local blob URLs before substituting into the chapter HTML.
    await this.book.ensureResourcesFresh();
    const output = await this.book.resources.substitute(html, this.url);
    return this.book.filterMarkup(output);
  }

  cfiFromElement(element: Element): string {
    return cfiFromElement(element, this.cfiBase);
  }

  unload(): void {
    this.document = undefined;
  }
}

export class EpubSpine {
  readonly items: EpubSection[] = [];
  readonly hooks = {
    content: new HookList<SpineContentHook>()
  };
  private readonly byHref = new Map<string, EpubSection>();
  private readonly byUrl = new Map<string, EpubSection>();
  private readonly byIdref = new Map<string, EpubSection>();

  load(descriptors: SpineItemDescriptor[], book: EpubBook): void {
    this.items.length = 0;
    this.byHref.clear();
    this.byUrl.clear();
    this.byIdref.clear();
    for (const desc of descriptors) {
      const section = new EpubSection(desc, book);
      this.items.push(section);
      this.byHref.set(desc.href, section);
      this.byHref.set(decodeSafe(desc.href), section);
      this.byUrl.set(desc.url, section);
      this.byUrl.set(desc.url.replace(/^\/+/, ""), section);
      this.byIdref.set(desc.idref, section);
    }
  }

  adjacent(index: number, direction: 1 | -1): EpubSection | null {
    for (let i = index + direction; i >= 0 && i < this.items.length; i += direction) {
      if (this.items[i].linear) return this.items[i];
    }
    return null;
  }

  get(target?: string | number): EpubSection | null {
    if (target === undefined || target === null) {
      return this.adjacent(-1, 1) ?? this.items[0] ?? null;
    }
    if (typeof target === "number") {
      return this.items[target] ?? null;
    }
    if (isCfiString(target)) {
      const idx = cfiSpineIndex(target);
      return idx !== null ? (this.items[idx] ?? null) : null;
    }
    const [withoutHash] = target.split("#");
    const decoded = decodeSafe(withoutHash);
    const stripped = withoutHash.replace(/^\/+/, "");
    const decodedStripped = decoded.replace(/^\/+/, "");
    return (
      this.byHref.get(withoutHash) ??
      this.byHref.get(decoded) ??
      this.byUrl.get(withoutHash) ??
      this.byUrl.get(stripped) ??
      this.byUrl.get(decodedStripped) ??
      this.byIdref.get(withoutHash) ??
      this.items.find((s) => s.href.endsWith(`/${decodedStripped}`) || s.url.endsWith(`/${decodedStripped}`)) ??
      null
    );
  }

  each(callback: (section: EpubSection) => void): void {
    for (const section of this.items) {
      callback(section);
    }
  }
}

function decodeSafe(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

function parseMarkupDocument(text: string, path: string): Document {
  const ext = path.split(".").pop()?.toLowerCase() ?? "";
  if (ext === "html" || ext === "htm") {
    return new DOMParser().parseFromString(text, "text/html");
  }
  const xmlDoc = new DOMParser().parseFromString(text, "application/xhtml+xml");
  if (xmlDoc.getElementsByTagName("parsererror").length > 0) {
    return new DOMParser().parseFromString(text, "text/html");
  }
  return xmlDoc;
}

export interface EpubNavigation {
  toc: EpubNavItem[];
}

export class EpubBook {
  readonly spine = new EpubSpine();
  filterMarkup = (html: string): string => html;
  navigationPath = "";
  packaging: EpubPackaging = {
    opfPath: "",
    baseDir: "",
    navPath: "",
    ncxPath: "",
    manifest: {},
    spine: [],
    title: ""
  };
  resources: EpubResources;
  readonly opened: Promise<EpubBook>;
  readonly loaded: {
    navigation: Promise<EpubNavigation>;
  };
  readonly path: {
    relative: (target: string) => string;
  };
  private readonly archive: EpubArchive;
  private resourcesPrepared = false;
  private refreshedForFallback = false;
  private refreshingPromise: Promise<void> | null = null;
  private destroyed = false;
  private resolveNav!: (nav: EpubNavigation) => void;
  private rejectNav!: (error: unknown) => void;

  constructor(source: ArrayBuffer | EpubArchive) {
    this.archive = source instanceof ArrayBuffer ? new ZipEpubArchive(source) : source;
    this.resources = new EpubResources({}, this.archive);
    this.path = {
      relative: (target: string) => relativePosix(this.packaging.baseDir, target)
    };
    this.loaded = {
      navigation: new Promise<EpubNavigation>((resolve, reject) => {
        this.resolveNav = resolve;
        this.rejectNav = reject;
      })
    };
    // Avoid unhandled rejection if caller doesn't await loaded.navigation directly.
    this.loaded.navigation.catch(() => undefined);

    this.opened = this.initialize();
  }

  private async initialize(): Promise<EpubBook> {
    try {
      const containerXml = await this.archive.getText("/META-INF/container.xml");
      const opfPath = parseContainerXml(containerXml);
      const opfXml = await this.archive.getText(opfPath);
      if (this.destroyed) throw new DOMException("Book closed", "AbortError");
      this.packaging = parseOpfPackage(opfXml, opfPath);
      this.spine.load(this.packaging.spine, this);
      this.resources = new EpubResources(this.packaging.manifest, this.archive);

      // Load navigation concurrently with resource URL preparation.
      void this.loadNavigation().then(this.resolveNav, this.rejectNav);
      await this.resources.prepare();
      this.resourcesPrepared = true;
      await this.ensureResourcesFresh();

      if (this.destroyed) throw new DOMException("Book closed", "AbortError");
      return this;
    } catch (error) {
      this.destroy();
      this.rejectNav(error);
      throw error;
    }
  }

  private async loadNavigation(): Promise<EpubNavigation> {
    if (this.packaging.navPath) {
      try {
        const xml = await this.archive.getText(this.resolve(this.packaging.navPath));
        const toc = parseNavDocument(xml);
        if (toc.length > 0) {
          this.navigationPath = this.packaging.navPath;
          return { toc };
        }
      } catch (error) {
        if (error instanceof Error && error.name === "AbortError") throw error;
      }
    }
    if (this.packaging.ncxPath) {
      try {
        const xml = await this.archive.getText(this.resolve(this.packaging.ncxPath));
        this.navigationPath = this.packaging.ncxPath;
        return { toc: parseNcxDocument(xml) };
      } catch (error) {
        if (error instanceof Error && error.name === "AbortError") throw error;
      }
    }
    return { toc: [] };
  }

  /** Resolves a package-relative href to an archive-root-relative path (leading `/`). */
  resolve(href: string): string {
    return resolvePosix(this.packaging.baseDir, href);
  }

  /** Fetches and parses an archive XML/XHTML/HTML document WITHOUT modifying section caches. */
  async load(path: string): Promise<Document> {
    const resolved = path.startsWith("/") ? path : this.resolve(path);
    const section = this.spine.get(resolved);
    const text = section ? await this.readSectionHtml(section) : await this.archive.getText(resolved);
    return parseMarkupDocument(text, resolved);
  }

  /** Wrap bitmap pages so they follow the usual asset substitution and content policy. */
  async readSectionHtml(section: EpubSection): Promise<string> {
    if (section.mediaType.startsWith("image/") && section.mediaType !== "image/svg+xml") {
      const src = section.url.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
      return `<html xmlns="http://www.w3.org/1999/xhtml"><head/><body><img src="${src}" alt=""/></body></html>`;
    }
    return this.archive.getText(section.url);
  }

  /** Refreshes resource URLs if a streaming archive fell back to a cached offline copy. */
  async ensureResourcesFresh(): Promise<void> {
    if (!this.resourcesPrepared || this.refreshedForFallback) return;
    if (!this.archive.hasFallback?.()) return;
    this.refreshingPromise ??= (async () => {
      await this.resources.prepare();
      this.refreshedForFallback = true;
    })().finally(() => {
      this.refreshingPromise = null;
    });
    await this.refreshingPromise;
  }

  /** Triggers offline asset recovery when a lazy image/font fails in streaming mode. */
  async recoverAssets(): Promise<boolean> {
    if (!this.archive.recoverAssets) return false;
    const recovered = await this.archive.recoverAssets();
    if (!recovered) return false;
    await this.ensureResourcesFresh();
    return true;
  }

  section(target?: string | number): EpubSection | null {
    return this.spine.get(target);
  }

  async getRange(cfi: string): Promise<Range> {
    const section = this.spine.get(cfi);
    if (!section) {
      throw new Error(`No spine section found for CFI: ${cfi}`);
    }
    const doc = section.document ?? await this.load(section.url);
    const range = rangeFromCfi(cfi, doc);
    if (!range) {
      throw new Error(`Could not resolve CFI range: ${cfi}`);
    }
    return range;
  }

  renderTo(element: HTMLElement, options: RenditionOptions = {}): EpubRendition {
    return new EpubRendition(this, element, options);
  }

  destroy(): void {
    if (this.destroyed) return;
    this.destroyed = true;
    this.spine.each((section) => section.unload());
    this.resources.destroy();
    this.archive.destroy();
  }
}
