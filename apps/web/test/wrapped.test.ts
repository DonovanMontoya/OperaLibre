import assert from "node:assert/strict";
import test from "node:test";
import {
  bookOfTheYear,
  bookOfTheYearKicker,
  bookOfTheYearStats,
  demoWrapped,
  pullLine,
  detailsNote,
  WRAPPED_SEASON,
  wrappedSeasonYear,
  durationLabel,
  favoriteWeekday,
  FINISHED_WALL_LIMIT,
  finishedWall,
  GENRE_THEMES,
  hourLabel,
  listeningPersona,
  measuredSinceLabel,
  minutesComparison,
  PALETTES,
  SCENES,
  topGenreLabel,
  wrappedSlides,
  type WrappedSummary
} from "../src/wrappedModel.ts";

const empty = (): WrappedSummary => ({
  year: 2026,
  availableYears: [],
  totalSeconds: 0,
  activeDays: 0,
  longestStreakDays: 0,
  monthSeconds: Array(12).fill(0),
  weekdaySeconds: Array(7).fill(0),
  hourSeconds: Array(24).fill(0),
  sessionCount: 0,
  distinctBooks: 0,
  distinctAuthors: 0,
  topBooks: [],
  topAuthors: [],
  topNarrators: [],
  topGenres: [],
  finished: [],
  rereads: 0
});

const book = (id: string) => ({ bookId: id, title: id, seconds: 3600, sessions: 2, finished: false });

test("a year with no listening gets the empty story and nothing else", () => {
  assert.deepEqual(wrappedSlides(empty()).map((slide) => slide.kind), ["intro", "empty"]);
});

test("slides appear only when their data clears the floor", () => {
  const summary = { ...empty(), totalSeconds: 7200, sessionCount: 1, topBooks: [book("a")] };
  const kinds = wrappedSlides(summary).map((slide) => slide.kind);
  assert.deepEqual(kinds, ["intro", "minutes", "topBook", "summary"]);
});

test("a full year plays every slide in order", () => {
  const summary = demoWrapped(
    ["a", "b", "c", "d", "e"].map((id, index) => ({
      id,
      title: id,
      author: `Author ${index}`,
      narrator: `Narrator ${index}`,
      coverArtUrl: null,
      genres: ["Fantasy", "Mystery"]
    })),
    2026
  );
  const kinds = wrappedSlides(summary).map((slide) => slide.kind);
  assert.deepEqual(kinds, [
    "intro", "minutes", "topBook", "pullBooks", "topBooks", "fastest", "author", "narrator", "genres",
    "clock", "rhythm", "speed", "finished", "summary"
  ]);
});

const pulled = (id: string, days: number, activeDays: number, heardSeconds: number, finishedOn?: string) => ({
  ...book(id), days, activeDays, heardSeconds, finishedOn
});

test("the book of the year is the one with the most pull, not the most hours", () => {
  const summary: WrappedSummary = {
    ...empty(),
    totalSeconds: 90_000,
    topBooks: [{ ...book("long"), seconds: 144_000 }, book("short")],
    pullBooks: [pulled("short", 2, 2, 28_800, "2026-03-04"), pulled("long", 118, 40, 144_000)]
  };
  const pick = bookOfTheYear(summary)!;
  assert.equal(pick.book.bookId, "short");
  assert.equal(bookOfTheYearKicker(pick), "The one you couldn't put down");
  assert.deepEqual(bookOfTheYearStats(pick), ["8 hr over 2 days", "played 2 of 2 days", "Finished"]);
});

test("a rating, clips and a sequel show beside the book that earned them", () => {
  const pick = { book: book("a"), pull: { ...pulled("a", 5, 4, 30_000, "2026-03-04"), rating: "loved" as const, clips: 2, sequel: true } };
  assert.deepEqual(bookOfTheYearStats(pick), [
    "Loved it", "2 clips", "Then the sequel", "8 hr 20 min over 5 days", "played 4 of 5 days", "Finished"
  ]);
  assert.equal(pullLine({ ...pulled("b", 1, 1, 7200), rating: "fine" }), "2 hr in one day");
});

test("without a pull ranking the hours leader is not called a favorite", () => {
  const summary: WrappedSummary = { ...empty(), totalSeconds: 7200, topBooks: [book("a")], pullBooks: [] };
  const pick = bookOfTheYear(summary)!;
  assert.equal(pick.book.bookId, "a");
  assert.equal(bookOfTheYearKicker(pick), "Your most-played book");
  assert.deepEqual(bookOfTheYearStats(pick), ["1 hr", "2 sittings"]);
});

test("a fastest finish gets its own slide only when it is quick and not already the pick", () => {
  const fastest = { bookId: "b", title: "b", durationSeconds: 36_000, days: 2, finishedOn: "2026-05-02" };
  const base: WrappedSummary = {
    ...empty(), totalSeconds: 90_000, topBooks: [book("a"), book("b")], pullBooks: [pulled("a", 3, 3, 9000)]
  };
  const kinds = (summary: WrappedSummary) => wrappedSlides(summary).map((slide) => slide.kind);
  assert.ok(kinds({ ...base, fastestFinish: fastest }).includes("fastest"));
  assert.ok(!kinds({ ...base, fastestFinish: { ...fastest, days: 12 } }).includes("fastest"));
  assert.ok(!kinds({ ...base, fastestFinish: { ...fastest, bookId: "a" } }).includes("fastest"));
});

test("the narrator slide is skipped when the author read their own book", () => {
  const same = [{ name: "Ann", seconds: 100, books: 1 }];
  const summary = { ...empty(), totalSeconds: 600, topAuthors: same, topNarrators: same };
  assert.ok(!wrappedSlides(summary).some((slide) => slide.kind === "narrator"));
});

