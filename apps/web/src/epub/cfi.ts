/** EPUB Canonical Fragment Identifier (CFI 1.1) parser, serializer, comparator, and DOM mapper.
 * Compatible with existing epub.js `epubcfi(...)` strings stored in localStorage. */

export interface CfiStep {
  index: number;
  id?: string;
}

export interface CfiSubpath {
  steps: CfiStep[];
  offset?: number;
}

export interface ParsedCfi {
  /** Steps before `!` (e.g. `/6/4[ch1]` -> spine index = (4/2) - 1 = 1). */
  baseSteps: CfiStep[];
  /** Common path steps after `!` (or full local path for single-point CFIs). */
  path: CfiSubpath;
  /** Range start subpath (present only for range CFIs `base!common,start,end`). */
  start?: CfiSubpath;
  /** Range end subpath (present only for range CFIs `base!common,start,end`). */
  end?: CfiSubpath;
}

const STEP_REGEX = /\/(\d+)(?:\[([^\]]*)\])?/g;

function parseSubpath(segment: string): CfiSubpath {
  let offset: number | undefined;
  let pathPart = segment;
  const colonAt = segment.lastIndexOf(":");
  if (colonAt >= 0) {
    const maybeOffset = Number(segment.slice(colonAt + 1));
    if (Number.isInteger(maybeOffset) && maybeOffset >= 0) {
      offset = maybeOffset;
      pathPart = segment.slice(0, colonAt);
    }
  }
  const steps: CfiStep[] = [];
  STEP_REGEX.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = STEP_REGEX.exec(pathPart)) !== null) {
    const step: CfiStep = { index: Number(match[1]) };
    if (match[2]) {
      step.id = match[2].replace(/\^(.)/g, "$1");
    }
    steps.push(step);
  }
  return { steps, offset };
}

function splitCfiRangeParts(local: string): [string, string?, string?] {
  // Split on unescaped `,` outside `[...]` assertions.
  const parts: string[] = [];
  let current = "";
  let inBracket = false;
  for (let i = 0; i < local.length; i += 1) {
    const ch = local[i];
    if (ch === "^" && i + 1 < local.length) {
      current += ch + local[i + 1];
      i += 1;
      continue;
    }
    if (ch === "[") inBracket = true;
    else if (ch === "]") inBracket = false;
    else if (ch === "," && !inBracket && parts.length < 2) {
      parts.push(current);
      current = "";
      continue;
    }
    current += ch;
  }
  parts.push(current);
  if (parts.length === 3) {
    return [parts[0], parts[1], parts[2]];
  }
  return [local];
}

export function isCfiString(value: string): boolean {
  return value.startsWith("epubcfi(") && value.endsWith(")");
}

export function parseCfi(cfi: string): ParsedCfi {
  if (!isCfiString(cfi)) {
    throw new Error(`Invalid EPUB CFI: ${cfi}`);
  }
  const inner = cfi.slice("epubcfi(".length, -1);
  const bang = inner.indexOf("!");
  if (bang < 0) {
    return {
      baseSteps: parseSubpath(inner).steps,
      path: { steps: [] }
    };
  }
  const baseSteps = parseSubpath(inner.slice(0, bang)).steps;
  const local = inner.slice(bang + 1);
  const [common, start, end] = splitCfiRangeParts(local);
  return {
    baseSteps,
    path: parseSubpath(common),
    ...(start !== undefined && end !== undefined
      ? { start: parseSubpath(start), end: parseSubpath(end) }
      : {})
  };
}

export function cfiSpineIndex(cfi: string): number | null {
  const parsed = parseCfi(cfi);
  // Standard package spine step is `/6/<2*(index+1)>`.
  if (parsed.baseSteps.length >= 2) {
    const step = parsed.baseSteps[1].index;
    if (step >= 2 && step % 2 === 0) {
      return step / 2 - 1;
    }
  }
  return null;
}

function effectiveSteps(parsed: ParsedCfi): { steps: CfiStep[]; offset: number } {
  if (parsed.start) {
    return {
      steps: [...parsed.path.steps, ...parsed.start.steps],
      offset: parsed.start.offset ?? 0
    };
  }
  return {
    steps: parsed.path.steps,
    offset: parsed.path.offset ?? 0
  };
}

