import assert from "node:assert/strict";
import test from "node:test";
import { createDrawLoop } from "../src/drawLoop.ts";
import { stubGlobal } from "./globalStub.ts";

function fakeFrames() {
  const pending = new Map<number, (now: number) => void>();
  let nextId = 1;
  const restore = stubGlobal("window", {
    requestAnimationFrame: (callback: (now: number) => void) => {
      pending.set(nextId, callback);
      return nextId++;
    },
    cancelAnimationFrame: (id: number) => pending.delete(id)
  });
  return {
    pending,
    restore,
    run(now: number) {
      const due = [...pending.values()];
      pending.clear();
      for (const callback of due) callback(now);
    }
  };
}

test("a draw loop asks for no more frames once the picture is still", () => {
  const frames = fakeFrames();
  try {
    let left = 3;
    let drawn = 0;
    const loop = createDrawLoop(() => {
      drawn += 1;
      left -= 1;
      return left > 0;
    });
    assert.equal(frames.pending.size, 0);
    loop.wake();
    for (let now = 0; now < 20; now += 1) frames.run(now);
    assert.equal(drawn, 3);
    assert.equal(frames.pending.size, 0);

    // Any number of wakes before the next frame is one frame.
    loop.wake();
    loop.wake();
    assert.equal(frames.pending.size, 1);
    frames.run(21);
    assert.equal(drawn, 4);
    assert.equal(frames.pending.size, 0);
  } finally {
    frames.restore();
  }
});

test("a stopped draw loop never draws again", () => {
  const frames = fakeFrames();
  try {
    let drawn = 0;
    const loop = createDrawLoop(() => {
      drawn += 1;
      if (drawn === 2) loop.stop();
      return true;
    });
    loop.wake();
    frames.run(1);
    frames.run(2);
    frames.run(3);
    loop.wake();
    frames.run(4);
    assert.equal(drawn, 2);
    assert.equal(frames.pending.size, 0);
  } finally {
    frames.restore();
  }
});
