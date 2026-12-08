// The year in review: the server's summary, which slides it can support, and
// the words each slide uses. Kept free of React and WebGL so it can be tested.

import type { BookRating } from "./api";
import { RATING_LABELS } from "./bookRating.ts";

export type WrappedBook = {
  bookId: string;
  title: string;
  author?: string;
  narrator?: string;
  coverArtUrl?: string;
  seconds: number;
  sessions: number;
  finished: boolean;
};

/** A book ranked by pull, with the figures behind the rank. */
export type WrappedPullBook = WrappedBook & {
  /** Calendar days from the first sitting of this read to its finish or latest sitting. */
  days: number;
  /** Days in that stretch with any listening to it. */
  activeDays: number;
  heardSeconds: number;
  finishedOn?: string;
  /** The listener's own rating. Missing on older servers and unrated books. */
  rating?: BookRating;
  /** Clips saved from it. */
  clips?: number;
  /** Went straight on to the next book in its series. */
  sequel?: boolean;
};

export type WrappedFastFinish = {
  bookId: string;
  title: string;
  author?: string;
  coverArtUrl?: string;
  durationSeconds: number;
  days: number;
  finishedOn: string;
};

export type WrappedName = { name: string; seconds: number; books: number };

export type WrappedFinish = {
  bookId: string;
  title: string;
  author?: string;
  coverArtUrl?: string;
  finishedOn: string;
  durationSeconds?: number;
};

export type WrappedSession = { bookId: string; title: string; date: string; seconds: number };

export type WrappedSummary = {
  year: number;
  availableYears: number[];
  firstDay?: string;
  detailsSince?: string;
  totalSeconds: number;
  activeDays: number;
  longestStreakDays: number;
  biggestDay?: { date: string; seconds: number };
  monthSeconds: number[];
  weekdaySeconds: number[];
  hourSeconds: number[];
  sessionCount: number;
  longestSession?: WrappedSession;
  firstListen?: WrappedSession;
  distinctBooks: number;
  distinctAuthors: number;
  /** Most hours first, which long books lead by length alone. */
  topBooks: WrappedBook[];
  /** Most pull first. Missing on older servers, empty when too few books qualify. */
  pullBooks?: WrappedPullBook[];
  fastestFinish?: WrappedFastFinish;
  topAuthors: WrappedName[];
  topNarrators: WrappedName[];
  topGenres: WrappedName[];
  /** Listening sorted into broad themes, most first. Missing on older servers. */
  genreThemes?: WrappedGenreTheme[];
  finished: WrappedFinish[];
  rereads: number;
  speed?: { average: number; savedSeconds: number; measuredSeconds: number };
};

/** Shader scenes, in the order the fragment shader numbers them. */
export const SCENES = {
  nebula: 0,
  tunnel: 1,
  cover: 2,
  blobs: 3,
  rays: 4,
  horizon: 5,
  cells: 6,
  warp: 7,
  aurora: 8,
  fog: 9,
  hearts: 10,
  rain: 11,
  map: 12,
  confetti: 13
} as const;
export type SceneName = keyof typeof SCENES;

/** Three colours per slide: deep, mid, bright. Linear 0..1 RGB. */
export type Palette = [[number, number, number], [number, number, number], [number, number, number]];

const hex = (value: string): [number, number, number] => [
  parseInt(value.slice(1, 3), 16) / 255,
  parseInt(value.slice(3, 5), 16) / 255,
  parseInt(value.slice(5, 7), 16) / 255
];
const palette = (deep: string, mid: string, bright: string): Palette => [hex(deep), hex(mid), hex(bright)];