function compareStepLists(a: CfiStep[], b: CfiStep[]): number {
  const len = Math.min(a.length, b.length);
  for (let i = 0; i < len; i += 1) {
    if (a[i].index !== b[i].index) {
      return a[i].index < b[i].index ? -1 : 1;
    }
  }
  if (a.length !== b.length) {
    return a.length < b.length ? -1 : 1;
  }
  return 0;
}

export function compareCfi(a: string, b: string): number {
  const parsedA = parseCfi(a);
  const parsedB = parseCfi(b);

  const baseCmp = compareStepLists(parsedA.baseSteps, parsedB.baseSteps);
  if (baseCmp !== 0) return baseCmp;

  const effA = effectiveSteps(parsedA);
  const effB = effectiveSteps(parsedB);
  const pathCmp = compareStepLists(effA.steps, effB.steps);
  if (pathCmp !== 0) return pathCmp;

  if (effA.offset !== effB.offset) {
    return effA.offset < effB.offset ? -1 : 1;
  }
  return 0;
}

function escapeCfiId(id: string): string {
  return id.replace(/([[\],^();~@])/g, "^$1");
}

function formatStep(step: CfiStep): string {
  return step.id ? `/${step.index}[${escapeCfiId(step.id)}]` : `/${step.index}`;
}

function formatSubpath(subpath: CfiSubpath): string {
  const steps = subpath.steps.map(formatStep).join("");
  return subpath.offset !== undefined ? `${steps}:${subpath.offset}` : steps;
}

function elementIndexInParent(element: Element): number {
  let index = 0;
  let sibling = element.previousElementSibling;
  while (sibling) {
    index += 1;
    sibling = sibling.previousElementSibling;
  }
  return index;
}

function textNodeStepAndOffset(node: Text, offset: number): { stepIndex: number; adjustedOffset: number } {
  // EPUB CFI groups adjacent text nodes into odd-numbered chunks between element siblings.
  // Element children occupy even indices 2, 4, 6...; text chunks occupy odd indices 1, 3, 5...
  let elementsBefore = 0;
  let adjustedOffset = offset;
  let sibling: ChildNode | null = node.previousSibling;
  let countingAdjacentText = true;
  while (sibling) {
    if (sibling.nodeType === 1) {
      elementsBefore += 1;
      countingAdjacentText = false;
    } else if (countingAdjacentText && sibling.nodeType === 3) {
      adjustedOffset += (sibling as Text).data.length;
    }
    sibling = sibling.previousSibling;
  }
  return {
    stepIndex: elementsBefore * 2 + 1,
    adjustedOffset
  };
}

function stepsToNode(node: Node, offset?: number): CfiSubpath {
  const steps: CfiStep[] = [];
  let terminalOffset: number | undefined;
  let current: Node | null = node;

  if (current.nodeType === 3) {
    const textInfo = textNodeStepAndOffset(current as Text, offset ?? 0);
    steps.push({ index: textInfo.stepIndex });
    terminalOffset = textInfo.adjustedOffset;
    current = current.parentNode;
  }

  while (current && current.nodeType === 1) {
    const el = current as Element;
    // Stop at the document root (`<html>`) — CFI local paths begin at its children (`/4` for `<body>`).
    if (el === el.ownerDocument?.documentElement || !el.parentElement) {
      break;
    }
    const index = (elementIndexInParent(el) + 1) * 2;
    const id = el.getAttribute("id") || undefined;
    steps.push(id ? { index, id } : { index });
    current = el.parentElement;
  }
  steps.reverse();
  return { steps, offset: terminalOffset };
}

export function cfiFromElement(element: Element, cfiBase: string): string {
  const path = stepsToNode(element);
  return `epubcfi(${cfiBase}!${formatSubpath(path)})`;
}

