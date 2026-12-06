// Share cards for the year in review.
//
// A card is one part of the year (the minutes, the book of the year, the
// genre and so on) drawn over a shader backdrop in a look the listener picks.
// Cards are drawn on a 2D canvas in a 1080 by 1920 space, as a function of
// time, so the same code draws the still image, the looping preview and every
// frame of a video. Nothing here touches the page until a draw is asked for,
// so the card list and looks can be tested without a browser.

import type { MoodName } from "./wrappedMusic.ts";
import {
  bookOfTheYear,
  bookOfTheYearKicker,
  bookOfTheYearStats,
  durationLabel,
  rankedBooks,
  GENRE_THEMES,
  hourLabel,
  listeningPersona,
  minutesComparison,
  minutesOf,
  namedGenreThemes,
  cssColour,
  PALETTES,
  topGenreLabel,
  wholeNumber,
  type GenreThemeName,
  type PaletteName,
  type SceneName,
  type WrappedSlideKind,
  type WrappedSummary
} from "./wrappedModel.ts";

export type ShareCardKind = "year" | "minutes" | "book" | "topBooks" | "genre" | "persona";

export const SHARE_CARD_LABELS: Record<ShareCardKind, string> = {
  year: "My year",
  minutes: "Minutes",
  book: "Top book",
  topBooks: "Top books",
  genre: "Genre",
  persona: "Listening type"
};

/** The cards this year has enough data for, in the order they are offered. */
export function shareCardsFor(summary: WrappedSummary): ShareCardKind[] {
  const cards: ShareCardKind[] = ["year"];
  if (summary.totalSeconds >= 60) cards.push("minutes");
  if (bookOfTheYear(summary)) cards.push("book");
  if (summary.topBooks.length >= 3) cards.push("topBooks");
  if (namedGenreThemes(summary)[0]) cards.push("genre");
  if (summary.sessionCount >= 3 && listeningPersona(summary.hourSeconds)) cards.push("persona");
  return cards;
}

const SLIDE_CARDS: Partial<Record<WrappedSlideKind, ShareCardKind>> = {
  minutes: "minutes",
  topBook: "book",
  topBooks: "topBooks",
  genres: "genre",
  clock: "persona"
};

/** The card that shares what a slide shows, or the whole year. */
export function shareCardForSlide(kind: WrappedSlideKind, cards: ShareCardKind[]): ShareCardKind {
  const card = SLIDE_CARDS[kind];
  return card && cards.includes(card) ? card : "year";
}

export type ShareLook = { id: string; label: string; scene: SceneName; palette: PaletteName };

/** Backdrops any card can wear. "Story" is each card's own, listed first. */
export const SHARE_LOOKS: ShareLook[] = [
  { id: "ember", label: "Ember", scene: "nebula", palette: "ember" },
  { id: "warp", label: "Warp", scene: "warp", palette: "neon" },
  { id: "aurora", label: "Aurora", scene: "aurora", palette: "emerald" },
  { id: "sunset", label: "Sunset", scene: "horizon", palette: "dusk" },
  { id: "hearts", label: "Hearts", scene: "hearts", palette: "rose" },
  { id: "confetti", label: "Confetti", scene: "confetti", palette: "candy" },
  { id: "rain", label: "Rain", scene: "rain", palette: "noir" },
  { id: "tunnel", label: "Tunnel", scene: "tunnel", palette: "citrus" },
  { id: "cells", label: "Cells", scene: "cells", palette: "lagoon" },
  { id: "map", label: "Map", scene: "map", palette: "sepia" }
];

/** A card's own look: the one its slide wears in the story. */
export function storyLook(card: ShareCardKind, summary: WrappedSummary): ShareLook {
  const look = (scene: SceneName, palette: PaletteName): ShareLook => ({ id: "story", label: "Story", scene, palette });
  switch (card) {
    case "minutes":
      return look("tunnel", "citrus");
    case "book":
      return look("cover", "orchid");
    case "topBooks":
      return look("cells", "lagoon");
    case "genre": {
      const theme = namedGenreThemes(summary)[0]?.theme;
      return theme ? look(GENRE_THEMES[theme].scene, GENRE_THEMES[theme].palette) : look("cells", "orchid");
    }
    case "persona":
      return look("rays", "ink");
    default:
      return look("nebula", "dusk");
  }
}

