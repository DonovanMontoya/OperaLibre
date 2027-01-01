// Quote cards: a passage set on a page, a night sky, a cloth binding or the
// book's own cover, drawn at 1080 by 1350 so it fills a feed post whole.

export const QUOTE_WIDTH = 1080;
export const QUOTE_HEIGHT = 1350;
const MARGIN = 104;
const MEASURE = QUOTE_WIDTH - MARGIN * 2;
const SERIF = "Fraunces, 'Times New Roman', serif";
const QUOTE_TOP = 300;
const QUOTE_BOTTOM = QUOTE_HEIGHT - 290;
const LARGEST = 88;
const SMALLEST = 30;
const LEADING = 1.36;

export type QuoteLook = "cover" | "paper" | "night" | "cloth";

export const QUOTE_LOOKS: { id: QuoteLook; label: string; swatch: string }[] = [
  { id: "cover", label: "Cover", swatch: "linear-gradient(135deg, #5a6b74, #1d2429)" },
  { id: "paper", label: "Paper", swatch: "#f6efdf" },
  { id: "night", label: "Night", swatch: "#171411" },
  { id: "cloth", label: "Cloth", swatch: "linear-gradient(135deg, #7d2f2a, #3d1512)" }
];

const INKS: Record<QuoteLook, { ink: string; soft: string; accent: string }> = {
  cover: { ink: "#fff8ef", soft: "rgb(255 248 239 / 0.78)", accent: "rgb(255 248 239 / 0.6)" },
  paper: { ink: "#241b15", soft: "#6f5d46", accent: "#7c2f2a" },
  night: { ink: "#e7dcc8", soft: "#a99d8b", accent: "#d9b574" },
  cloth: { ink: "#f6e7c4", soft: "rgb(246 231 196 / 0.76)", accent: "#d9b574" }
};

type Measure = (text: string, size: number) => number;

/** Break a passage into lines, keeping its paragraphs. A word too long for a line is split. Stops past `most` lines. */
export function quoteLines(text: string, size: number, width: number, measure: Measure, most = Infinity): string[] {
  const lines: string[] = [];
  for (const paragraph of text.split("\n")) {
    let line = "";
    for (const word of paragraph.split(/\s+/).filter(Boolean)) {
      if (lines.length > most) return lines;
      const joined = line ? `${line} ${word}` : word;
      if (measure(joined, size) <= width) {
        line = joined;
        continue;
      }
      if (line) lines.push(line);
      line = "";
      for (const letter of word) {
        if (line && measure(line + letter, size) > width) {
          lines.push(line);
          line = "";
        }
        line += letter;
      }
    }
    if (line) lines.push(line);
  }
  return lines;
}

type QuoteLayout = { size: number; lines: string[]; shortened: boolean };

/** The largest type the whole passage fits in; one too long even for the smallest ends early. */
export function layOutQuote(text: string, width: number, height: number, measure: Measure): QuoteLayout {
  const room = (size: number) => Math.floor(height / (size * LEADING));
  for (let size = LARGEST; size >= SMALLEST; size -= 2) {
    const lines = quoteLines(text, size, width, measure, room(size));
    if (lines.length <= room(size)) return { size, lines, shortened: false };
  }
  const lines = quoteLines(text, SMALLEST, width, measure, room(SMALLEST)).slice(0, room(SMALLEST));
  let last = lines[lines.length - 1] ?? "";
  while (last && measure(`${last}…`, SMALLEST) > width) last = last.slice(0, -1);
  lines[lines.length - 1] = `${last.replace(/[\s,;:.]+$/, "")}…`;
  return { size: SMALLEST, lines, shortened: true };
}

function clip(context: CanvasRenderingContext2D, text: string, width: number): string {
  if (context.measureText(text).width <= width) return text;
  let cut = text;
  while (cut && context.measureText(`${cut}…`).width > width) cut = cut.slice(0, -1);
  return `${cut.trimEnd()}…`;
}

