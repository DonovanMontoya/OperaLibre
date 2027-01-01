/** Lean single-iframe paginated EPUB rendition engine.
 * Owns CSS multi-column layout, 1-page/2-page spread switching, CSS-variable themes,
 * font scaling, CFI location reporting, sequential task queue, and SVG highlight overlays. */

import type { EpubBook, EpubSection } from "./book.ts";
import { rangeTextRects } from "./rangeText.ts";
import { cfiFromElement, cfiFromRange, isCfiString, rangeFromCfi } from "./cfi.ts";

export interface RenditionOptions {
  spread?: "none" | "always";
}

export interface DisplayedLocation {
  index: number;
  href: string;
  cfi: string;
  displayed: {
    page: number;
    total: number;
  };
  percentage: number;
}

export interface EpubLocation {
  start: DisplayedLocation;
  end: DisplayedLocation;
  atStart: boolean;
  atEnd: boolean;
}

export interface EpubContents {
  document: Document;
  window: Window;
  cfiBase: string;
  cfiFromRange(range: Range): string;
  range(cfi: string): Range;
}

export interface AnnotationEntry {
  cfiRange: string;
  type: string;
  className: string;
  styles: Record<string, string>;
}

export type ThemeRuleMap = Record<string, Record<string, string>>;

type EventHandler = (...args: never[]) => void;

/** Sequential async queue matching epub.js's `rendition.q` contract. */
export class EpubQueue {
  private tasks: Array<{
    fn: () => unknown;
    resolve: (value: unknown) => void;
    reject: (reason?: unknown) => void;
  }> = [];
  running: boolean | Promise<unknown> = false;

  length(): number {
    return this.tasks.length;
  }

  enqueue<T>(fn: () => T | Promise<T>): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      this.tasks.push({
        fn,
        resolve: resolve as (value: unknown) => void,
        reject
      });
      if (!this.running) {
        void this.dequeue();
      }
    });
  }

  dequeue(): Promise<void> {
    const next = this.tasks.shift();
    if (!next) {
      this.running = false;
      return Promise.resolve();
    }
    const run = Promise.resolve()
      .then(() => next.fn())
      .then(
        (result) => next.resolve(result),
        (error) => next.reject(error)
      )
      .then(() => {
        if (this.tasks.length > 0) {
          return this.dequeue();
        }
        this.running = false;
      });
    this.running = run;
    return run;
  }

  clear(): void {
    this.tasks = [];
    this.running = false;
  }
}

export class EpubThemes {
  private readonly registered = new Map<string, ThemeRuleMap>();
  private selected: string | null = null;
  private readonly overrides = new Map<string, string>();
  private currentFontSize = "100%";
  private readonly onUpdate: () => void;

  constructor(onUpdate: () => void) {
    this.onUpdate = onUpdate;
  }

  register(name: string, rules: ThemeRuleMap): void {
    this.registered.set(name, rules);
    if (this.selected === name) {
      this.onUpdate();
    }
  }

  select(name: string): void {
    this.selected = name;
    this.onUpdate();
  }

  override(name: string, value: string): void {
    this.overrides.set(name, value);
    this.onUpdate();
  }

  fontSize(size: string): void {
    this.currentFontSize = size;
    this.onUpdate();
  }

  applyToDocument(doc: Document): void {
    const root = doc.documentElement;
    if (!root) return;
    for (const [prop, value] of this.overrides) {
      root.style.setProperty(prop, value);
    }
    if (doc.body) {
      doc.body.style.fontSize = this.currentFontSize;
    }

    let styleEl = doc.getElementById("__operalibre-theme-style") as HTMLStyleElement | null;
    if (!styleEl) {
      styleEl = doc.createElement("style");
      styleEl.id = "__operalibre-theme-style";
      (doc.head ?? root).appendChild(styleEl);
    }
    const rules = this.selected ? this.registered.get(this.selected) : undefined;
    if (!rules) {
      styleEl.textContent = "";
      return;
    }
    const cssParts: string[] = [];
    for (const [selector, decls] of Object.entries(rules)) {
      const body = Object.entries(decls)
        .map(([prop, val]) => `${prop}: ${val};`)
        .join(" ");
      cssParts.push(`${selector} { ${body} }`);
    }
    styleEl.textContent = cssParts.join("\n");
  }
}

export class EpubAnnotations {
  readonly _annotations: Record<string, AnnotationEntry> = {};
  private readonly onRedraw: () => void;

  constructor(onRedraw: () => void) {
    this.onRedraw = onRedraw;
  }

  private key(cfiRange: string, type: string): string {
    return encodeURI(cfiRange + type);
  }