export const PALETTES = {
  ember: palette("#1a0610", "#e2412e", "#ffc857"),
  lagoon: palette("#03141f", "#0f8b8d", "#c6ff7a"),
  orchid: palette("#12051f", "#b4369c", "#ffd1e8"),
  citrus: palette("#1d1200", "#ff7b00", "#fff15c"),
  ink: palette("#050816", "#3047ff", "#9ef0ff"),
  moss: palette("#07140a", "#3f9b3a", "#f4e04d"),
  dusk: palette("#160b1e", "#ff5d73", "#7ce0ff"),
  // One per genre theme.
  neon: palette("#05030f", "#7b2cff", "#2de2e6"),
  emerald: palette("#030a16", "#17a67f", "#f5d76e"),
  blood: palette("#050203", "#8a0b12", "#e8e0d0"),
  rose: palette("#1a0510", "#e0447a", "#ffd6e0"),
  noir: palette("#03050a", "#2c3e66", "#f2c14e"),
  sepia: palette("#140c05", "#8a5a2b", "#f1d9a8"),
  candy: palette("#16062c", "#ff4fa3", "#ffe14d"),
  canyon: palette("#0e0401", "#6e2205", "#f29a45"),
  plum: palette("#0b0812", "#54417f", "#e8d9c4"),
  blueprint: palette("#020b17", "#144391", "#bfe0ff")
} satisfies Record<string, Palette>;
export type PaletteName = keyof typeof PALETTES;

/** A palette colour as a CSS colour. */
export function cssColour([r, g, b]: [number, number, number]): string {
  return `rgb(${Math.round(r * 255)} ${Math.round(g * 255)} ${Math.round(b * 255)})`;
}

export function prefersReducedMotion(): boolean {
  return typeof window !== "undefined" && window.matchMedia?.("(prefers-reduced-motion: reduce)").matches === true;
}

export type WrappedSlideKind =
  | "intro"
  | "empty"
  | "minutes"
  | "topBook"
  | "pullBooks"
  | "topBooks"
  | "fastest"
  | "author"
  | "narrator"
  | "genres"
  | "clock"
  | "rhythm"
  | "speed"
  | "finished"
  | "summary";

export type GenreThemeName =
  | "scifi" | "fantasy" | "horror" | "romance" | "mystery"
  | "history" | "comedy" | "adventure" | "literary" | "nonfiction";

export type WrappedGenreTheme = { theme: string; seconds: number; books: number };

/** How each genre theme looks and what the slide says about it. */
export const GENRE_THEMES: Record<GenreThemeName, { label: string; line: string; scene: SceneName; palette: PaletteName }> = {
  scifi: { label: "Science fiction", line: "Other worlds, other futures.", scene: "warp", palette: "neon" },
  fantasy: { label: "Fantasy", line: "Maps at the front, magic by the end.", scene: "aurora", palette: "emerald" },
  horror: { label: "Horror", line: "You listened with the lights on. Probably.", scene: "fog", palette: "blood" },
  romance: { label: "Romance", line: "Slow burns, longing looks and happy endings.", scene: "hearts", palette: "rose" },
  mystery: { label: "Mystery & thrillers", line: "Clues, suspects and one more chapter.", scene: "rain", palette: "noir" },
  history: { label: "History", line: "The past, told well.", scene: "map", palette: "sepia" },
  comedy: { label: "Comedy", line: "Laughing out loud in public, earbuds in.", scene: "confetti", palette: "candy" },
  adventure: { label: "Adventure", line: "Quests, chases and close calls.", scene: "rays", palette: "canyon" },
  literary: { label: "Literary fiction", line: "Sentences worth slowing down for.", scene: "nebula", palette: "plum" },
  nonfiction: { label: "Nonfiction", line: "You listened to learn.", scene: "cells", palette: "blueprint" }
};

export const isGenreTheme = (theme: string): theme is GenreThemeName => Object.prototype.hasOwnProperty.call(GENRE_THEMES, theme);

/** Ten minutes in a theme before it can be someone's genre of the year. */
const MIN_THEME_SECONDS = 600;

