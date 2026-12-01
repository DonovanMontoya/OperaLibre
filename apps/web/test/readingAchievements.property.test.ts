import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { readingAchievements } from "../src/readingAchievements.ts";
import type { Book, ProfileStats } from "../src/types.ts";

const shelfBook = fc.record({
  status: fc.constantFrom("notStarted", "inProgress", "finished"),
  source: fc.constantFrom("server", "device", undefined),
  hasProgress: fc.boolean()
});

// 2e482cfa: milestones count the finished books on the shelf, not a statistic fetched some other time.
test("finished-book milestones follow the shelf whatever the profile statistics say", () => {
  check(fc.property(
    fc.array(shelfBook, { maxLength: 30 }),
    fc.option(fc.integer({ min: -5, max: 500 }), { nil: undefined }),
    fc.boolean(),
    (entries, reportedFinished, includeDeviceBooks) => {
      const books = entries.map((entry, index) => ({
        id: `b${index}`, title: `Book ${index}`, author: null, narrator: null, durationSeconds: 3600,
        genres: [], tags: [], metadata: {}, source: entry.source,
        progress: entry.hasProgress ? { status: entry.status } : null
      })) as unknown as Book[];
      const stats = { booksFinished: reportedFinished } as unknown as ProfileStats;
      const expected = entries.filter((entry) => entry.hasProgress && entry.status === "finished"
        && (includeDeviceBooks || entry.source !== "device")).length;
      const milestones = readingAchievements(books, stats, includeDeviceBooks)
        .filter((achievement) => achievement.id.startsWith("finished-"));
      assert.ok(milestones.length > 0);
      for (const milestone of milestones) assert.equal(milestone.current, expected);
    }
  ));
});
