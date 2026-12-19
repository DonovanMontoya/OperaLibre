import { escapeCfiId } from "./cfi.ts";
/** EPUB container.xml, OPF package manifest/spine, and EPUB3 nav / EPUB2 NCX TOC parser. */

export interface ManifestItem {
  id: string;
  href: string;
  mediaType: string;
  properties: string[];
  /** Archive-root-relative path with leading `/` (e.g. `/OPS/c1.xhtml`). */
  resolvedPath: string;
}

export interface SpineItemDescriptor {
  index: number;
  idref: string;
  linear: boolean;
  fixedLayout: boolean;
  rtl: boolean;
  /** Package-relative href (e.g. `c1.xhtml` or `Text/c1.xhtml`). */
  href: string;
  /** Archive-root-relative path with leading `/` (e.g. `/OPS/c1.xhtml`). */
  url: string;
  /** Package-level CFI base (e.g. `/6/2[c1]`). */
  cfiBase: string;
  mediaType: string;
}

export interface EpubNavItem {
  id: string;
  href: string;
  label: string;
  subitems?: EpubNavItem[];
}

export interface EpubPackaging {
  opfPath: string;
  baseDir: string;
  navPath: string;
  ncxPath: string;
  manifest: Record<string, ManifestItem>;
  spine: SpineItemDescriptor[];
  title: string;
}

export function dirnamePosix(path: string): string {
  const clean = path.replace(/^\/+/, "");
  const slash = clean.lastIndexOf("/");
  return slash < 0 ? "" : clean.slice(0, slash);
}

export function resolvePosix(baseDir: string, href: string): string {
  const [pathOnly] = href.split("#");
  const combined = pathOnly.startsWith("/")
    ? pathOnly.slice(1)
    : baseDir
      ? `${baseDir}/${pathOnly}`
      : pathOnly;
  const parts: string[] = [];
  for (const part of combined.split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") {
      parts.pop();
    } else {
      parts.push(part);
    }
  }
  return `/${parts.join("/")}`;
}

export function relativePosix(fromDir: string, targetPath: string): string {
  const fromParts = fromDir.replace(/^\/+|\/+$/g, "").split("/").filter(Boolean);
  const toParts = targetPath.replace(/^\/+/, "").split("/").filter(Boolean);
  let common = 0;
  while (common < fromParts.length && common < toParts.length && fromParts[common] === toParts[common]) {
    common += 1;
  }
  const ups = fromParts.slice(common).map(() => "..");
  return [...ups, ...toParts.slice(common)].join("/");
}

function parseXml(text: string): Document {
  return new DOMParser().parseFromString(text, "application/xml");
}

function firstByLocalName(root: Document | Element, localName: string): Element | null {
  const all = root.getElementsByTagName("*");
  for (let i = 0; i < all.length; i += 1) {
    const el = all[i];
    if (el.localName.toLowerCase() === localName) return el;
  }
  return null;
}

function allByLocalName(root: Document | Element, localName: string): Element[] {
  const out: Element[] = [];
  const all = root.getElementsByTagName("*");
  for (let i = 0; i < all.length; i += 1) {
    const el = all[i];
    if (el.localName.toLowerCase() === localName) out.push(el);
  }
  return out;
}

function directChildrenByLocalName(parent: Element, localName: string): Element[] {
  const out: Element[] = [];
  for (const child of Array.from(parent.childNodes)) {
    if (child.nodeType === 1 && (child as Element).localName.toLowerCase() === localName) {
      out.push(child as Element);
    }
  }
  return out;
}

export function parseContainerXml(xml: string): string {
  const doc = parseXml(xml);
  const rootfile = firstByLocalName(doc, "rootfile");
  const fullPath = rootfile?.getAttribute("full-path")?.trim();
  if (!fullPath) {
    throw new Error("EPUB container.xml is missing rootfile full-path");
  }
  return fullPath.startsWith("/") ? fullPath : `/${fullPath}`;
}

