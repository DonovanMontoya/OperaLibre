/** What every group of comparisons uses: made-up inputs, the calls to the probe and the comparing. */
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { tag, untag } from "../ts_hooks.mjs";
import { isDeepStrictEqual } from "node:util";
const [probe, calls, count = "1500"] = process.argv.slice(2);
export const N = Number(count), src = process.env.SRC;
export const load = (name) => import(`file://${src}/${name}.ts`);

/** The clock stands still, and "random" names are the ones a case asks for. */
export const NOW = 1_766_500_000_000;
const RealDate = Date;
globalThis.Date = class extends RealDate { constructor(...a) { if (a.length) super(...a); else super(NOW); } static now() { return NOW; } };
export const named = { next: "" };
crypto.getRandomValues = (bytes) => { for (let i = 0; i < bytes.length; i++) bytes[i] = parseInt(named.next.slice(i * 2, i * 2 + 2), 16); return bytes; };

let seed = 20261223;
export const r = () => { seed = (seed + 0x6D2B79F5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
export const pick = (...a) => a[Math.floor(r() * a.length)];
export const int = (a, b) => a + Math.floor(r() * (b - a + 1));
export const some = (f, none = null, chance = .75) => (r() < chance ? f() : none);
export const list = (max, f) => Array.from({ length: int(0, max) }, (_, i) => f(i));
export const hex = () => Array.from({ length: 32 }, () => "0123456789abcdef"[int(0, 15)]).join("");
const WORDS = ["the", "Dune", "Foundation", "É", "naïve", "ΣΊΣΥΦΟΣ", "ΑΣ", "İstanbul", "Straße", "ǆ", "𝒜lpha", "😀", "👩‍👩‍👧", "—", "x²", "Ⅷ", "１２", "O'Neil", "ﬁn", "日本語", "e\u0301", "\u00a0", "\ufeff", "٣", "\u212a", "שלום", "مرحبا", "\u202eabc", "a.b", "part.01.mp3", ".hidden", "%", "&amp;", "\"q\"", "\\", "\n", "\t", "\u0001", "7", "12", "007", "'", "ʼn", "ΐ", "ß", "ﬆ", "\u0345"];
export const text = (max = 4) => list(max, () => pick(...WORDS)).join(pick(" ", " ", "", "  ", "-", "."));
export const id = () => pick("a", "b", "c", "d", "", "x y");
export const odd = (scale = 100) => { const k = r(); return k < .04 ? NaN : k < .07 ? Infinity : k < .1 ? -Infinity : k < .13 ? -0 : k < .25 ? int(-5, 5) : k < .35 ? int(-5, 5) + .5 : k < .4 ? r() * 10 ** int(-8, 24) : k < .5 ? -r() * scale : k < .75 ? r() * scale : int(0, scale); };
export const len = () => pick(null, 0, -3, int(1, 9), int(1, 5000), r() * 40000, 30, 60);
export const stamp = () => pick("", "0", String(int(1, 5)), "1783894082", "1783894082000", String(1783894000 + int(0, 200)), String(1783894082000 + int(-3, 3)), "1783894082.5", new RealDate(1783894000000 + int(0, 200000)).toISOString(), "2026-07-12T22:08:02Z", "2026-07-12T22:08:02.123456+02:00", "2026-02-30", "2026-07-12", "nonsense", " 12 ", "0x10", "-5", "1e3");
const maybe = (o) => Object.fromEntries(Object.entries(o).filter(([, v]) => v !== undefined));
export const chapter = (i) => ({ id: `c${i}`, title: text(), trackId: id(), trackIndex: i, startSeconds: r() < .8 ? i * 10 + int(0, 9) : r() * 50, endSeconds: some(() => i * 10 + int(0, 30)), source: "x" });
export const track = (i = int(0, 9)) => ({ id: r() < .8 ? `t${i}` : id(), title: text(), fileName: text() + pick("", ".mp3", ".m4b", "."), index: i, durationSeconds: len(), streamUrl: "/s" });
export const summary = () => maybe({ status: pick("notStarted", "inProgress", "inProgress", "finished", "paused"), finishedOverride: pick(undefined, null, true, false), bookPositionSeconds: pick(0, -1, r() * 900), durationSeconds: len(), remainingSeconds: len(), percentComplete: pick(null, 0, 100, .2, 99.7, r() * 100), updatedAt: stamp(), serverUpdatedAt: pick(undefined, undefined, null, stamp()), baseUpdatedAt: pick(undefined, undefined, stamp()) });
export const analysis = () => maybe({ integratedLufs: -20, truePeakDbtp: -1, trackSpreadLu: pick(undefined, r() * 9), channelImbalanceDb: pick(undefined, 60, r() * 70), louderChannel: pick(undefined, "left", "right"), flags: list(3, () => pick("quiet", "inconsistent", "lopsided")), suggestedGain: pick(1, 0, -1, r() * 20, 2) });
export const shared = () => ({ userId: id(), username: text(2), status: pick("notStarted", "inProgress", "finished"), percentComplete: pick(null, 0, 100, 99.6, .4, r() * 100), updatedAt: stamp() });
export const book = (i = int(0, 9)) => maybe({
  id: `b${i}`, title: text(), author: some(() => text(2)), narrator: some(() => text(2)), durationSeconds: len(), trackCount: int(0, 3), coverArtUrl: null, coverArtContentType: null, description: null, genres: [], tags: [], publishedDate: null, asin: some(() => pick("B00", " b00 ", "", "B01", "ß")), addedAt: stamp(), readingFile: null, syncFile: null,
  chapters: list(4, chapter), metadata: {}, tracks: list(4, track), progress: some(summary), volumeGain: pick(undefined, 1, 2, r() * 20), volumeGainSource: pick(undefined, "default", "manual", "auto"), audioAnalysis: pick(undefined, analysis()) });
const branches = [hex(), hex(), hex()];
export const recording = () => maybe({ id: pick(...branches, hex(), "short"), sequence: pick(1, 2, 3, int(1, 9), 9007199254740991, 1.5, 0), editId: pick(undefined, ...branches), parentEditId: pick(undefined, ...branches), branchId: pick(undefined, ...branches), priorBranches: pick(undefined, { [pick(...branches)]: int(1, 4) }), deliberate: pick(undefined, true, false) });
export const progress = () => { const rec = r() < .6 ? recording() : undefined; return maybe({ bookId: "b", trackId: pick("t0", "t1", "t2", "", "gone"), positionSeconds: pick(0, r() * 900, -4, 5000), bookPositionSeconds: pick(0, 10, 59, 400, r() * 900, -4, 402), durationSeconds: len(), updatedAt: stamp(), accepted: pick(undefined, true, true, false), recording: rec, syncStatus: pick(undefined, "pending", "synced", "pending"), baseUpdatedAt: pick(undefined, "", stamp(), "5"), acknowledgedUpdatedAt: pick(undefined, undefined, stamp()), localUpdatedAt: pick(undefined, stamp()), localRecordingId: rec && r() < .7 ? rec.id : pick(undefined, branches[0]), localWriterId: pick(undefined, "0".repeat(32), "f".repeat(32)), finishedOverride: pick(undefined, null, true, false) }); };

/** The rules: how a TypeScript call reads in Blood, and what its answer becomes. */
export const table = new Map();
/** How many of the tests' own calls each rule took. */
export const used = {}, compared = {};
/** rule(name, real function, { random: () => args of the real one, args: (...a) => args for Blood, or null to leave the case out, want: (result, ...a) => answer }). */
export function rule(name, real, how = {}) { table.set(name, { real, args: (...a) => a, want: (x) => x, ...how }); }

/** Both as plain JSON; a listener's undefined own word on being finished is as good as null. */
function plain(v) {
  if (v === undefined) return null;
  if (typeof v === "number") return Number.isFinite(v) ? v + 0 === 0 ? 0 : v : tag(v);
  if (typeof v === "string") return v.toWellFormed();
  if (Array.isArray(v)) return v.map(plain);
  if (v instanceof Map) return plain(Object.fromEntries(v));
  if (v && typeof v === "object") return Object.fromEntries(Object.entries(v).filter(([k, x]) => x !== undefined && !(k === "finishedOverride" && x === null)).map(([k, x]) => [k.toWellFormed(), (typeof x === "number" && !Number.isFinite(x)) || /^-?(NaN|Infinity)$/.test(x?.$) ? null : plain(x)]));
  return v;
}
/** A key without a value is no key. */
const whole = (v) => (Array.isArray(v) ? v.map(whole) : v && Object.getPrototypeOf(v) === Object.prototype ? Object.fromEntries(Object.entries(v).filter(([, x]) => x !== undefined).map(([k, x]) => [k, whole(x)])) : v);
function ask(cases) {
  const out = []; let traps = 0;
  while (out.length < cases.length) {
    const input = cases.slice(out.length).map((c) => JSON.stringify({ f: c.as, a: tag(whole(c.a)) }) + "\n").join("");
    const run = spawnSync(probe, { input, encoding: "utf8", maxBuffer: 1 << 30 });
    const got = run.stdout.split("\n").slice(0, -1); for (const l of got) out.push(JSON.parse(l));
    if (out.length < cases.length) { out.push({ $: `trap: ${run.stderr.trim().split("\n")[0]}` }); if (++traps > 25) break; }
  }
  return out;
}
export async function verify() {
  const cases = [], left = {};
  
  const add = (f, args, from) => {
    const t = table.get(f); let a, want;
    try { a = t.args(...args); if (!a) { left[f] = (left[f] ?? 0) + 1; return; } } catch { left[f] = (left[f] ?? 0) + 1; return; }
    try { want = plain(t.want(t.real(...structuredClone(args)), ...args)); } catch (e) { want = { $: "threw" }; if (t.throws !== "null") { left[f] = (left[f] ?? 0) + 1; return; } want = null; }
    cases.push({ f, a, want, from, as: t.as ?? f }); if (from === "test") used[f] = (used[f] ?? 0) + 1;
  };
  if (calls !== "-") for (const line of readFileSync(calls, "utf8").split("\n")) { if (!line) continue; const c = JSON.parse(line); const t = table.get(c.f); if (!t) continue; const a = (t.recorded ?? ((...x) => x))(...untag(c.a)); if (a) add(c.f, a, "test"); else left[c.f] = (left[c.f] ?? 0) + 1; }
  for (const [f, t] of table) { for (const a of t.fixed ?? []) add(f, a, "fixed"); if (t.random) for (let i = 0; i < (t.runs ?? N); i++) add(f, t.random(i), "random"); }
  const got = ask(cases), tally = new Map(); let bad = 0;
  cases.forEach((c, i) => {
    const n = tally.get(c.f) ?? { test: 0, fixed: 0, random: 0, wrong: 0 }; tally.set(c.f, n); n[c.from]++;
    if (!isDeepStrictEqual(plain(table.get(c.f).got ? table.get(c.f).got(got[i]) : got[i]), c.want)) { n.wrong++; bad++; if (n.wrong <= (Number(process.env.SHOW) || 2)) { let g = got[i], w = c.want; if (/Script$/.test(c.f) && Array.isArray(g)) { const at = w.findIndex((x, k) => !isDeepStrictEqual(plain(g[k]), x)), st = c.a.find((x) => Array.isArray(x) && x.length >= w.length - 1); console.log(`  step ${at}: ${JSON.stringify(st?.slice(Math.max(0, at - 2), at + 1)).slice(0, 1500)}`); g = g[at]; w = w[at]; c.a = []; got[i] = g; c.want = w; } console.log(`DIFFERS ${c.f} (${c.from}) ${JSON.stringify(tag(c.a)).slice(0, 1500)}\n   blood ${JSON.stringify(got[i])?.slice(0, 900)}\n   ts    ${JSON.stringify(c.want).slice(0, 900)}`); } }
  });
  for (const [f] of table) if (!tally.has(f)) console.log(`NOT COMPARED ${f}`);
  for (const [f, n] of tally) compared[f] = n.test + n.fixed + n.random;
  if (process.env.TALLY) for (const [f, n] of tally) console.log(`${f}: ${n.test} from tests, ${n.fixed + n.random} made up, ${n.wrong} differ${left[f] ? `, ${left[f]} left out` : ""}`);
  console.log(`${tally.size} rules, ${cases.length} calls compared (${cases.filter((c) => c.from === "test").length} from the app's own tests), ${bad} differ; ${Object.values(left).reduce((a, b) => a + b, 0)} left out`);
  return bad;
}