/** The soundtrack under a card while it is previewed and recorded. */
export function shareMood(card: ShareCardKind, summary: WrappedSummary): MoodName {
  switch (card) {
    case "minutes":
      return "drive";
    case "book":
      return "glow";
    case "topBooks":
      return "bounce";
    case "genre":
      return namedGenreThemes(summary)[0]?.theme ?? "bounce";
    case "persona":
      return "night";
    default:
      return "anthem";
  }
}

/** How long a share video runs, in seconds: the entrance and a few beats held. */
export const SHARE_VIDEO_SECONDS = 9;

/** The size every card is laid out at. */
export const CARD_WIDTH = 1080;
export const CARD_HEIGHT = 1920;

export type CardScene = {
  card: ShareCardKind;
  summary: WrappedSummary;
  username: string;
  palette: PaletteName;
  /** Loaded covers by book id. */
  covers: Map<string, HTMLImageElement>;
};

const LEFT = 96;
const RIGHT = CARD_WIDTH - 96;
const WIDTH = RIGHT - LEFT;
const MONO = "'JetBrains Mono', ui-monospace, monospace";
const SERIF = "Fraunces, 'Times New Roman', serif";
const INK = "#fff8ef";
const INK_SOFT = "rgb(255 248 239 / 0.76)";

const clamp01 = (value: number) => Math.min(1, Math.max(0, value));
const easeOut = (value: number) => 1 - (1 - clamp01(value)) ** 3;

/** Draw something that rises and fades in from `at` seconds. */
function enter(context: CanvasRenderingContext2D, t: number, at: number, draw: () => void, duration = 0.8) {
  const progress = easeOut((t - at) / duration);
  if (progress <= 0) return;
  context.save();
  context.globalAlpha *= progress;
  context.translate(0, (1 - progress) * 46);
  draw();
  context.restore();
}

function fit(context: CanvasRenderingContext2D, text: string, maxWidth: number) {
  if (context.measureText(text).width <= maxWidth) return text;
  let cut = text;
  while (cut.length > 1 && context.measureText(`${cut}…`).width > maxWidth) cut = cut.slice(0, -1);
  return `${cut.trimEnd()}…`;
}

/** Break text into lines no wider than maxWidth; the last line is cut short. */
function wrap(context: CanvasRenderingContext2D, text: string, maxWidth: number, maxLines: number): string[] {
  const lines: string[] = [];
  let line = "";
  for (const word of text.split(/\s+/).filter(Boolean)) {
    const next = line ? `${line} ${word}` : word;
    if (line && context.measureText(next).width > maxWidth) {
      lines.push(line);
      line = word;
    } else {
      line = next;
    }
  }
  if (line) lines.push(line);
  if (lines.length > maxLines) {
    const kept = lines.slice(0, maxLines);
    kept[maxLines - 1] = fit(context, `${kept[maxLines - 1]} ${lines.slice(maxLines).join(" ")}`, maxWidth);
    return kept;
  }
  return lines.map((entry) => fit(context, entry, maxWidth));
}

/** The largest size, from `start` down to `min`, at which the text fits on `lines` lines. */
// Cards are redrawn every frame with the same text, so each size is found once.
const fittedSizes = new Map<string, number>();

function fitSize(context: CanvasRenderingContext2D, text: string, font: (size: number) => string, start: number, min: number, lines: number) {
  const key = `${font(start)}|${text}|${min}|${lines}`;
  const known = fittedSizes.get(key);
  if (known !== undefined) return known;
  let fitted = min;
  for (let size = start; size > min; size -= 4) {
    context.font = font(size);
    const longestWord = Math.max(...text.split(/\s+/).map((word) => context.measureText(word).width));
    if (longestWord <= WIDTH && wrap(context, text, WIDTH, lines + 1).length <= lines) {
      fitted = size;
      break;
    }
  }
  if (fittedSizes.size > 200) fittedSizes.clear();
  fittedSizes.set(key, fitted);
  return fitted;
}

function kicker(context: CanvasRenderingContext2D, text: string, y: number, bright: string) {
  context.font = `500 34px ${MONO}`;
  context.fillStyle = bright;
  context.fillText(fit(context, text.toUpperCase(), WIDTH), LEFT, y);
}

