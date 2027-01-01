/** Walks the words of a DOM range, for drawing over them and for quoting them. */

const BLOCKS = "p, li, h1, h2, h3, h4, h5, h6, blockquote, div, td, th, dt, dd, figcaption, pre, section, article, body";

/** The block of prose a piece of text belongs to. */
export function blockOf(node: Node): Element | null {
  const element = node.nodeType === 1 ? node as Element : node.parentElement;
  return element?.closest(BLOCKS) ?? null;
}

/** The text nodes under `root`, without the text of styles and scripts. */
export function textNodesIn(root: Node): Text[] {
  const doc = root.ownerDocument ?? root as Document;
  const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (!node.parentElement?.closest("style, script")) nodes.push(node as Text);
  }
  return nodes;
}

/** Those a range touches, without walking the rest of the chapter when it starts in one. */
function rangeTextNodes(range: Range): Text[] {
  const root = range.commonAncestorContainer;
  const start = range.startContainer;
  if (root.nodeType === 3) return [root as Text];
  if (start.nodeType !== 3) return textNodesIn(root).filter((node) => range.intersectsNode(node));
  const walker = (root.ownerDocument ?? root as Document).createTreeWalker(root, NodeFilter.SHOW_TEXT);
  walker.currentNode = start;
  const nodes: Text[] = [];
  for (let node: Node | null = start; node && range.intersectsNode(node); node = walker.nextNode()) {
    if (!node.parentElement?.closest("style, script")) nodes.push(node as Text);
  }
  return nodes;
}

type TextPiece = { node: Text; start: number; end: number };

/** The part of each text node a range covers. */
export function rangeTextPieces(range: Range): TextPiece[] {
  return rangeTextNodes(range).map((node) => ({
    node,
    start: node === range.startContainer ? range.startOffset : 0,
    end: node === range.endContainer ? range.endOffset : node.data.length
  })).filter((piece) => piece.end > piece.start);
}

/**
 * The boxes of the words in a range. `Range.getClientRects` also returns the
 * box of every element wholly inside it, which paints whole paragraphs over
 * their own lines once a passage runs past one.
 */
export function rangeTextRects(range: Range): DOMRect[] {
  const doc = range.startContainer.ownerDocument;
  if (!doc) return [];
  return rangeTextPieces(range).flatMap(({ node, start, end }) => {
    const piece = doc.createRange();
    piece.setStart(node, start);
    piece.setEnd(node, end);
    return Array.from(piece.getClientRects()).filter((rect) => rect.width > 0 && rect.height > 0);
  });
}

/** A passage as it reads: soft hyphens gone, spaces single, one line per paragraph. */
export function rangePassage(range: Range): string {
  let text = "";
  let block: Element | null = null;
  for (const { node, start, end } of rangeTextPieces(range)) {
    const piece = node.data.slice(start, end);
    if (!piece.trim() && !text) continue;
    const next = blockOf(node);
    if (text && next !== block && piece.trim()) text += "\u2029";
    if (piece.trim()) block = next;
    text += piece;
  }
  return text.replace(/\u00AD/g, "").replace(/[^\S\u2029]+/g, " ").replace(/ ?\u2029[ \u2029]*/g, "\n").trim();
}

/** The block of prose around a range, and where in its text the range is. */
export function rangeInBlock(range: Range): { text: string; start: number; end: number } {
  const block = blockOf(range.startContainer);
  let text = "";
  let start = -1;
  let end = 0;
  const pieces = new Map(rangeTextPieces(range).map((piece) => [piece.node, piece]));
  for (const node of block ? textNodesIn(block) : [...pieces.keys()]) {
    const piece = pieces.get(node);
    if (piece) {
      if (start < 0) start = text.length + piece.start;
      end = text.length + piece.end;
    }
    text += node.data;
  }
  return { text, start: Math.max(0, start), end };
}
