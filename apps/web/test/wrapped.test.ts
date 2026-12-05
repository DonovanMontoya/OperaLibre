import assert from "node:assert/strict";
import test from "node:test";
import {
  demoWrapped,
  detailsNote,
  WRAPPED_SEASON,
  wrappedSeasonYear,
  durationLabel,
  favoriteWeekday,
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
    "intro", "minutes", "topBook", "topBooks", "author", "narrator", "genres",
    "clock", "rhythm", "speed", "finished", "summary"
  ]);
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