function drawCover(context: CanvasRenderingContext2D, image: HTMLImageElement | undefined, x: number, y: number, size: number, palette: string[], title: string) {
  context.save();
  context.shadowColor = "rgb(0 0 0 / 0.5)";
  context.shadowBlur = size / 10;
  context.shadowOffsetY = size / 30;
  if (image) {
    context.drawImage(image, x, y, size, size);
  } else {
    const fill = context.createLinearGradient(x, y, x + size, y + size);
    fill.addColorStop(0, palette[1]);
    fill.addColorStop(1, palette[2]);
    context.fillStyle = fill;
    context.fillRect(x, y, size, size);
    context.shadowColor = "transparent";
    context.fillStyle = INK;
    context.font = `italic 800 ${Math.round(size * 0.5)}px ${SERIF}`;
    context.textAlign = "center";
    context.fillText(title.trim()[0]?.toUpperCase() ?? "", x + size / 2, y + size * 0.68);
    context.textAlign = "left";
  }
  context.restore();
}

/** Darken the backdrop toward the bottom, where the text sits. */
function shade(context: CanvasRenderingContext2D) {
  const fill = context.createLinearGradient(0, 0, 0, CARD_HEIGHT);
  fill.addColorStop(0, "rgb(0 0 0 / 0.12)");
  fill.addColorStop(0.35, "rgb(0 0 0 / 0.38)");
  fill.addColorStop(1, "rgb(0 0 0 / 0.72)");
  context.fillStyle = fill;
  context.fillRect(0, 0, CARD_WIDTH, CARD_HEIGHT);
}

/** A moving gradient, for when there is no WebGL to draw the backdrop. */
export function drawPlainBackdrop(context: CanvasRenderingContext2D, palette: PaletteName, t: number) {
  const [deep, mid, bright] = PALETTES[palette].map(cssColour);
  context.fillStyle = deep;
  context.fillRect(0, 0, CARD_WIDTH, CARD_HEIGHT);
  for (const [x, y, radius, tint, speed] of [
    [0.2, 0.15, 1100, mid, 0.3],
    [0.9, 0.85, 900, bright, 0.22],
    [0.6, 0.5, 700, mid, 0.4]
  ] as const) {
    const cx = CARD_WIDTH * (x + 0.08 * Math.sin(t * speed));
    const cy = CARD_HEIGHT * (y + 0.05 * Math.cos(t * speed * 1.3));
    const glow = context.createRadialGradient(cx, cy, 0, cx, cy, radius);
    glow.addColorStop(0, tint);
    glow.addColorStop(1, "transparent");
    context.globalAlpha = 0.55;
    context.fillStyle = glow;
    context.fillRect(0, 0, CARD_WIDTH, CARD_HEIGHT);
  }
  context.globalAlpha = 1;
}

/** How each genre's title is set and how its letters move. */
const GENRE_TITLES: Record<GenreThemeName, { font: (size: number) => string; colour: "ink" | "bright" | "both"; motion: "rise" | "flicker" | "wobble" | "bob" | "type" | "glow"; upper?: boolean }> = {
  scifi: { font: (size) => `700 ${size}px ${MONO}`, colour: "ink", motion: "glow" },
  fantasy: { font: (size) => `italic 600 ${size}px ${SERIF}`, colour: "bright", motion: "bob" },
  horror: { font: (size) => `900 ${size}px ${SERIF}`, colour: "ink", motion: "flicker" },
  romance: { font: (size) => `italic 400 ${size}px ${SERIF}`, colour: "bright", motion: "bob" },
  mystery: { font: (size) => `700 ${size}px ${MONO}`, colour: "ink", motion: "type" },
  history: { font: (size) => `600 ${size}px ${SERIF}`, colour: "bright", motion: "rise", upper: true },
  comedy: { font: (size) => `900 ${size}px ui-rounded, 'SF Pro Rounded', 'Arial Rounded MT Bold', system-ui, sans-serif`, colour: "both", motion: "wobble" },
  adventure: { font: (size) => `italic 900 ${size}px ${SERIF}`, colour: "ink", motion: "rise" },
  literary: { font: (size) => `italic 300 ${size}px ${SERIF}`, colour: "ink", motion: "rise" },
  nonfiction: { font: (size) => `700 ${size}px 'Helvetica Neue', system-ui, sans-serif`, colour: "ink", motion: "rise" }
};