/** The themes worth naming, most listened first. */
export function namedGenreThemes(summary: WrappedSummary): (WrappedGenreTheme & { theme: GenreThemeName })[] {
  return (summary.genreThemes ?? []).filter(
    (entry): entry is WrappedGenreTheme & { theme: GenreThemeName } => isGenreTheme(entry.theme) && entry.seconds >= MIN_THEME_SECONDS
  );
}

/** The genre to name on the summary: the theme when there is one, else the top tag. */
export function topGenreLabel(summary: WrappedSummary): string | null {
  const theme = namedGenreThemes(summary)[0];
  return theme ? GENRE_THEMES[theme.theme].label : summary.topGenres[0]?.name ?? null;
}

export type WrappedSlide = {
  kind: WrappedSlideKind;
  /** The genre theme a genres slide is dressed in. */
  theme?: GenreThemeName;
  scene: SceneName;
  palette: PaletteName;
  /** How long the slide plays before advancing, in milliseconds. */
  duration: number;
};

const slide = (kind: WrappedSlideKind, scene: SceneName, palette: PaletteName, duration = 7000): WrappedSlide =>
  ({ kind, scene, palette, duration });

/** At least a minute of listening before there is a year to talk about. */
export function hasYear(summary: WrappedSummary): boolean {
  return summary.totalSeconds >= 60 || summary.sessionCount > 0 || summary.finished.length > 0;
}

/**
 * The slides this year's data can carry. Each one has a floor: a slide built
 * on one data point reads as a bug, so it is left out instead.
 */
export function wrappedSlides(summary: WrappedSummary): WrappedSlide[] {
  if (!hasYear(summary)) return [slide("intro", "nebula", "ink", 4500), slide("empty", "blobs", "dusk", 9000)];
  const slides: WrappedSlide[] = [slide("intro", "nebula", "ember", 5000)];
  if (summary.totalSeconds >= 60) slides.push(slide("minutes", "tunnel", "citrus"));
  if (bookOfTheYear(summary)) slides.push(slide("topBook", "cover", "orchid", 8000));
  if ((summary.pullBooks?.length ?? 0) >= 3) slides.push(slide("pullBooks", "rays", "orchid", 9000));
  if (summary.topBooks.length >= 3) slides.push(slide("topBooks", "cells", "lagoon", 8000));
  if (fastestFinishWorthASlide(summary)) slides.push(slide("fastest", "warp", "citrus"));
  if (summary.topAuthors[0]) slides.push(slide("author", "blobs", "dusk"));
  if (summary.topNarrators[0] && summary.topNarrators[0].name !== summary.topAuthors[0]?.name) {
    slides.push(slide("narrator", "nebula", "moss"));
  }
  const genre = namedGenreThemes(summary)[0];
  if (genre) {
    const look = GENRE_THEMES[genre.theme];
    slides.push({ ...slide("genres", look.scene, look.palette, 9000), theme: genre.theme });
  } else if (summary.topGenres.length >= 2) {
    slides.push(slide("genres", "cells", "orchid"));
  }
  if (summary.sessionCount >= 3 && sum(summary.hourSeconds) > 0) slides.push(slide("clock", "rays", "ink", 8000));
  if (summary.activeDays >= 2) slides.push(slide("rhythm", "horizon", "ember", 8000));
  if (summary.speed && Math.abs(summary.speed.savedSeconds) >= 600) slides.push(slide("speed", "tunnel", "lagoon"));
  if (summary.finished.length > 0) slides.push(slide("finished", "cover", "citrus", 9000));
  slides.push(slide("summary", "nebula", "dusk", 15000));
  return slides;
}

export type BookOfTheYear = { book: WrappedBook; pull: WrappedPullBook | null };

/**
 * The book the year is told around: the one with the most pull, or, when the
 * server has no pull ranking, the one with the most hours, which is then
 * called what it is.
 */
export function bookOfTheYear(summary: WrappedSummary): BookOfTheYear | null {
  const pull = summary.pullBooks?.[0];
  if (pull) return { book: pull, pull };
  const top = summary.topBooks[0];
  return top ? { book: top, pull: null } : null;
}