/** Safari has no canvas blur, so the cover is shrunk to a few pixels and drawn large again. */
function drawBlurredCover(context: CanvasRenderingContext2D, cover: HTMLImageElement) {
  const small = document.createElement("canvas");
  small.width = small.height = 14;
  const scratch = document.createElement("canvas");
  scratch.width = scratch.height = 160;
  const first = small.getContext("2d");
  const second = scratch.getContext("2d");
  if (!first || !second) return;
  for (const step of [first, second, context]) {
    step.imageSmoothingEnabled = true;
    step.imageSmoothingQuality = "high";
  }
  first.drawImage(cover, 0, 0, small.width, small.height);
  second.drawImage(small, 0, 0, scratch.width, scratch.height);
  // Slightly oversized, so the soft edge of the picture stays off the card.
  const side = QUOTE_HEIGHT * 1.12;
  context.drawImage(scratch, (QUOTE_WIDTH - side) / 2, (QUOTE_HEIGHT - side) / 2, side, side);
  const shade = context.createLinearGradient(0, 0, 0, QUOTE_HEIGHT);
  shade.addColorStop(0, "rgb(12 9 7 / 0.5)");
  shade.addColorStop(1, "rgb(12 9 7 / 0.74)");
  context.fillStyle = shade;
  context.fillRect(0, 0, QUOTE_WIDTH, QUOTE_HEIGHT);
}

function drawGround(context: CanvasRenderingContext2D, look: QuoteLook, cover: HTMLImageElement | null) {
  context.fillStyle = look === "paper" ? "#f6efdf" : "#171411";
  context.fillRect(0, 0, QUOTE_WIDTH, QUOTE_HEIGHT);
  if (look === "cover" && cover) drawBlurredCover(context, cover);
  if (look === "cloth") {
    const cloth = context.createLinearGradient(0, 0, QUOTE_WIDTH, QUOTE_HEIGHT);
    cloth.addColorStop(0, "#7d2f2a");
    cloth.addColorStop(1, "#3d1512");
    context.fillStyle = cloth;
    context.fillRect(0, 0, QUOTE_WIDTH, QUOTE_HEIGHT);
    context.strokeStyle = "#d9b574";
    context.lineWidth = 5;
    context.strokeRect(38, 38, QUOTE_WIDTH - 76, QUOTE_HEIGHT - 76);
    context.lineWidth = 2;
    context.strokeRect(52, 52, QUOTE_WIDTH - 104, QUOTE_HEIGHT - 104);
  }
}

type QuoteCard = {
  text: string;
  title: string;
  author: string | null;
  look: QuoteLook;
  cover: HTMLImageElement | null;
};

/** Draw the card, and say whether the passage had to be cut to fit it. */
export function drawQuoteCard(context: CanvasRenderingContext2D, card: QuoteCard): { shortened: boolean } {
  const { ink, soft, accent } = INKS[card.look];
  context.save();
  drawGround(context, card.look, card.cover);
  context.textAlign = "left";
  context.textBaseline = "alphabetic";

  context.fillStyle = accent;
  context.font = `800 260px ${SERIF}`;
  context.fillText("\u201C", MARGIN - 14, 292);

  const font = (size: number) => `500 ${size}px ${SERIF}`;
  const layout = layOutQuote(card.text, MEASURE, QUOTE_BOTTOM - QUOTE_TOP, (text, size) => {
    context.font = font(size);
    return context.measureText(text).width;
  });
  const leading = layout.size * LEADING;
  // A short quote sits a little above the middle of its space.
  const spare = QUOTE_BOTTOM - QUOTE_TOP - layout.lines.length * leading;
  let baseline = QUOTE_TOP + spare * 0.42 + layout.size;
  context.font = font(layout.size);
  context.fillStyle = ink;
  for (const line of layout.lines) {
    context.fillText(line, MARGIN, baseline);
    baseline += leading;
  }

  const foot = QUOTE_HEIGHT - 104;
  let left = MARGIN;
  if (card.cover) {
    const side = 132;
    context.save();
    context.shadowColor = "rgb(0 0 0 / 0.35)";
    context.shadowBlur = 22;
    context.shadowOffsetY = 8;
    context.drawImage(card.cover, left, foot - side, side, side);
    context.restore();
    left += side + 32;
  }
  const width = QUOTE_WIDTH - MARGIN - left;
  context.fillStyle = ink;
  context.font = `600 42px ${SERIF}`;
  context.fillText(clip(context, card.title, width), left, card.author ? foot - 72 : foot - 50);
  if (card.author) {
    context.fillStyle = soft;
    context.font = `500 34px ${SERIF}`;
    context.fillText(clip(context, card.author, width), left, foot - 22);
  }
  context.restore();
  return { shortened: layout.shortened };
}

export async function loadQuoteFonts() {
  if (!document.fonts?.load) return;
  await Promise.all(["500", "600", "800"].map((weight) =>
    document.fonts.load(`${weight} 100px ${SERIF}`).catch(() => undefined)));
}

export function quoteFileName(title: string): string {
  const name = title.replace(/[\\/:*?"<>|\u0000-\u001f]/g, " ").replace(/\s+/g, " ").trim().slice(0, 80);
  return `${name || "Book"} - quote.png`;
}