/** A genre title, letter by letter, each moving the way its genre does on screen. */
function genreTitle(context: CanvasRenderingContext2D, theme: GenreThemeName, top: number, t: number, bright: string, mid: string) {
  const style = GENRE_TITLES[theme];
  const text = style.upper ? GENRE_THEMES[theme].label.toUpperCase() : GENRE_THEMES[theme].label;
  const size = fitSize(context, text, style.font, 200, 96, 2);
  context.font = style.font(size);
  const lines = wrap(context, text, WIDTH, 2);
  let index = 0;
  lines.forEach((line, row) => {
    const baseline = top + size * (row + 0.9);
    for (let at = 0; at < line.length; at += 1) {
      const letter = line[at];
      const x = LEFT + context.measureText(line.slice(0, at)).width;
      const width = context.measureText(letter).width;
      const start = 0.35 + index * (style.motion === "type" ? 0.07 : 0.045);
      index += 1;
      if (t < start) continue;
      const progress = style.motion === "type" ? 1 : easeOut((t - start) / 0.7);
      let alpha = progress;
      let dy = (1 - progress) * size * 0.35;
      let angle = 0;
      if (style.motion === "flicker") {
        const phase = (t * 0.19 + index * 0.37) % 1;
        if (phase > 0.9 && phase < 0.93) alpha *= 0.15;
      } else if (style.motion === "wobble") {
        angle = Math.sin(t * 4 + index) * 0.08 * progress;
        dy += Math.sin(t * 5 + index * 0.8) * size * 0.03;
      } else if (style.motion === "bob") {
        dy += Math.sin(t * 1.8 + index * 0.6) * size * 0.03;
      } else if (style.motion === "glow" && t - start < 0.5) {
        alpha *= (Math.floor((t - start) * 20) % 2) ? 0.35 : 1;
      }
      context.save();
      context.globalAlpha *= alpha;
      context.translate(x + width / 2, baseline + dy);
      context.rotate(angle);
      context.fillStyle = style.colour === "bright" || (style.colour === "both" && index % 2 === 1) ? bright : INK;
      if (style.motion === "glow") {
        context.shadowColor = bright;
        context.shadowBlur = 30;
      } else if (theme === "horror") {
        context.shadowColor = mid;
        context.shadowBlur = 36;
      }
      context.fillText(letter, -width / 2, 0);
      context.restore();
    }
  });
  return top + size * lines.length + 20;
}

function persona24(context: CanvasRenderingContext2D, hours: number[], t: number, bright: string) {
  const peak = Math.max(...hours, 1);
  const cx = CARD_WIDTH / 2;
  const cy = 1290;
  context.lineCap = "round";
  hours.forEach((seconds, hour) => {
    const grow = easeOut((t - 1.1 - hour * 0.03) / 0.8);
    if (grow <= 0) return;
    const angle = (hour / 24) * Math.PI * 2 - Math.PI / 2;
    const length = (20 + (seconds / peak) * 230) * grow;
    context.strokeStyle = bright;
    context.globalAlpha = 0.45 + 0.55 * (seconds / peak);
    context.lineWidth = 22;
    context.beginPath();
    context.moveTo(cx + Math.cos(angle) * 150, cy + Math.sin(angle) * 150);
    context.lineTo(cx + Math.cos(angle) * (150 + length), cy + Math.sin(angle) * (150 + length));
    context.stroke();
  });
  context.globalAlpha = 1;
  context.fillStyle = INK_SOFT;
  context.font = `500 30px ${MONO}`;
  context.textAlign = "center";
  for (const [hour, label] of [[0, "12a"], [6, "6a"], [12, "12p"], [18, "6p"]] as const) {
    const angle = (hour / 24) * Math.PI * 2 - Math.PI / 2;
    context.fillText(label, cx + Math.cos(angle) * 100, cy + Math.sin(angle) * 100 + 11);
  }
  context.textAlign = "left";
}