  highlight(
    cfiRange: string,
    className: string,
    styles: Record<string, string> = {},
    // Marks of different types can cover the very same words.
    type = "highlight"
  ): AnnotationEntry {
    const entry: AnnotationEntry = { cfiRange, type, className, styles };
    this._annotations[this.key(cfiRange, type)] = entry;
    this.onRedraw();
    return entry;
  }

  remove(cfiRange: string, type = "highlight"): void {
    const k = this.key(cfiRange, type);
    if (k in this._annotations) {
      delete this._annotations[k];
      this.onRedraw();
    }
  }
}

interface LayoutMetrics {
  stageWidth: number;
  stageHeight: number;
  columnWidth: number;
  columnGap: number;
  stride: number;
  colsPerPage: number;
  totalPages: number;
}

export interface RenditionManagerView {
  container: HTMLElement;
  layout: { name: "reflowable" | "pre-paginated" };
  display(section: EpubSection, target?: string): Promise<void>;
  updateLayout(): void;
}

export class EpubRendition {
  readonly book: EpubBook;
  readonly settings: { spread: "none" | "always" };
  readonly q = new EpubQueue();
  readonly themes: EpubThemes;
  readonly annotations: EpubAnnotations;
  readonly hooks = {
    content: {
      callbacks: [] as Array<(contents: EpubContents) => void | Promise<void>>,
      register(fn: (contents: EpubContents) => void | Promise<void>) {
        this.callbacks.push(fn);
      }
    }
  };
  manager: RenditionManagerView;
  location: EpubLocation | null = null;

  private readonly host: HTMLElement;
  private readonly container: HTMLDivElement;
  private readonly viewWrap: HTMLDivElement;
  private iframe: HTMLIFrameElement | null = null;
  private svgLayer: SVGSVGElement | null = null;
  private currentSection: EpubSection | null = null;
  private currentContents: EpubContents | null = null;
  private currentPageIndex = 0;
  private reversePages = false;
  private metrics: LayoutMetrics = {
    stageWidth: 0,
    stageHeight: 0,
    columnWidth: 0,
    columnGap: 0,
    stride: 0,
    colsPerPage: 1,
    totalPages: 1
  };
  private readonly listeners = new Map<string, Set<EventHandler>>();
  private destroyed = false;
  private displaySeq = 0;
  private cancelFrameLoad: (() => void) | null = null;
  private pendingRelocateFrame: number | null = null;
  private annotationsScheduled = false;
  private drawnAnnotations = new Map<AnnotationEntry, SVGGElement>();
  private supersedeDisplay: (() => void) | null = null;

  constructor(book: EpubBook, host: HTMLElement, options: RenditionOptions = {}) {
    this.book = book;
    this.host = host;
    this.settings = {
      spread: options.spread ?? "none"
    };

    this.container = document.createElement("div");
    this.container.className = "epub-container";
    this.container.style.position = "relative";
    this.container.style.width = "100%";
    this.container.style.height = "100%";
    this.container.style.overflow = "hidden";

    this.viewWrap = document.createElement("div");
    this.viewWrap.className = "epub-view";
    this.viewWrap.style.position = "relative";
    this.viewWrap.style.height = "100%";
    this.viewWrap.style.width = "100%";
    this.container.appendChild(this.viewWrap);
    this.host.appendChild(this.container);

    this.themes = new EpubThemes(() => {
      if (this.currentContents?.document && this.manager.layout.name === "reflowable") {
        this.themes.applyToDocument(this.currentContents.document);
        this.redrawAnnotations();
      }
    });
    this.annotations = new EpubAnnotations(() => this.scheduleAnnotations());

    this.manager = {
      container: this.container,
      layout: { name: "reflowable" },
      display: (section: EpubSection, target?: string) => this.renderSection(section, target),
      updateLayout: () => this.updateLayoutDimensions()
    };
  }

  on(event: "relocated", handler: (location: EpubLocation) => void): void;
  on(event: "rendered", handler: (section: EpubSection) => void): void;
  on(event: "resized", handler: (size: { width: number; height: number }) => void): void;
  on(event: string, handler: EventHandler): void;
  on(event: string, handler: EventHandler): void {
    let set = this.listeners.get(event);
    if (!set) {
      set = new Set();
      this.listeners.set(event, set);
    }
    set.add(handler);
  }

  once(event: string, handler: EventHandler): void {
    const wrapped = ((...args: never[]) => {
      this.off(event, wrapped);
      handler(...args);
    }) as EventHandler;
    this.on(event, wrapped);
  }