export function parseOpfPackage(opfXml: string, opfPath: string): EpubPackaging {
  const doc = parseXml(opfXml);
  const baseDir = dirnamePosix(opfPath);

  const titleEl = firstByLocalName(doc, "title");
  const title = titleEl?.textContent?.trim() ?? "";

  const manifest: Record<string, ManifestItem> = {};
  let navPath = "";
  let ncxPath = "";

  const manifestEl = firstByLocalName(doc, "manifest");
  if (manifestEl) {
    for (const item of allByLocalName(manifestEl, "item")) {
      const id = item.getAttribute("id")?.trim();
      const href = item.getAttribute("href")?.trim();
      if (!id || !href) continue;
      const mediaType = item.getAttribute("media-type")?.trim() ?? "";
      const properties = (item.getAttribute("properties") ?? "").split(/\s+/).filter(Boolean);
      const resolvedPath = resolvePosix(baseDir, href);
      manifest[id] = { id, href, mediaType, properties, resolvedPath };
      if (!navPath && properties.includes("nav")) {
        navPath = href;
      }
      if (!ncxPath && mediaType === "application/x-dtbncx+xml") {
        ncxPath = href;
      }
    }
  }

  const spineEl = firstByLocalName(doc, "spine");
  if (!ncxPath && spineEl) {
    const tocId = spineEl.getAttribute("toc")?.trim();
    if (tocId && manifest[tocId]) {
      ncxPath = manifest[tocId].href;
    }
  }

  const fixedLayout = allByLocalName(doc, "meta").some((meta) =>
    meta.getAttribute("property") === "rendition:layout" && !meta.hasAttribute("refines")
    && meta.textContent?.trim() === "pre-paginated"
  );
  const spine: SpineItemDescriptor[] = [];
  if (spineEl) {
    for (const itemref of allByLocalName(spineEl, "itemref")) {
      const idref = itemref.getAttribute("idref")?.trim();
      if (!idref) continue;
      const item = manifest[idref];
      if (!item) continue;
      const index = spine.length;
      const cfiStep = (index + 1) * 2;
      const idrefAttr = itemref.getAttribute("id")?.trim() || idref;
      const properties = (itemref.getAttribute("properties") ?? "").split(/\s+/);
      spine.push({
        rtl: spineEl.getAttribute("page-progression-direction") === "rtl",
        fixedLayout: item.mediaType.startsWith("image/") || properties.includes("rendition:layout-pre-paginated")
          || (fixedLayout && !properties.includes("rendition:layout-reflowable")),
        index,
        idref,
        linear: itemref.getAttribute("linear") !== "no",
        href: item.href,
        url: item.resolvedPath,
        cfiBase: `/6/${cfiStep}[${escapeCfiId(idrefAttr)}]`,
        mediaType: item.mediaType || "application/xhtml+xml"
      });
    }
  }

  return {
    opfPath,
    baseDir,
    navPath,
    ncxPath,
    manifest,
    spine,
    title
  };
}

function parseNavList(ol: Element, idPrefix: string): EpubNavItem[] {
  const items: EpubNavItem[] = [];
  let idx = 0;
  for (const li of directChildrenByLocalName(ol, "li")) {
    idx += 1;
    const anchor = directChildrenByLocalName(li, "a")[0] ?? firstByLocalName(li, "a");
    const span = directChildrenByLocalName(li, "span")[0];
    const nestedOl = directChildrenByLocalName(li, "ol")[0];
    const label = (anchor?.textContent ?? span?.textContent ?? "").replace(/\s+/g, " ").trim();
    const href = anchor?.getAttribute("href")?.trim() ?? "";
    const id = li.getAttribute("id") || anchor?.getAttribute("id") || `${idPrefix}-${idx}`;
    const subitems = nestedOl ? parseNavList(nestedOl, id) : [];
    if (label || href || subitems.length > 0) {
      items.push({ id, href, label, subitems });
    }
  }
  return items;
}

export function parseNavDocument(xml: string): EpubNavItem[] {
  const doc = parseXml(xml);
  const navs = allByLocalName(doc, "nav");
  const tocNav = navs.find((nav) => {
    const epubType = nav.getAttribute("epub:type") ?? nav.getAttributeNS("http://www.idpf.org/2007/ops", "type") ?? "";
    return epubType.split(/\s+/).includes("toc") || nav.getAttribute("role") === "doc-toc";
  }) ?? navs[0];
  if (!tocNav) return [];
  const ol = firstByLocalName(tocNav, "ol");
  return ol ? parseNavList(ol, "nav") : [];
}

function parseNcxPoints(parent: Element): EpubNavItem[] {
  const items: EpubNavItem[] = [];
  for (const point of directChildrenByLocalName(parent, "navpoint")) {
    const id = point.getAttribute("id") ?? `ncx-${items.length + 1}`;
    const navLabel = directChildrenByLocalName(point, "navlabel")[0];
    const textEl = navLabel ? firstByLocalName(navLabel, "text") : null;
    const contentEl = directChildrenByLocalName(point, "content")[0];
    const label = (textEl?.textContent ?? "").replace(/\s+/g, " ").trim();
    const href = contentEl?.getAttribute("src")?.trim() ?? "";
    const subitems = parseNcxPoints(point);
    items.push({ id, href, label, subitems });
  }
  return items;
}

export function parseNcxDocument(xml: string): EpubNavItem[] {
  const doc = parseXml(xml);
  const navMap = firstByLocalName(doc, "navmap");
  return navMap ? parseNcxPoints(navMap) : [];
}