export function bookOfTheYearKicker(pick: BookOfTheYear): string {
  return pick.pull ? "The one you couldn't put down" : "Your most-played book";
}

/** The ranked books the summary lists: by pull when there is a ranking, else by hours. */
export function rankedBooks(summary: WrappedSummary): WrappedBook[] {
  return summary.pullBooks?.length ? summary.pullBooks : summary.topBooks;
}

const plural = (count: number, word: string) => `${count} ${word}${count === 1 ? "" : "s"}`;

/** What backs up the pick: "8 hr over 2 days", "played 2 of 2 days", "Finished". */
export function bookOfTheYearStats(pick: BookOfTheYear): string[] {
  const { book, pull } = pick;
  if (!pull) return [durationLabel(book.seconds), plural(book.sessions, "sitting"), ...(book.finished ? ["Finished"] : [])];
  const stats = pull.days <= 1
    ? [`${durationLabel(pull.heardSeconds)} in one day`]
    : [`${durationLabel(pull.heardSeconds)} over ${plural(pull.days, "day")}`, `played ${pull.activeDays} of ${pull.days} days`];
  if (pull.finishedOn) stats.push("Finished");
  return [...pullTags(pull), ...stats];
}


/** What the listener did that says more than hours: "Loved it", "3 clips", "Then the sequel". */
export function pullTags(pull: WrappedPullBook): string[] {
  const tags: string[] = [];
  // A thumbs down is not something to celebrate in the year in review.
  if (pull.rating && pull.rating !== "fine") tags.push(RATING_LABELS[pull.rating]);
  if (pull.clips) tags.push(plural(pull.clips, "clip"));
  if (pull.sequel) tags.push("Then the sequel");
  return tags;
}

/** One line under a book in the pull list. */
export function pullLine(pull: WrappedPullBook): string {
  const pace = pull.days <= 1 ? "in one day" : `over ${plural(pull.days, "day")}`;
  return [`${durationLabel(pull.heardSeconds)} ${pace}`, ...pullTags(pull)].join(" · ");
}

/** A quick finish gets a slide of its own when it is not the book of the year already. */
export function fastestFinishWorthASlide(summary: WrappedSummary): WrappedFastFinish | null {
  const fastest = summary.fastestFinish;
  if (!fastest || fastest.days > 7) return null;
  return bookOfTheYear(summary)?.book.bookId === fastest.bookId ? null : fastest;
}

export function fastestFinishLine(fastest: WrappedFastFinish): string {
  return fastest.days <= 1
    ? `${durationLabel(fastest.durationSeconds)} of book in a single day.`
    : `${durationLabel(fastest.durationSeconds)} of book in ${plural(fastest.days, "day")}.`;
}

export function sum(values: number[]): number {
  return values.reduce((total, value) => total + value, 0);
}

export type Persona = { name: string; line: string; peakHour: number };

const PERSONAS: { name: string; line: string; hours: number[] }[] = [
  { name: "Night Owl", line: "Most of your listening happened after 10 pm.", hours: [22, 23, 0, 1, 2, 3, 4] },
  { name: "Early Riser", line: "You pressed play before most people's alarms.", hours: [5, 6, 7, 8] },
  { name: "Daytime Drifter", line: "Books kept you company through the working day.", hours: [9, 10, 11, 12, 13, 14, 15, 16] },
  { name: "Evening Unwinder", line: "Dinner done, chapter on. Evenings were yours.", hours: [17, 18, 19, 20, 21] }
];