/**
 * Draw a card's text and pictures at `t` seconds into its entrance, over a
 * backdrop already on the canvas. Past about four seconds everything has
 * arrived; a still image is drawn at a large `t`.
 */
export function drawShareCard(context: CanvasRenderingContext2D, scene: CardScene, t: number) {
  const { card, summary, covers } = scene;
  const palette = PALETTES[scene.palette].map(cssColour);
  const bright = palette[2];
  shade(context);
  context.textBaseline = "alphabetic";
  context.textAlign = "left";

  // Signed at the foot of every card.
  enter(context, t, 0.1, () => {
    context.font = `500 30px ${MONO}`;
    context.fillStyle = INK_SOFT;
    context.fillText(fit(context, `${scene.username} · OperaLibre Wrapped ${summary.year}`, WIDTH), LEFT, CARD_HEIGHT - 110);
  });

  switch (card) {
    case "minutes": {
      const minutes = minutesOf(summary.totalSeconds);
      enter(context, t, 0.2, () => kicker(context, "Minutes listened", 660, bright));
      const counted = Math.round(minutes * easeOut((t - 0.4) / 2.2));
      const font = (size: number) => `italic 900 ${size}px ${SERIF}`;
      context.font = font(340);
      const widest = wholeNumber(minutes);
      let size = 340;
      while (size > 120 && context.measureText(widest).width > WIDTH) {
        size -= 10;
        context.font = font(size);
      }
      enter(context, t, 0.4, () => {
        context.font = font(size);
        context.fillStyle = INK;
        context.fillText(wholeNumber(counted), LEFT - 6, 680 + size * 0.95);
      }, 0.5);
      let y = 680 + size * 0.95 + 120;
      const comparison = minutesComparison(summary.totalSeconds);
      if (comparison) {
        context.font = `500 56px ${SERIF}`;
        const lines = wrap(context, comparison, WIDTH, 3);
        enter(context, t, 2.2, () => {
          context.font = `500 56px ${SERIF}`;
          context.fillStyle = INK;
          lines.forEach((line, index) => context.fillText(line, LEFT, y + index * 70));
        });
        y += lines.length * 70 + 40;
      }
      if (summary.activeDays >= 2) {
        enter(context, t, 2.7, () => {
          context.font = `500 34px ${MONO}`;
          context.fillStyle = INK_SOFT;
          const streak = summary.longestStreakDays >= 2 ? ` · ${summary.longestStreakDays}-day best streak` : "";
          context.fillText(fit(context, `${summary.activeDays} days listening${streak}`, WIDTH), LEFT, y);
        });
      }
      break;
    }
    case "book": {
      const pick = bookOfTheYear(summary);
      if (!pick) break;
      const book = pick.book;
      const size = 720;
      const grow = easeOut((t - 0.15) / 1);
      if (grow > 0) {
        context.save();
        context.globalAlpha = grow;
        const scale = 0.85 + 0.15 * grow;
        context.translate(CARD_WIDTH / 2, 240 + size / 2);
        context.scale(scale, scale);
        context.rotate((1 - grow) * -0.06);
        drawCover(context, covers.get(book.bookId), -size / 2, -size / 2, size, palette, book.title);
        context.restore();
      }
      let y = 240 + size + 140;
      enter(context, t, 0.9, () => kicker(context, bookOfTheYearKicker(pick), y, bright));
      y += 30;
      const titleFont = (fontSize: number) => `italic 800 ${fontSize}px ${SERIF}`;
      const titleSize = fitSize(context, book.title, titleFont, 92, 52, 3);
      context.font = titleFont(titleSize);
      const lines = wrap(context, book.title, WIDTH, 3);
      enter(context, t, 1.1, () => {
        context.font = titleFont(titleSize);
        context.fillStyle = INK;
        lines.forEach((line, index) => context.fillText(line, LEFT, y + titleSize * (index + 1)));
      });
      y += titleSize * lines.length + 30;
      if (book.author) {
        const at = y + 46;
        enter(context, t, 1.4, () => {
          context.font = `500 46px ${SERIF}`;
          context.fillStyle = INK_SOFT;
          context.fillText(fit(context, book.author ?? "", WIDTH), LEFT, at);
        });
        y += 70;
      }
      enter(context, t, 1.7, () => {
        context.font = `500 34px ${MONO}`;
        context.fillStyle = INK_SOFT;
        context.fillText(fit(context, bookOfTheYearStats(pick).join(" · "), WIDTH), LEFT, y + 50);
      });
      break;
    }
    case "topBooks": {
      enter(context, t, 0.2, () => kicker(context, `My ${summary.year} in books`, 330, bright));
      enter(context, t, 0.35, () => {
        context.font = `italic 900 130px ${SERIF}`;
        context.fillStyle = INK;
        context.fillText("Top books", LEFT - 4, 470);
      });
      summary.topBooks.slice(0, 5).forEach((book, index) => {
        const y = 560 + index * 228;
        enter(context, t, 0.7 + index * 0.25, () => {
          context.font = `italic 900 110px ${SERIF}`;
          context.fillStyle = bright;
          context.fillText(String(index + 1), LEFT, y + 140);
          drawCover(context, covers.get(book.bookId), LEFT + 110, y, 190, palette, book.title);
          const textLeft = LEFT + 340;
          const textWidth = RIGHT - textLeft;
          context.fillStyle = INK;
          context.font = `700 50px ${SERIF}`;
          const title = wrap(context, book.title, textWidth, 2);
          title.forEach((line, row) => context.fillText(line, textLeft, y + 62 + row * 56));
          context.font = `500 30px ${MONO}`;
          context.fillStyle = INK_SOFT;
          const detail = [book.author, durationLabel(book.seconds)].filter(Boolean).join(" · ");
          context.fillText(fit(context, detail, textWidth), textLeft, y + 62 + title.length * 56 + 14);
        }, 0.6);
      });
      break;
    }
    case "genre": {
      const themes = namedGenreThemes(summary);
      const top = themes[0];
      if (!top) break;
      const look = GENRE_THEMES[top.theme];
      enter(context, t, 0.15, () => kicker(context, "My genre of the year", 720, bright));
      const after = genreTitle(context, top.theme, 760, t, bright, palette[1]);
      context.font = `500 58px ${SERIF}`;
      const lines = wrap(context, look.line, WIDTH, 3);
      enter(context, t, 1.6, () => {
        context.font = `500 58px ${SERIF}`;
        context.fillStyle = INK;
        lines.forEach((line, index) => context.fillText(line, LEFT, after + 40 + index * 72));
      });
      const y = after + 40 + lines.length * 72 + 30;
      enter(context, t, 2.1, () => {
        context.font = `500 34px ${MONO}`;
        context.fillStyle = INK_SOFT;
        context.fillText(fit(context, `${durationLabel(top.seconds)} of it, across ${top.books} book${top.books === 1 ? "" : "s"}`, WIDTH), LEFT, y);
        const others = themes.slice(1, 4).map((entry) => GENRE_THEMES[entry.theme].label.toLowerCase());
        if (others.length) {
          const rest = wrap(context, `Then ${others.join(", ")}.`, WIDTH, 2);
          rest.forEach((line, index) => context.fillText(line, LEFT, y + 52 + index * 46));
        }
      });
      break;
    }
    case "persona": {
      const persona = listeningPersona(summary.hourSeconds);
      if (!persona) break;
      enter(context, t, 0.2, () => kicker(context, "My listening type", 330, bright));
      const font = (size: number) => `italic 800 ${size}px ${SERIF}`;
      const size = fitSize(context, persona.name, font, 150, 80, 2);
      context.font = font(size);
      const name = wrap(context, persona.name, WIDTH, 2);
      enter(context, t, 0.4, () => {
        context.font = font(size);
        context.fillStyle = INK;
        name.forEach((line, index) => context.fillText(line, LEFT - 4, 360 + size * (index + 1)));
      });
      const lineTop = 360 + size * name.length + 80;
      context.font = `500 50px ${SERIF}`;
      const line = wrap(context, persona.line, WIDTH, 3);
      enter(context, t, 0.9, () => {
        context.font = `500 50px ${SERIF}`;
        context.fillStyle = INK_SOFT;
        line.forEach((entry, index) => context.fillText(entry, LEFT, lineTop + index * 64));
      });
      persona24(context, summary.hourSeconds, t, bright);
      enter(context, t, 2.2, () => {
        context.font = `500 34px ${MONO}`;
        context.fillStyle = INK;
        context.textAlign = "center";
        context.fillText(`Peak hour: ${hourLabel(persona.peakHour)}`, CARD_WIDTH / 2, 1690);
        context.textAlign = "left";
      });
      break;
    }
    default: {
      enter(context, t, 0.1, () => kicker(context, "My year in audiobooks", 300, bright));
      enter(context, t, 0.25, () => {
        context.font = `italic 900 280px ${SERIF}`;
        context.fillStyle = INK;
        context.fillText(String(summary.year), LEFT - 12, 560);
      });
      let y = 720;
      const stat = (label: string, value: string, x: number, at: number, delay: number, width: number) =>
        enter(context, t, delay, () => {
          context.font = `500 30px ${MONO}`;
          context.fillStyle = bright;
          context.fillText(label.toUpperCase(), x, at);
          context.font = `800 96px ${SERIF}`;
          context.fillStyle = INK;
          context.fillText(fit(context, value, width), x, at + 100);
        });
      const half = WIDTH / 2;
      const minutes = Math.round(minutesOf(summary.totalSeconds) * easeOut((t - 0.5) / 1.8));
      stat("Minutes", wholeNumber(minutes), LEFT, y, 0.5, half - 20);
      stat("Books finished", String(summary.finished.length), LEFT + half, y, 0.7, half - 20);
      y += 200;
      const persona = listeningPersona(summary.hourSeconds);
      const facts: [string, string][] = [];
      if (summary.topAuthors[0]) facts.push(["Top author", summary.topAuthors[0].name]);
      const genre = topGenreLabel(summary);
      if (genre) facts.push(["Top genre", genre]);
      if (persona) facts.push(["Listening type", persona.name]);
      facts.forEach(([label, value], index) => {
        const at = y;
        enter(context, t, 0.9 + index * 0.2, () => {
          context.font = `500 30px ${MONO}`;
          context.fillStyle = bright;
          context.fillText(label.toUpperCase(), LEFT, at);
          context.font = `700 64px ${SERIF}`;
          context.fillStyle = INK;
          context.fillText(fit(context, value, WIDTH), LEFT, at + 74);
        });
        y += 150;
      });
      const ranked = rankedBooks(summary);
      if (ranked.length > 1 && y < CARD_HEIGHT - 400) {
        const at = y;
        enter(context, t, 1.6, () => {
          context.font = `500 30px ${MONO}`;
          context.fillStyle = bright;
          context.fillText("TOP BOOKS", LEFT, at);
          context.font = `600 44px ${SERIF}`;
          context.fillStyle = INK;
          ranked.slice(0, 5).forEach((book, index) => {
            const line = at + 64 + index * 60;
            if (line < CARD_HEIGHT - 190) context.fillText(fit(context, `${index + 1}. ${book.title}`, WIDTH), LEFT, line);
          });
        });
      }
    }
  }
}

/** Fonts the cards draw with; a canvas does not wait for them on its own. */
export async function loadCardFonts() {
  if (!document.fonts?.load) return;
  await Promise.all([
    `italic 900 100px ${SERIF}`,
    `italic 300 100px ${SERIF}`,
    `800 100px ${SERIF}`,
    `500 100px ${SERIF}`,
    `500 30px ${MONO}`,
    `700 30px ${MONO}`
  ].map((font) => document.fonts.load(font).catch(() => undefined)));
}

/** The video formats this browser can record, best first; null when it cannot. */
export function videoRecordingType(withAudio: boolean): string | null {
  if (typeof MediaRecorder === "undefined" || typeof HTMLCanvasElement === "undefined") return null;
  if (typeof HTMLCanvasElement.prototype.captureStream !== "function") return null;
  const candidates = withAudio
    ? ["video/mp4;codecs=avc1,mp4a.40.2", "video/mp4", "video/webm;codecs=vp9,opus", "video/webm;codecs=vp8,opus", "video/webm"]
    : ["video/mp4;codecs=avc1", "video/mp4", "video/webm;codecs=vp9", "video/webm"];
  return candidates.find((type) => MediaRecorder.isTypeSupported(type)) ?? null;
}
