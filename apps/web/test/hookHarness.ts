import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { PendingSeek } from "../src/playbackTypes.ts";
import type { Progress } from "../src/types.ts";

type HookDependencies = Map<string, (id: string) => unknown>;

declare global {
  // Where a rewritten hook module looks up its mocked imports.
  var __hookDependencies: HookDependencies;
}

/** The source modules a test may load through loadHook. */
interface HookModules {
  formatting: typeof import("../src/formatting.ts");
  localLibrary: typeof import("../src/localLibrary.ts");
  useBookClips: typeof import("../src/useBookClips.ts");
  useCarPlay: typeof import("../src/useCarPlay.ts");
  useClips: typeof import("../src/useClips.ts");
  useFinishFeed: typeof import("../src/useFinishFeed.ts");
  useLibrary: typeof import("../src/useLibrary.ts");
  useLibraryRefresh: typeof import("../src/useLibraryRefresh.ts");
  useMetadataEditor: typeof import("../src/useMetadataEditor.ts");
  useNativeChrome: typeof import("../src/useNativeChrome.ts");
  useNowPlaying: typeof import("../src/useNowPlaying.ts");
  useOfflineCover: typeof import("../src/useOfflineCover.ts");
  useOfflineDownloads: typeof import("../src/useOfflineDownloads.ts");
  usePlaybackControls: typeof import("../src/usePlaybackControls.ts");
  usePlaybackRestore: typeof import("../src/usePlaybackRestore.ts");
  usePlayerNavigation: typeof import("../src/usePlayerNavigation.ts");
  useProgressSync: typeof import("../src/useProgressSync.ts");
  useSleepTimer: typeof import("../src/useSleepTimer.ts");
  useStartupNavigation: typeof import("../src/useStartupNavigation.ts");
}

/**
 * What a test hands a hook in place of the real value: the same shape, holding
 * only the parts that hook reads.
 */
export type Fixture<T> =
  T extends (...args: infer _Args) => unknown ? (...args: never[]) => unknown
  : T extends ReadonlyMap<unknown, unknown> | ReadonlySet<unknown> | PromiseLike<unknown> ? T
  : T extends ReadonlyArray<infer Item> ? Array<Fixture<Item>>
  : T extends { current: infer Current } ? { current: Fixture<Current> }
  : T extends object ? { [Key in keyof T]?: Fixture<T[Key]> }
  : T;

/** A function from src that also takes fixtures as its arguments. */
type TakesFixtures<Value> = Value extends (...args: infer Args) => infer Result
  ? (...args: { [Index in keyof Args]: Fixture<Args[Index]> }) => Result : Value;

type HookResult<Result> = Result extends PromiseLike<unknown> ? Result
  : { [Key in keyof Result]: TakesFixtures<Result[Key]> };

/** A hook loaded by loadHook under its own name. */
export type LoadedHook<Name extends keyof HookModules> = Loaded<HookModules[Name][Name & keyof HookModules[Name]]>;

type Loaded<Export> = Export extends (...args: infer Args) => infer Result
  ? (...args: { [Index in keyof Args]: Fixture<Args[Index]> }) => HookResult<Result> : never;

/** The options a hook takes, with every value as a fixture. */
type HookOptions<Hook extends (options: never) => unknown> =
  { [Key in keyof Parameters<Hook>[0]]: Fixture<Parameters<Hook>[0][Key]> };

type SharedOptions = HookOptions<HookModules["useProgressSync"]["useProgressSync"]>
  & HookOptions<HookModules["usePlaybackRestore"]["usePlaybackRestore"]>
  & HookOptions<HookModules["useLibrary"]["useLibrary"]>
  & Partial<HookOptions<HookModules["useCarPlay"]["useCarPlay"]>>;
/** Left out of a fixture, or filled in on each render once another hook has returned them. */
type LateOptions = "books" | "currentTrack" | "isOperaLibre" | "playbackBook" | "position" | "previousCheckpoint"
  | "startupNavigationOverridden" | "storeCanonicalServerProgress" | "updateBookProgress";

/** The options the progress fixtures share between the save, restore, library and CarPlay hooks. */
export type ProgressHookOptions = Omit<SharedOptions, LateOptions | "audioRef" | "pendingSeekRef" | "playbackBaselineRef">
  & Partial<Pick<SharedOptions, LateOptions>> & {
    audioRef: { current: { currentTime: number; duration: number; paused: boolean; play?: () => Promise<void> } };
    pendingSeekRef: { current: PendingSeek | null };
    playbackBaselineRef: { current: Progress | null };
  };

const require = createRequire(import.meta.url);
const registry: HookDependencies = new Map();
let loads = 0;
globalThis.__hookDependencies = registry;

// Execute the actual hooks with deterministic React, storage, media and API
// boundaries. No browser clock or network timing is needed to reproduce races.
// Imports are rewritten to read the supplied mocks and the result is loaded by
// Node's own type stripping, which the minimum supported Node 22.12 already has;
// `stripTypeScriptTypes` from `node:module` only exists from 22.13.
// `patch` edits the source first, so a model can put an old bug back.
export function loadHook<Name extends keyof HookModules, Export extends keyof HookModules[Name] = Name & keyof HookModules[Name]>(
  name: Name, dependencies: Record<string, unknown>, exportName: Name | Export = name,
  patch = (source: string) => source) {
  const key = `${name}:${loads++}`;
  registry.set(key, (id: string) => {
    // Gift import is disabled by default; these hook fixtures have no staged
    // gift data. A test can supply its own dependency to exercise recovery.
    if (name === "useLibrary" && id === "./giftDeviceImport" && !(id in dependencies)) {
      return { recoverNativeGiftImport: async () => {}, onNativeGiftImported: () => () => {} };
    }
    if (!(id in dependencies)) throw new Error(`Unmocked dependency: ${id}`);
    return dependencies[id];
  });
  const source = patch(readFileSync(new URL(`../src/${name}.ts`, import.meta.url), "utf8"))
    .replace(/import\s+type\s+[^;]+;/g, "")
    .replace(/import\s+\{([^}]+)\}\s+from\s+"([^"]+)";/g, (_all, names: string, id: string) => {
      const bindings = names.split(",").map(part => part.trim())
        .filter(part => part && !part.startsWith("type "))
        .map(part => part.replace(/^(\S+)\s+as\s+(\S+)$/, "$1: $2"));
      return `const {${bindings.join(", ")}} = globalThis.__hookDependencies.get(${JSON.stringify(key)})(${JSON.stringify(id)});`;
    });
  const directory = mkdtempSync(join(tmpdir(), "operalibre-hook-"));
  try {
    const file = join(directory, `${name}.mts`);
    writeFileSync(file, source);
    return require(file)[exportName] as Loaded<HookModules[Name][Export]>;
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}