  off(event: string, handler: EventHandler): void {
    this.listeners.get(event)?.delete(handler);
  }

  private emit(event: string, ...args: unknown[]): void {
    const handlers = this.listeners.get(event);
    if (!handlers) return;
    for (const handler of [...handlers]) {
      (handler as (...a: unknown[]) => void)(...args);
    }
  }

  getContents(): EpubContents[] {
    return this.currentContents ? [this.currentContents] : [];
  }

  currentLocation(): EpubLocation | undefined {
    return this.computeLocation() ?? this.location ?? undefined;
  }

  spread(mode: "none" | "always", _min?: number): void {
    this.settings.spread = mode;
    this.updateLayoutDimensions();
  }

  clear(): void {
    this.displaySeq += 1;
    this.releaseFrame();
  }

  private releaseFrame(): void {
    this.cancelFrameLoad?.();
    this.cancelFrameLoad = null;
    if (this.pendingRelocateFrame !== null) {
      cancelAnimationFrame(this.pendingRelocateFrame);
      this.pendingRelocateFrame = null;
    }
    this.currentSection = null;
    this.currentContents = null;
    if (this.iframe) {
      this.iframe.remove();
      this.iframe = null;
    }
    if (this.svgLayer) {
      this.svgLayer.remove();
      this.svgLayer = null;
    }
  }

  resize(width: number, height: number, epubcfi?: string): void {
    if (this.destroyed) return;
    const w = Math.max(1, Math.floor(width));
    const h = Math.max(1, Math.floor(height));
    const changed = w !== this.metrics.stageWidth || h !== this.metrics.stageHeight
      || (this.iframe !== null && this.iframe.offsetHeight !== h);
    this.container.style.width = `${w}px`;
    this.container.style.height = `${h}px`;
    if (!changed) {
      return;
    }
    this.applyPaginationLayout(w, h);
    this.emit("resized", { width: w, height: h });
    if (this.currentSection && this.currentContents) {
      if (epubcfi) {
        this.jumpToTargetInCurrentDoc(epubcfi);
      } else {
        this.setPageIndex(Math.min(this.currentPageIndex, this.metrics.totalPages - 1));
      }
      this.redrawAnnotations();
      this.scheduleReportLocation();
    }
  }

  private updateLayoutDimensions(): void {
    const rect = this.host.getBoundingClientRect();
    const w = Math.floor(rect.width);
    const h = Math.floor(rect.height);
    if (w > 0 && h > 0) {
      this.metrics = { ...this.metrics, stageWidth: w, stageHeight: h };
    }
  }

  display(target?: string | number): Promise<void> {
    // Allow a newer display() to take over the queue if an earlier manager.display
    // is still waiting on slow assets, matching epub.js's displaying cancellation.
    this.supersedeDisplay?.();
    this.supersedeDisplay = null;
    return this.q.enqueue(() => this.performDisplay(target));
  }

  private async performDisplay(target?: string | number): Promise<void> {
    if (this.destroyed) return;
    await this.book.opened;
    if (this.destroyed) return;

    let section: EpubSection | null = null;
    let localTarget: string | undefined;

    if (target === undefined) {
      section = this.book.spine.get();
    } else if (typeof target === "number") {
      section = this.book.spine.get(target);
    } else if (isCfiString(target)) {
      section = this.book.spine.get(target);
      localTarget = target;
    } else {
      section = this.book.spine.get(target);
      const hashIdx = target.indexOf("#");
      if (hashIdx >= 0) {
        localTarget = target.slice(hashIdx);
      }
    }

    if (!section) {
      throw new Error(`EPUB target not found: ${String(target)}`);
    }

    let release: (() => void) | null = null;
    const superseded = new Promise<void>((resolve) => {
      release = resolve;
    });
    this.supersedeDisplay = release;
    const displayPromise = this.manager.display(section, localTarget);
    // Keep any later rejection from becoming unhandled if superseded.
    displayPromise.catch(() => undefined);
    try {
      await Promise.race([displayPromise, superseded]);
    } finally {
      if (this.supersedeDisplay === release) {
        this.supersedeDisplay = null;
      }
    }
  }

