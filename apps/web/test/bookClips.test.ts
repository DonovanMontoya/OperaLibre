import assert from "node:assert/strict";
import test from "node:test";
import { loadHook } from "./hookHarness.ts";
import * as clips from "../src/clips.ts";

test("the book tab reuses player clips and reloads a separate book only after its own edit", () => {
  const requests: string[] = [];
  let previous: unknown[] = [];
  const useBookClips = loadHook("useBookClips", {
    react: {
      useState: (value: unknown) => [value, () => {}],
      useMemo: (fn: () => unknown) => fn(),
      useRef: (current: unknown) => ({ current }),
      useEffect: (effect: () => void, deps: unknown[]) => {
        if (deps.some((value, i) => value !== previous[i])) effect();
        previous = deps;
      }
    },
    "./api": { listClips: async (id: string) => { requests.push(id); return { clips: [] }; } },
    "./clips": clips,
    "./formatting": { errorMessage: String }
  });
  const player = { collectionBookId: "playing", pending: [], clipRevisions: new Map(), clips: [], loading: false, supported: true };
  const shared = useBookClips({ book: { id: "playing" }, player });
  assert.equal(shared.clips, player.clips);
  assert.deepEqual(requests, []);
  const book = { id: "other" };
  useBookClips({ book, player });
  useBookClips({ book, player: { ...player, clips: [], clipRevisions: new Map([["playing", 1]]) } });
  assert.deepEqual(requests, ["other"]);
  useBookClips({ book, player: { ...player, clipRevisions: new Map([["other", 1]]) } });
  assert.deepEqual(requests, ["other", "other"]);
});
