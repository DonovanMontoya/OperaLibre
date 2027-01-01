import { blockOf, textNodesIn } from "./epub/rangeText.ts";

/** Scripts written without spaces, where a run of characters is not one word. */
const UNSPACED = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Thai}\p{Script=Lao}\p{Script=Khmer}\p{Script=Myanmar}]/u;
/** A dash joins two words in print but ends the first one here. */
const BREAK = /[\s\u2014\u2013]/;

/** The word at `offset`, with the punctuation set against it, or null on a gap. */
export function wordBounds(text: string, offset: number): [number, number] | null {
  let at = Math.min(Math.max(0, offset), text.length - 1);
  // A caret past a word's last letter belongs to that word.
  if (at > 0 && at < text.length && BREAK.test(text[at])) at -= 1;
  if (at < 0 || BREAK.test(text[at])) return null;
  let start = at;
  let end = at + 1;
  while (start > 0 && !BREAK.test(text[start - 1])) start -= 1;
  while (end < text.length && !BREAK.test(text[end])) end += 1;
  if (typeof Intl.Segmenter === "function" && UNSPACED.test(text.slice(start, end))) {
    const segment = new Intl.Segmenter(undefined, { granularity: "word" }).segment(text.slice(start, end)).containing(at - start);
    if (segment) return [start + segment.index, start + segment.index + segment.segment.length];
  }
  return [start, end];
}

/** The word under a caret, followed across inline markup such as a drop capital. */
export function wordRangeAt(node: Node, offset: number): Range | null {
  const block = blockOf(node);
  const doc = node.ownerDocument;
  if (!block || !doc || node.nodeType !== 3) return null;
  const nodes = textNodesIn(block);
  const starts: number[] = [];
  let text = "";
  for (const piece of nodes) {
    starts.push(text.length);
    text += piece.data;
  }
  const index = nodes.indexOf(node as Text);
  if (index < 0) return null;
  const bounds = wordBounds(text, starts[index] + offset);
  if (!bounds) return null;
  const range = doc.createRange();
  const place = (position: number, end: boolean) => {
    let at = nodes.length - 1;
    while (at > 0 && (end ? starts[at] >= position : starts[at] > position)) at -= 1;
    return [nodes[at], position - starts[at]] as const;
  };
  range.setStart(...place(bounds[0], false));
  range.setEnd(...place(bounds[1], true));
  return range;
}

/** From the earlier start to the later end of two ranges in one document. */
export function joinRanges(first: Range, second: Range): Range {
  const joined = first.cloneRange();
  if (second.compareBoundaryPoints(Range.START_TO_START, first) < 0) {
    joined.setStart(second.startContainer, second.startOffset);
  }
  if (second.compareBoundaryPoints(Range.END_TO_END, first) > 0) {
    joined.setEnd(second.endContainer, second.endOffset);
  }
  return joined;
}