/** Which part of the day held the most listening, and its busiest hour. */
export function listeningPersona(hourSeconds: number[]): Persona | null {
  const total = sum(hourSeconds);
  if (total <= 0) return null;
  let best = PERSONAS[0];
  let bestSeconds = -1;
  for (const persona of PERSONAS) {
    const seconds = sum(persona.hours.map((hour) => hourSeconds[hour] ?? 0));
    if (seconds > bestSeconds) {
      best = persona;
      bestSeconds = seconds;
    }
  }
  const peakHour = hourSeconds.reduce((peak, seconds, hour) => (seconds > hourSeconds[peak] ? hour : peak), 0);
  return { name: best.name, line: best.line, peakHour };
}

export function hourLabel(hour: number): string {
  const suffix = hour < 12 ? "am" : "pm";
  const twelve = hour % 12 === 0 ? 12 : hour % 12;
  return `${twelve} ${suffix}`;
}

const WEEKDAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

export function favoriteWeekday(weekdaySeconds: number[]): string | null {
  if (sum(weekdaySeconds) <= 0) return null;
  const index = weekdaySeconds.reduce((best, seconds, day) => (seconds > weekdaySeconds[best] ? day : best), 0);
  return WEEKDAYS[index];
}

export function biggestMonth(monthSeconds: number[]): string | null {
  if (sum(monthSeconds) <= 0) return null;
  const index = monthSeconds.reduce((best, seconds, month) => (seconds > monthSeconds[best] ? month : best), 0);
  return MONTHS[index];
}

export const MONTH_INITIALS = MONTHS.map((month) => month[0]);

/** A whole number with thousands separators. */
export function wholeNumber(value: number): string {
  return Math.round(value).toLocaleString("en-US");
}

export function minutesOf(seconds: number): number {
  return Math.round(seconds / 60);
}

/** "3 hr 20 min", "45 min", "1 hr". */
export function durationLabel(seconds: number): string {
  const minutes = Math.max(0, Math.round(seconds / 60));
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  return rest ? `${hours} hr ${rest} min` : `${hours} hr`;
}

/** Something the size of the year's listening, to make the number land. */
export function minutesComparison(seconds: number): string | null {
  const hours = seconds / 3600;
  if (hours < 1) return null;
  const days = hours / 24;
  if (days >= 2) return `That's ${days.toFixed(1)} full days with something in your ears.`;
  if (hours >= 14) return `That's longer than a flight from London to Tokyo.`;
  const films = Math.floor(hours / 2);
  if (films >= 1) return `About ${films} feature film${films === 1 ? "" : "s"} worth of story.`;
  return `A proper sitting. Not bad at all.`;
}

/** "since May 22" for a day after the first week of the year. */
function sinceLabel(day: string | undefined, year: number): string | null {
  if (!day || !day.startsWith(String(year))) return null;
  const date = new Date(`${day}T00:00:00`);
  if (Number.isNaN(date.getTime()) || (date.getMonth() === 0 && date.getDate() <= 7)) return null;
  return `since ${MONTHS[date.getMonth()].slice(0, 3)} ${date.getDate()}`;
}

/** "since May 22" when measuring began after the first week of the year. */
export function measuredSinceLabel(summary: WrappedSummary): string | null {
  return sinceLabel(summary.firstDay, summary.year);
}

/** Slides built from the session and completion log rather than day totals. */
export const DETAIL_SLIDES = new Set<WrappedSlideKind>([
  "topBook", "pullBooks", "topBooks", "fastest", "author", "narrator", "genres", "clock", "speed", "finished", "summary"
]);

/**
 * Said under book-level slides when the session log starts more than a week
 * after the day totals do, so a short book list does not read as a bug.
 */
export function detailsNote(summary: WrappedSummary): string | null {
  const since = sinceLabel(summary.detailsSince, summary.year);
  if (!since || !summary.detailsSince) return null;
  const first = summary.firstDay ? new Date(`${summary.firstDay}T00:00:00`).getTime() : -Infinity;
  const details = new Date(`${summary.detailsSince}T00:00:00`).getTime();
  if (details - first <= 7 * 86_400_000) return null;
  return `Book-by-book details are recorded ${since}.`;
}