  private async renderSection(section: EpubSection, target?: string): Promise<void> {
    if (this.destroyed) return;
    const seq = ++this.displaySeq;

    const stageRect = this.host.getBoundingClientRect();
    const stageWidth = Math.max(1, Math.floor(stageRect.width || this.host.clientWidth || 600));
    const stageHeight = Math.max(1, Math.floor(stageRect.height || this.host.clientHeight || 800));
    this.container.style.width = `${stageWidth}px`;
    this.container.style.height = `${stageHeight}px`;

    const sameSection = this.currentSection?.index === section.index
      && this.iframe !== null
      && this.currentContents !== null
      && this.iframe.offsetHeight === stageHeight
      && this.metrics.stageWidth === stageWidth;

    if (!sameSection) {
      const html = await section.render();
      if (this.destroyed || seq !== this.displaySeq) return;

      await this.mountIframe(section, html, stageWidth, stageHeight);
      if (this.destroyed || seq !== this.displaySeq) return;

      this.currentSection = section;
      if (this.currentContents) {
        for (const hook of this.hooks.content.callbacks) {
          await hook(this.currentContents);
        }
        if (this.destroyed || seq !== this.displaySeq) return;
      }
      this.emit("rendered", section);
    }

    if (target) {
      this.jumpToTargetInCurrentDoc(target);
    } else {
      this.setPageIndex(0);
    }

    this.redrawAnnotations();
    this.scheduleReportLocation();
  }

  private async mountIframe(section: EpubSection, html: string, stageWidth: number, stageHeight: number): Promise<void> {
    this.releaseFrame();

    const iframe = document.createElement("iframe");
    iframe.style.border = "none";
    iframe.style.display = "block";
    iframe.style.width = `${stageWidth}px`;
    iframe.style.height = `${stageHeight}px`;
    iframe.setAttribute("scrolling", "no");
    iframe.setAttribute("sandbox", "allow-same-origin");
    iframe.setAttribute("title", section.href);

    const loaded = new Promise<void>((resolve) => {
      this.cancelFrameLoad = resolve;
      iframe.addEventListener("load", () => resolve(), { once: true });
    });

    // Track the frame before insertion. A newer display can supersede this
    // one while WebKit is still loading srcdoc, and removal may cancel load.
    this.iframe = iframe;
    iframe.srcdoc = html;
    this.viewWrap.appendChild(iframe);
    await loaded;

    if (this.destroyed || this.iframe !== iframe) return;
    this.cancelFrameLoad = null;
    const loadedDoc = iframe.contentDocument;
    const loadedWin = iframe.contentWindow;
    if (!loadedDoc || !loadedWin) {
      throw new Error("EPUB iframe document lost after load");
    }

    // Prevent internal anchor navigation from escaping the reader iframe.
    loadedDoc.addEventListener("click", (event) => {
      const anchor = (event.target as Element | null)?.closest?.("a, area");
      if (!anchor) return;
      event.preventDefault();
      this.followLink(anchor);
    });

    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.style.position = "absolute";
    svg.style.top = "0";
    svg.style.left = "0";
    svg.style.pointerEvents = "none";
    svg.style.overflow = "visible";
    this.viewWrap.appendChild(svg);
    this.svgLayer = svg;

    this.currentContents = {
      document: loadedDoc,
      window: loadedWin,
      cfiBase: section.cfiBase,
      cfiFromRange: (range: Range) => cfiFromRange(range, section.cfiBase),
      range: (cfi: string) => {
        const r = rangeFromCfi(cfi, loadedDoc);
        if (!r) throw new Error(`Could not resolve CFI: ${cfi}`);
        return r;
      }
    };

    this.manager.layout.name = section.fixedLayout ? "pre-paginated" : "reflowable";
    if (!section.fixedLayout) {
      this.themes.applyToDocument(loadedDoc);
      const root = loadedDoc.documentElement;
      const style = loadedWin.getComputedStyle(root);
      const bodyStyle = loadedWin.getComputedStyle(loadedDoc.body);
      // Column progression belongs to the root, even when only body declares direction.
      const vertical = style.writingMode.startsWith("vertical");
      if (!vertical && !root.hasAttribute("dir") && (section.rtl || bodyStyle.direction === "rtl")) {
        root.dir = "rtl";
      }
      this.reversePages = vertical ? style.writingMode === "vertical-rl" : style.direction === "rtl";
    } else {
      this.reversePages = false;
    }
    this.applyPaginationLayout(stageWidth, stageHeight);

    // Wait briefly for synchronous fonts/images already in cache to settle dimensions.
    if (loadedDoc.fonts?.status === "loading") {
      await Promise.race([
        loadedDoc.fonts.ready.catch(() => undefined),
        new Promise((resolve) => setTimeout(resolve, 60))
      ]);
      if (!this.destroyed && this.iframe === iframe) {
        this.applyPaginationLayout(stageWidth, stageHeight);
      }
    }
  }