test("a small speed difference is not worth a slide", () => {
  const summary = { ...empty(), totalSeconds: 600, speed: { average: 1.02, savedSeconds: 120, measuredSeconds: 6000 } };
  assert.ok(!wrappedSlides(summary).some((slide) => slide.kind === "speed"));
});

test("the persona follows where the hours fell", () => {
  const hours = Array(24).fill(0);
  hours[23] = 5000;
  hours[1] = 3000;
  hours[19] = 6000;
  const persona = listeningPersona(hours)!;
  assert.equal(persona.name, "Night Owl");
  assert.equal(persona.peakHour, 19);
  assert.equal(listeningPersona(Array(24).fill(0)), null);
});

test("labels read naturally", () => {
  assert.equal(hourLabel(0), "12 am");
  assert.equal(hourLabel(13), "1 pm");
  assert.equal(durationLabel(59 * 60), "59 min");
  assert.equal(durationLabel(3 * 3600 + 20 * 60), "3 hr 20 min");
  assert.equal(durationLabel(7200), "2 hr");
  assert.equal(favoriteWeekday([1, 2, 9, 0, 0, 0, 0]), "Wednesday");
  assert.equal(minutesComparison(30), null);
  assert.match(minutesComparison(3 * 86400)!, /3\.0 full days/);
});

test("a year that started being measured mid-year says so", () => {
  assert.equal(measuredSinceLabel({ ...empty(), firstDay: "2026-05-22" }), "since May 22");
  assert.equal(measuredSinceLabel({ ...empty(), firstDay: "2026-01-03" }), null);
  assert.equal(measuredSinceLabel(empty()), null);
});

test("book details that start well after the day totals are called out", () => {
  assert.equal(
    detailsNote({ ...empty(), firstDay: "2026-05-22", detailsSince: "2026-08-19" }),
    "Book-by-book details are recorded since Aug 19."
  );
  assert.equal(detailsNote({ ...empty(), firstDay: "2026-05-22", detailsSince: "2026-05-24" }), null);
  assert.equal(detailsNote({ ...empty(), firstDay: "2026-01-01", detailsSince: "2026-01-02" }), null);
});

test("the season runs from December 1 up to New Year's Day", () => {
  const at = (y: number, m: number, d: number, h = 12) => new Date(y, m - 1, d, h);
  assert.equal(wrappedSeasonYear(at(2026, 11, 30)), null);
  assert.equal(wrappedSeasonYear(at(2026, 12, 1, 0)), 2026);
  assert.equal(wrappedSeasonYear(at(2026, 12, 31, 23)), 2026);
  assert.equal(wrappedSeasonYear(at(2027, 1, 1, 0)), null);
  // Switched off, there is no season at all.
  assert.equal(wrappedSeasonYear(at(2026, 12, 15), WRAPPED_SEASON, false), null);
});

test("a season that runs into January wraps the year before", () => {
  const season = { opens: { month: 12, day: 1 }, closes: { month: 1, day: 15 } };
  assert.equal(wrappedSeasonYear(new Date(2027, 0, 10), season), 2026);
  assert.equal(wrappedSeasonYear(new Date(2027, 0, 15), season), null);
  assert.equal(wrappedSeasonYear(new Date(2026, 11, 2), season), 2026);
});

test("the genres slide wears the top theme it has heard enough of", () => {
  const base = { ...empty(), totalSeconds: 90_000, sessionCount: 40, topGenres: [{ name: "Space Opera", seconds: 50_000, books: 3 }] };
  const themed = wrappedSlides({
    ...base,
    genreThemes: [
      { theme: "unknown-theme", seconds: 80_000, books: 4 },
      { theme: "horror", seconds: 40_000, books: 2 },
      { theme: "romance", seconds: 300, books: 1 }
    ]
  }).find((slide) => slide.kind === "genres");
  assert.equal(themed?.theme, "horror");
  assert.equal(themed?.scene, GENRE_THEMES.horror.scene);
  assert.equal(themed?.palette, GENRE_THEMES.horror.palette);
  assert.equal(topGenreLabel({ ...base, genreThemes: [{ theme: "horror", seconds: 40_000, books: 2 }] }), "Horror");

  // Under ten minutes is not a genre of the year; an older server sends none.
  const thin = wrappedSlides({ ...base, genreThemes: [{ theme: "romance", seconds: 300, books: 1 }] });
  assert.equal(thin.some((slide) => slide.kind === "genres"), false);
  assert.equal(topGenreLabel(base), "Space Opera");
});

test("every genre theme has a scene and palette the renderer knows", () => {
  for (const [name, look] of Object.entries(GENRE_THEMES)) {
    assert.ok(look.scene in SCENES, name);
    assert.ok(look.palette in PALETTES, name);
    assert.ok(look.label && look.line, name);
  }
});

const finish = (n: number) => Array.from({ length: n }, (_, i) => ({ bookId: `f${i}`, title: `f${i}`, finishedOn: "2026-06-01" }));

test("the finished wall shows a cover for every finished book that fits", () => {
  const fifteen = finish(15);
  assert.deepEqual(finishedWall(fifteen), { books: fifteen, more: 0 });
  const full = finish(FINISHED_WALL_LIMIT);
  assert.equal(finishedWall(full).books.length, FINISHED_WALL_LIMIT);
  assert.equal(finishedWall(full).more, 0);
});

test("past the limit the finished wall counts the rest so it adds up", () => {
  const many = finish(FINISHED_WALL_LIMIT + 7);
  const { books, more } = finishedWall(many);
  assert.equal(books.length + more, many.length);
  assert.equal(books.length, FINISHED_WALL_LIMIT - 1);
  assert.equal(books.at(-1)?.bookId, many.at(-1)?.bookId);
});