/** The most covers the finished-books wall shows: four rows on a phone. */
export const FINISHED_WALL_LIMIT = 20;

/**
 * The covers for the finished-books wall, most recent last. Every finished book
 * gets a cover while they fit; past the limit the last tile counts the rest, so
 * the wall always adds up to the number above it.
 */
export function finishedWall(finished: WrappedFinish[], limit = FINISHED_WALL_LIMIT): { books: WrappedFinish[]; more: number } {
  if (finished.length <= limit) return { books: finished, more: 0 };
  const shown = limit - 1;
  return { books: finished.slice(-shown), more: finished.length - shown };
}

export function shortDate(ymd: string): string {
  const date = new Date(`${ymd}T00:00:00`);
  if (Number.isNaN(date.getTime())) return ymd;
  return `${MONTHS[date.getMonth()]} ${date.getDate()}`;
}

/** Up to ten books ranked by pull, led by a short binge rather than the longest listen. */
function demoPullBooks(
  books: { id: string; title: string; author: string | null; narrator: string | null; coverArtUrl: string | null }[],
  topBooks: WrappedBook[],
  year: number
): WrappedPullBook[] {
  const order = [2, 0, 3, 1, 4, 5, 6, 7, 8, 9].filter((index) => books[index]);
  return order.map((index, rank) => {
    const book = books[index];
    const heardSeconds = topBooks[index]?.seconds ?? (10 - rank) * 3600;
    return {
      bookId: book.id,
      title: book.title,
      author: book.author ?? undefined,
      narrator: book.narrator ?? undefined,
      coverArtUrl: book.coverArtUrl ?? undefined,
      seconds: heardSeconds,
      sessions: 12 - rank,
      finished: true,
      days: 3 + rank * 2,
      activeDays: 3 + rank,
      heardSeconds,
      finishedOn: `${year}-${String(rank + 2).padStart(2, "0")}-14`,
      rating: rank === 0 ? "loved" : rank === 4 ? "liked" : undefined,
      clips: rank === 1 ? 2 : 0,
      sequel: rank === 2
    };
  });
}