  private applyPaginationLayout(stageWidth: number, stageHeight: number): void {
    if (!this.iframe || !this.currentContents) return;
    const doc = this.currentContents.document;
    const html = doc.documentElement;
    const body = doc.body;
    if (!html || !body) return;

    const fixed = this.manager.layout.name === "pre-paginated";
    const vertical = this.currentContents.window.getComputedStyle(html).writingMode.startsWith("vertical");
    const spread = !fixed && !vertical && this.settings.spread === "always";
    const colsPerPage = spread ? 2 : 1;
    // Pick gap parity so (stageWidth - gap) is evenly divisible by 2 in spread mode.
    const columnGap = spread ? (stageWidth % 2 === 0 ? 32 : 31) : 0;
    const columnWidth = spread ? Math.max(1, (stageWidth - columnGap) / 2) : stageWidth;
    // Vertical lines flow continuously across the viewport. Overlap by one
    // line so a glyph cut at a page edge is fully visible on the next turn.
    const overlap = vertical && !fixed ? Math.min(Math.floor(stageWidth / 3),
      Math.ceil(parseFloat(this.currentContents.window.getComputedStyle(body).lineHeight) || 32)) : 0;
    const stride = stageWidth + columnGap - overlap;

    let layoutStyle = doc.getElementById("__operalibre-layout-style") as HTMLStyleElement | null;
    if (!layoutStyle) {
      layoutStyle = doc.createElement("style");
      layoutStyle.id = "__operalibre-layout-style";
      (doc.head ?? html).appendChild(layoutStyle);
    }
    layoutStyle.textContent = fixed ? fixedPageStyles(doc, stageWidth, stageHeight) : `
      html {
        height: ${stageHeight}px !important;
        margin: 0 !important;
        padding: 0 !important;
        box-sizing: border-box !important;
        column-width: ${vertical ? "auto" : columnWidth + "px"} !important;
        column-gap: ${columnGap}px !important;
        column-fill: auto !important;
        overflow: hidden !important;
      }
      body {
        margin: 0 !important;
        box-sizing: border-box !important;
        min-height: ${stageHeight}px !important;
        ${vertical ? `height: ${stageHeight}px !important; padding: 0 ${stageWidth * 0.05}px !important;` : ""}
      }
      img, svg {
        max-height: ${Math.max(40, stageHeight - 16)}px !important;
        break-inside: avoid;
      }
    `;

    // Measure multi-column horizontal extent at one viewport width first.
    this.iframe.style.width = `${stageWidth}px`;
    this.iframe.style.height = `${stageHeight}px`;
    const scrollWidth = fixed ? stageWidth : Math.max(stageWidth, html.scrollWidth, body.scrollWidth);
    const totalPages = Math.max(1, Math.ceil((scrollWidth - stageWidth - 1) / stride) + 1);
    // Set iframe width so `(iframeWidth + columnGap) / (columnWidth + columnGap)`
    // is an exact integer (`totalPages * colsPerPage`), preventing column stretching.
    const iframeWidth = (totalPages - 1) * stride + stageWidth;
    this.iframe.style.width = `${iframeWidth}px`;
    this.iframe.style.height = `${stageHeight}px`;
    this.viewWrap.style.width = `${iframeWidth}px`;
    this.viewWrap.style.height = `${stageHeight}px`;
    if (this.svgLayer) {
      this.svgLayer.setAttribute("width", String(iframeWidth));
      this.svgLayer.setAttribute("height", String(stageHeight));
    }

    this.metrics = {
      stageWidth,
      stageHeight,
      columnWidth,
      columnGap,
      stride,
      colsPerPage,
      totalPages
    };
  }

  // Geometry uses physical left-to-right coordinates. Navigation and progress
  // use reading order. The same reflection converts in either direction.
  private reflectPage(index: number): number {
    return this.reversePages ? this.metrics.totalPages - 1 - index : index;
  }

  private setPageIndex(pageIndex: number): void {
    const clamped = Math.max(0, Math.min(pageIndex, this.metrics.totalPages - 1));
    this.currentPageIndex = clamped;
    this.container.scrollLeft = this.reflectPage(clamped) * this.metrics.stride;
  }