export function cfiFromRange(range: Range, cfiBase: string): string {
  const start = stepsToNode(range.startContainer, range.startOffset);
  if (range.collapsed) {
    return `epubcfi(${cfiBase}!${formatSubpath(start)})`;
  }
  const end = stepsToNode(range.endContainer, range.endOffset);
  let commonLen = 0;
  const maxCommon = Math.min(start.steps.length, end.steps.length);
  while (
    commonLen < maxCommon &&
    start.steps[commonLen].index === end.steps[commonLen].index &&
    start.steps[commonLen].id === end.steps[commonLen].id
  ) {
    commonLen += 1;
  }
  // If both points are inside the exact same text node, keep the common parent element
  // so start/end subpaths each begin with `/odd:offset` cleanly.
  if (commonLen > 0 && commonLen === start.steps.length && commonLen === end.steps.length && start.steps[commonLen - 1].index % 2 === 1) {
    commonLen -= 1;
  }
  const commonSub: CfiSubpath = { steps: start.steps.slice(0, commonLen) };
  const startSub: CfiSubpath = { steps: start.steps.slice(commonLen), offset: start.offset };
  const endSub: CfiSubpath = { steps: end.steps.slice(commonLen), offset: end.offset };
  return `epubcfi(${cfiBase}!${formatSubpath(commonSub)},${formatSubpath(startSub)},${formatSubpath(endSub)})`;
}

function resolveEndpoint(doc: Document, steps: CfiStep[], offset?: number): { node: Node; offset: number } | null {
  let current: Node = doc.documentElement;
  for (let i = 0; i < steps.length; i += 1) {
    const step = steps[i];
    if (step.index % 2 === 0) {
      // Element child (1-based: step.index / 2 - 1).
      const targetIdx = step.index / 2 - 1;
      const children = (current as Element).children;
      let next: Element | null = children?.[targetIdx] ?? null;
      if (step.id && (!next || next.getAttribute("id") !== step.id)) {
        const byId = doc.getElementById(step.id);
        if (byId) next = byId;
      }
      if (!next) {
        return null;
      }
      current = next;
    } else {
      // Odd step: text chunk between element siblings.
      const targetElementsBefore = (step.index - 1) / 2;
      let elementsSeen = 0;
      let remaining = offset ?? 0;
      let matchedText: Text | null = null;
      for (const child of Array.from(current.childNodes)) {
        if (child.nodeType === 1) {
          if (elementsSeen === targetElementsBefore && matchedText) {
            break;
          }
          elementsSeen += 1;
        } else if (child.nodeType === 3 && elementsSeen === targetElementsBefore) {
          const textNode = child as Text;
          matchedText = textNode;
          if (remaining <= textNode.data.length) {
            return { node: textNode, offset: Math.max(0, remaining) };
          }
          remaining -= textNode.data.length;
        }
      }
      if (matchedText) {
        return { node: matchedText, offset: matchedText.data.length };
      }
      return { node: current, offset: 0 };
    }
  }
  return { node: current, offset: 0 };
}

export function rangeFromCfi(cfi: string, doc: Document): Range | null {
  const parsed = parseCfi(cfi);
  const range = doc.createRange();
  if (parsed.start && parsed.end) {
    const startPoint = resolveEndpoint(doc, [...parsed.path.steps, ...parsed.start.steps], parsed.start.offset);
    const endPoint = resolveEndpoint(doc, [...parsed.path.steps, ...parsed.end.steps], parsed.end.offset);
    if (!startPoint || !endPoint) return null;
    range.setStart(startPoint.node, startPoint.offset);
    range.setEnd(endPoint.node, endPoint.offset);
    return range;
  }
  const point = resolveEndpoint(doc, parsed.path.steps, parsed.path.offset);
  if (!point) return null;
  if (point.node.nodeType === 3) {
    range.setStart(point.node, point.offset);
    range.collapse(true);
  } else {
    range.setStart(point.node, 0);
    range.collapse(true);
  }
  return range;
}

/** Drop-in class matching epub.js's `EpubCFI` constructor API. */
export class EpubCFI {
  readonly base?: ParsedCfi;

  constructor(cfi?: string) {
    if (cfi) {
      this.base = parseCfi(cfi);
    }
  }

  compare(a: string, b: string): number {
    return compareCfi(a, b);
  }
}