/** A plausible year for the demo library, built from its own titles. */
export function demoWrapped(
  books: { id: string; title: string; author: string | null; narrator: string | null; coverArtUrl: string | null; genres: string[] }[],
  year: number
): WrappedSummary {
  const picks = books.slice(0, 5);
  const weights = [0.34, 0.24, 0.18, 0.14, 0.1];
  const totalSeconds = 412_380;
  const hourShape = [3, 2, 1, 0, 0, 0, 1, 6, 9, 4, 3, 3, 5, 4, 3, 3, 5, 9, 7, 6, 8, 11, 12, 7];
  const shapeTotal = sum(hourShape);
  const topBooks: WrappedBook[] = picks.map((book, index) => ({
    bookId: book.id,
    title: book.title,
    author: book.author ?? undefined,
    narrator: book.narrator ?? undefined,
    coverArtUrl: book.coverArtUrl ?? undefined,
    seconds: totalSeconds * weights[index],
    sessions: 40 - index * 6,
    finished: index < 3
  }));
  const tally = (pick: (book: (typeof picks)[number]) => string[]) => {
    const map = new Map<string, WrappedName>();
    picks.forEach((book, index) => {
      for (const name of pick(book)) {
        const entry = map.get(name) ?? { name, seconds: 0, books: 0 };
        entry.seconds += totalSeconds * weights[index];
        entry.books += 1;
        map.set(name, entry);
      }
    });
    return [...map.values()].sort((a, b) => b.seconds - a.seconds).slice(0, 5);
  };
  return {
    year,
    availableYears: [year],
    firstDay: `${year}-01-03`,
    totalSeconds,
    activeDays: 211,
    longestStreakDays: 23,
    biggestDay: { date: `${year}-07-19`, seconds: 6 * 3600 + 12 * 60 },
    monthSeconds: [6, 5, 7, 8, 9, 10, 14, 12, 8, 7, 8, 6].map((share) => (share / 100) * totalSeconds),
    weekdaySeconds: [12, 11, 13, 12, 14, 20, 18].map((share) => (share / 100) * totalSeconds),
    hourSeconds: hourShape.map((share) => (share / shapeTotal) * totalSeconds),
    sessionCount: 386,
    longestSession: picks[0] ? { bookId: picks[0].id, title: picks[0].title, date: `${year}-07-19`, seconds: 4 * 3600 + 5 * 60 } : undefined,
    firstListen: picks[1] ? { bookId: picks[1].id, title: picks[1].title, date: `${year}-01-03`, seconds: 1800 } : undefined,
    distinctBooks: Math.max(picks.length, 14),
    distinctAuthors: Math.max(picks.length, 9),
    topBooks,
    // The book with the most hours is not the one that pulled hardest.
    pullBooks: demoPullBooks(books, topBooks, year),
    fastestFinish: picks[1] ? {
      bookId: picks[1].id,
      title: picks[1].title,
      author: picks[1].author ?? undefined,
      coverArtUrl: picks[1].coverArtUrl ?? undefined,
      durationSeconds: 11 * 3600 + 20 * 60,
      days: 2,
      finishedOn: `${year}-05-14`
    } : undefined,
    topAuthors: tally((book) => (book.author ? [book.author] : [])),
    topNarrators: tally((book) => (book.narrator ? [book.narrator] : [])),
    topGenres: tally((book) => book.genres),
    genreThemes: [
      { theme: "fantasy", seconds: totalSeconds * 0.38, books: 6 },
      { theme: "mystery", seconds: totalSeconds * 0.22, books: 4 },
      { theme: "literary", seconds: totalSeconds * 0.12, books: 3 }
    ],
    finished: picks.slice(0, 3).map((book, index) => ({
      bookId: book.id,
      title: book.title,
      author: book.author ?? undefined,
      coverArtUrl: book.coverArtUrl ?? undefined,
      finishedOn: `${year}-0${index * 3 + 2}-14`
    })),
    rereads: 0,
    speed: { average: 1.35, savedSeconds: 98_000, measuredSeconds: 380_000 }
  };
}

/**
 * The switch for Wrapped. When false, nothing of it shows: no launch
 * invitation, no Ledger card, whatever the date. Set it to false and ship an
 * update to take Wrapped away between seasons; set it back to true for the
 * next one.
 */
export const WRAPPED_ENABLED = true;

/**
 * When Wrapped is on offer, as month-day pairs. It opens on `opens` and is
 * gone from `closes` on, which falls in the following year when it is
 * earlier in the calendar. Change these two to move the season; the launch
 * invitation and the Ledger card both follow them.
 */
export const WRAPPED_SEASON = { opens: { month: 12, day: 1 }, closes: { month: 1, day: 1 } };

/**
 * The year being wrapped if Wrapped is switched on and `now` falls inside the
 * season, otherwise null.
 */
export function wrappedSeasonYear(now: Date, season = WRAPPED_SEASON, enabled: boolean = WRAPPED_ENABLED): number | null {
  if (!enabled) return null;
  const wraps = season.closes.month < season.opens.month
    || (season.closes.month === season.opens.month && season.closes.day <= season.opens.day);
  for (const year of [now.getFullYear(), now.getFullYear() - 1]) {
    const opens = new Date(year, season.opens.month - 1, season.opens.day);
    const closes = new Date(year + (wraps ? 1 : 0), season.closes.month - 1, season.closes.day);
    if (now >= opens && now < closes) return year;
  }
  return null;
}

/** Where the launch invitation remembers it was answered, per server, account and year. */
export function wrappedInviteKey(serverKey: string, userId: string, year: number): string {
  return `operalibre.wrapped.invited.${serverKey}.${userId}.${year}`;
}