  private jumpToTargetInCurrentDoc(target: string): void {
    const contents = this.currentContents;
    if (!contents) return;
    const doc = contents.document;
    let rect: DOMRect | null = null;

    if (isCfiString(target)) {
      const range = rangeFromCfi(target, doc);
      if (range) {
        // A collapsed caret can resolve to the preceding line at a wrap,
        // or have no rectangle at all in WebKit. Measure the saved character.
        if (range.collapsed && range.startContainer.nodeType === 3
          && range.startOffset < (range.startContainer as Text).length) {
          range.setEnd(range.startContainer, range.startOffset + 1);
        }
        rect = firstNonEmptyRect(range);
        if (!rect && range.startContainer.nodeType === 1) {
          rect = (range.startContainer as Element).getBoundingClientRect();
        }
      }
    } else if (target.startsWith("#")) {
      const id = decodeURIComponent(target.slice(1));
      const el = doc.getElementById(id);
      if (el) {
        rect = el.getBoundingClientRect();
      }
    }

    if (!rect || !Number.isFinite(rect.left)) {
      this.setPageIndex(0);
      return;
    }
    const pageIndex = Math.floor((rect.left + 1) / this.metrics.stride);
    this.setPageIndex(this.reflectPage(pageIndex));
  }

  next(): Promise<void> {
    return this.q.enqueue(async () => {
      if (this.destroyed || !this.currentSection) return;
      if (this.currentPageIndex + 1 < this.metrics.totalPages) {
        this.setPageIndex(this.currentPageIndex + 1);
        this.redrawAnnotations();
        this.scheduleReportLocation();
        return;
      }
      const nextSection = this.book.spine.adjacent(this.currentSection.index, 1);
      if (!nextSection) return;
      await this.manager.display(nextSection);
    });
  }

  prev(): Promise<void> {
    return this.q.enqueue(async () => {
      if (this.destroyed || !this.currentSection) return;
      if (this.currentPageIndex > 0) {
        this.setPageIndex(this.currentPageIndex - 1);
        this.redrawAnnotations();
        this.scheduleReportLocation();
        return;
      }
      const prevSection = this.book.spine.adjacent(this.currentSection.index, -1);
      if (!prevSection) return;
      await this.manager.display(prevSection);
      this.setPageIndex(this.metrics.totalPages - 1);
      this.redrawAnnotations();
      this.scheduleReportLocation();
    });
  }

  private scheduleReportLocation(): void {
    if (this.pendingRelocateFrame !== null) {
      cancelAnimationFrame(this.pendingRelocateFrame);
    }
    this.pendingRelocateFrame = requestAnimationFrame(() => {
      this.pendingRelocateFrame = null;
      if (!this.destroyed) {
        void this.reportLocation();
      }
    });
  }

  reportLocation(): Promise<void> {
    if (this.destroyed) return Promise.resolve();
    const loc = this.computeLocation();
    if (loc) {
      this.location = loc;
      this.emit("relocated", loc);
    }
    return Promise.resolve();
  }

  private computeLocation(): EpubLocation | null {
    const section = this.currentSection;
    const contents = this.currentContents;
    if (!section || !contents || !contents.document.body) return null;

    const doc = contents.document;
    const { stride, stageWidth, totalPages } = this.metrics;
    const viewLeft = this.reflectPage(this.currentPageIndex) * stride;
    // Assign overlapping lines to only one page so a saved CFI reopens there.
    const viewRight = viewLeft + (this.reflectPage(this.currentPageIndex) === totalPages - 1
      ? stageWidth : Math.min(stride, stageWidth));

    const { startCfi, endCfi } = computeVisibleCfiBounds(doc, section.cfiBase, viewLeft, viewRight, this.reversePages);
    const spineLen = Math.max(1, this.book.spine.items.length);
    const sectionFraction = (this.currentPageIndex + 1) / Math.max(1, totalPages);
    const percentage = Math.min(1, Math.max(0, (section.index + sectionFraction - 1 / Math.max(1, totalPages)) / spineLen));

    const displayed = {
      page: this.currentPageIndex + 1,
      total: totalPages
    };

    const start: DisplayedLocation = {
      index: section.index,
      href: section.href,
      cfi: startCfi,
      displayed,
      percentage
    };
    const end: DisplayedLocation = {
      index: section.index,
      href: section.href,
      cfi: endCfi,
      displayed,
      percentage
    };

    return {
      start,
      end,
      atStart: this.currentPageIndex === 0 && !this.book.spine.adjacent(section.index, -1),
      atEnd: this.currentPageIndex >= totalPages - 1 && !this.book.spine.adjacent(section.index, 1)
    };
  }

  /** Go where a link in the chapter points. False when that is not in the book. */
  followLink(link: Element): boolean {
    const section = this.currentSection;
    const href = (link.getAttribute("href") ?? link.getAttribute("xlink:href"))?.trim();
    if (!section || !href || /^(?:[a-z][a-z0-9+.-]*:|[/\\]{2})/i.test(href)) return false;
    if (href.startsWith("#")) {
      this.jumpToTargetInCurrentDoc(href);
      this.scheduleReportLocation();
    } else {
      const resolved = this.book.path.relative(
        new URL(href, new URL(section.url, "https://epub.invalid/")).pathname
      );
      const hash = href.includes("#") ? href.slice(href.indexOf("#")) : "";
      void this.display(`${resolved}${hash}`).catch(() => undefined);
    }
    return true;
  }

