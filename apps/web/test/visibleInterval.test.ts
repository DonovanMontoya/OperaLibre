import assert from "node:assert/strict";
import test from "node:test";
import { visibleInterval } from "../src/visibleInterval.ts";
import { stubGlobal } from "./globalStub.ts";

for (const initiallyHidden of [true, false]) {
  test(`foreground polling disarms timers while hidden (starts ${initiallyHidden ? "hidden" : "visible"})`, t => {
    t.mock.timers.enable({ apis: ["Date", "setTimeout"] });
    const page = Object.assign(new EventTarget(), { hidden: initiallyHidden });
    let wakes = 0;
    t.after(stubGlobal("document", page));
    t.after(stubGlobal("window", {
      setTimeout: (callback: () => void, delay: number) => setTimeout(() => { wakes++; callback(); }, delay),
      clearTimeout
    }));
    const hide = (hidden: boolean) => {
      page.hidden = hidden;
      page.dispatchEvent(new Event("visibilitychange"));
    };
    const calls: string[] = [];
    const stopJob = visibleInterval(() => calls.push("job"), 2_000);
    const stopStatus = visibleInterval(() => calls.push("status"), 5_000, () => calls.push("refresh"));
    t.mock.timers.tick(500);
    if (!initiallyHidden) hide(true);
    t.mock.timers.tick(60_000);
    assert.equal(wakes, 0, "a hidden timer must not wake just to check visibility");
    hide(false);
    t.mock.timers.tick(0);
    assert.deepEqual(calls, ["refresh", "job"], "an overdue job catches up once");
    t.mock.timers.tick(1_000);
    hide(true);
    t.mock.timers.tick(500);
    hide(false);
    t.mock.timers.tick(500);
    assert.deepEqual(calls, ["refresh", "job", "refresh", "job"], "a short switch preserves the job deadline");
    stopJob();
    t.mock.timers.tick(4_500);
    assert.equal(calls.at(-1), "status", "a wake refresh starts a fresh interval");
    stopStatus();
    hide(true);
    hide(false);
    t.mock.timers.tick(60_000);
    assert.equal(wakes, 3);
    assert.equal(calls.length, 5);
  });
}