  /** Marks changed together are drawn once, and the others stay as they were measured. */
  private scheduleAnnotations(): void {
    if (this.annotationsScheduled) return;
    this.annotationsScheduled = true;
    queueMicrotask(() => {
      this.annotationsScheduled = false;
      this.drawAnnotations();
    });
  }

  /** Measure every mark again, after the page or its layout changed. */
  private redrawAnnotations(): void {
    this.drawnAnnotations.clear();
    this.drawAnnotations();
  }

  private drawAnnotations(): void {
    const svg = this.svgLayer;
    const contents = this.currentContents;
    const earlier = this.drawnAnnotations;
    const drawn = this.drawnAnnotations = new Map<AnnotationEntry, SVGGElement>();
    if (!svg) return;
    if (!contents) {
      svg.replaceChildren();
      return;
    }
    const doc = contents.document;
    const prefix = `epubcfi(${contents.cfiBase}!`;

    for (const entry of Object.values(this.annotations._annotations)) {
      if (!entry.cfiRange.startsWith(prefix)) continue;
      const kept = earlier.get(entry);
      if (kept) {
        drawn.set(entry, kept);
        continue;
      }
      let range: Range | null = null;
      try {
        range = rangeFromCfi(entry.cfiRange, doc);
      } catch {
        continue;
      }
      if (!range) continue;

      const rects = rangeTextRects(range);
      if (rects.length === 0) continue;

      const group = document.createElementNS("http://www.w3.org/2000/svg", "g");
      group.setAttribute("class", entry.className);
      for (const [k, v] of Object.entries(entry.styles)) {
        if (k === "mix-blend-mode") {
          group.style.mixBlendMode = v;
        } else {
          group.setAttribute(k, v);
        }
      }

      for (const rect of rects) {
        const el = document.createElementNS("http://www.w3.org/2000/svg", "rect");
        el.setAttribute("x", String(rect.left));
        el.setAttribute("y", String(rect.top));
        el.setAttribute("width", String(rect.width));
        el.setAttribute("height", String(rect.height));
        el.setAttribute("rx", "2");
        group.appendChild(el);
      }
      drawn.set(entry, group);
    }
    svg.replaceChildren(...drawn.values());
  }

  destroy(): void {
    if (this.destroyed) return;
    this.destroyed = true;
    this.q.clear();
    this.clear();
    this.listeners.clear();
    this.container.remove();
  }
}

// Keep publisher coordinates intact, including absolute text over artwork.
// Scale inside the frame so selection and annotation rectangles stay in stage pixels.
function fixedPageStyles(doc: Document, width: number, height: number): string {
  const viewport = doc.querySelector('meta[name="viewport" i]')?.getAttribute("content") ?? "";
  const pageWidth = Number(/\bwidth\s*=\s*([\d.]+)/i.exec(viewport)?.[1]);
  const pageHeight = Number(/\bheight\s*=\s*([\d.]+)/i.exec(viewport)?.[1]);
  const base = `
    html, body { margin: 0 !important; padding: 0 !important; overflow: hidden !important; touch-action: none; }
    html { width: 100%; height: 100%; }
  `;
  if (pageWidth >= 1 && pageHeight >= 1 && pageWidth <= 65536 && pageHeight <= 65536) {
    const scale = Math.min(width / pageWidth, height / pageHeight);
    const x = (width - pageWidth * scale) / 2;
    const y = (height - pageHeight * scale) / 2;
    return base + `
      body {
        width: ${pageWidth}px !important; height: ${pageHeight}px !important;
        transform-origin: top left !important;
        transform: translate(${x}px, ${y}px) scale(${scale}) !important;
      }`;
  }
  return base + `
    body { width: 100%; height: 100%; }
    body > img:only-child, body > svg:only-child {
      display: block; width: 100% !important; height: 100% !important; object-fit: contain;
    }`;
}

function firstNonEmptyRect(range: Range): DOMRect | null {
  for (const r of Array.from(range.getClientRects())) {
    if (r.width > 0 || r.height > 0) return r;
  }
  const bounding = range.getBoundingClientRect();
  return bounding.width > 0 || bounding.height > 0 ? bounding : null;
}

function charRectInNode(doc: Document, node: Text, index: number): DOMRect | null {
  const range = doc.createRange();
  range.setStart(node, index);
  range.setEnd(node, Math.min(index + 1, node.data.length));
  return firstNonEmptyRect(range);
}

function findFirstVisibleOffset(doc: Document, node: Text, viewLeft: number, viewRight: number, reverse: boolean): number | null {
  const len = node.data.length;
  if (len === 0) return null;
  let lo = 0;
  let hi = len - 1;
  let best = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const rect = charRectInNode(doc, node, mid);
    if (!rect) {
      lo = mid + 1;
      continue;
    }
    if (reverse ? rect.left < viewRight - 1 : rect.left >= viewLeft - 1) {
      if (rect.left >= viewLeft - 1 && rect.left < viewRight - 1) {
        best = mid;
      }
      hi = mid - 1;
    } else {
      lo = mid + 1;
    }
  }
  if (best >= 0) return best;
  // Fallback linear scan for tiny whitespace-only prefixes.
  for (let i = 0; i < len; i += 1) {
    if (/\s/.test(node.data[i])) continue;
    const rect = charRectInNode(doc, node, i);
    if (rect && rect.left >= viewLeft - 1 && rect.left < viewRight - 1) return i;
  }
  return null;
}

function findLastVisibleOffset(doc: Document, node: Text, viewLeft: number, viewRight: number, reverse: boolean): number | null {
  const len = node.data.length;
  if (len === 0) return null;
  let lo = 0;
  let hi = len - 1;
  let best = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const rect = charRectInNode(doc, node, mid);
    if (!rect) {
      hi = mid - 1;
      continue;
    }
    if (reverse ? rect.left >= viewLeft - 1 : rect.left < viewRight - 1) {
      if (rect.left >= viewLeft - 1 && rect.left < viewRight - 1) {
        best = mid;
      }
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  if (best >= 0) return Math.min(best + 1, len);
  for (let i = len - 1; i >= 0; i -= 1) {
    if (/\s/.test(node.data[i])) continue;
    const rect = charRectInNode(doc, node, i);
    if (rect && rect.left >= viewLeft - 1 && rect.left < viewRight - 1) return Math.min(i + 1, len);
  }
  return null;
}

function computeVisibleCfiBounds(
  doc: Document,
  cfiBase: string,
  viewLeft: number,
  viewRight: number,
  reverse: boolean
): { startCfi: string; endCfi: string } {
  const body = doc.body;
  const walker = doc.createTreeWalker(body, NodeFilter.SHOW_TEXT);
  let firstNode: Text | null = null;
  let lastNode: Text | null = null;
  const probe = doc.createRange();

  let current: Node | null;
  while ((current = walker.nextNode())) {
    const textNode = current as Text;
    if (!textNode.data.trim()) continue;
    probe.selectNodeContents(textNode);
    let intersects = false;
    let passedViewport = false;
    for (const r of Array.from(probe.getClientRects())) {
      if (r.width === 0 && r.height === 0) continue;
      if (r.left >= viewLeft - 1 && r.left < viewRight - 1) {
        intersects = true;
        break;
      }
      if (reverse ? r.right <= viewLeft + 1 : r.left >= viewRight - 1) {
        passedViewport = true;
      }
    }
    if (intersects) {
      if (!firstNode) firstNode = textNode;
      lastNode = textNode;
    } else if (passedViewport && firstNode) {
      break;
    }
  }

  if (firstNode && lastNode) {
    const startOff = findFirstVisibleOffset(doc, firstNode, viewLeft, viewRight, reverse) ?? 0;
    const endOff = findLastVisibleOffset(doc, lastNode, viewLeft, viewRight, reverse) ?? lastNode.data.length;
    const startRange = doc.createRange();
    startRange.setStart(firstNode, startOff);
    startRange.collapse(true);
    const endRange = doc.createRange();
    endRange.setStart(lastNode, endOff);
    endRange.collapse(true);
    return {
      startCfi: cfiFromRange(startRange, cfiBase),
      endCfi: cfiFromRange(endRange, cfiBase)
    };
  }

  // Image-only or empty page: locate a visible image/SVG element or fall back to body.
  const media = Array.from(body.querySelectorAll("img, svg"));
  for (const el of media) {
    const r = el.getBoundingClientRect();
    if (r.width > 0 && r.height > 0 && r.right > viewLeft + 1 && r.left < viewRight - 1) {
      const cfi = cfiFromElement(el, cfiBase);
      return { startCfi: cfi, endCfi: cfi };
    }
  }
  const fallback = cfiFromElement(body, cfiBase);
  return { startCfi: fallback, endCfi: fallback };
}
