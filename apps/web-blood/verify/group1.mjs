/** Places, volume, speed, timers and playback. */
import { NOW, analysis, book, chapter, hex, id, int, len, list, named, odd, pick, progress, r, shared, some, stamp, summary, text, track } from "./kit.mjs";
export default async function ({ rule, load }) {
  const f = await load("formatting"), rel = await load("reliability"), bp = await load("bookProgress"), sp = await load("sharedProgress"), ch = await load("chapters"), bv = await load("bookVolume"), av = await load("autoVolume"),
    ps = await load("playbackSpeed"), st = await load("sleepTimer"), pr = await load("playbackReporting"), pp = await load("playbackPending"), op = await load("offlinePlayback"), le = await load("listeningEventsModel"), sf = await load("streamFailure");
  const on = () => pick(null, undefined, odd(), odd(20000), odd(1e6)), store = (raw) => ({ getItem: () => raw }), written = (g) => { let out; g({ setItem: (_, v) => { out = v; } }); return JSON.parse(out); };
  const full = (b) => b && { id: "b", ...b }, whole = (b) => full({ ...b, tracks: (b.tracks ?? []).map(full), chapters: (b.chapters ?? []).map(full) });
  const numberText = () => pick("", " ", "5", "5.", ".5", "+5", "-5", "-.5e2", "1e3", "1e400", "-1e400", "1e-400", ".", "e5", "5e", "5e+", "0x1F", "0b101", "0o17", "0xg", "-0x1", "Infinity", "-Infinity", "+Infinity", "inf", "nan", "NaN", "1_0", "12px", "\u00a07\ufeff", "٣", "00012", "1.7976931348623157e308", String(odd()), text(1));

  // JavaScript's own ways
  rule("number", String, { random: () => [odd(1e9)], fixed: [1e21, 1e20, 123456789012345680000, 1e-6, 1e-7, 5e-324, 1.7976931348623157e308, 2 ** 53, 2 ** 63, -(2 ** 53) - 2, .1 + .2].map((x) => [x]), runs: 4000 });
  // any double at all, from its bits, and texts around the borders between two of them
  const bits = new DataView(new ArrayBuffer(8)), any = () => { bits.setUint32(0, r() * 2 ** 32); bits.setUint32(4, r() * 2 ** 32); const x = bits.getFloat64(0); return x; };
  const digits = () => { const k = r(); return k < .3 ? any().toPrecision(int(1, 30)) : k < .5 ? any().toExponential(int(0, 40)) : k < .7 ? Array.from({ length: int(1, 30) }, () => int(0, 9)).join("") + pick("", ".") + Array.from({ length: int(1, 30) }, () => int(0, 9)).join("") + pick("", "e" + int(-340, 320)) : k < .9 ? String(r() * 10 ** int(-3, 6)) : ((x) => (BigInt(Math.floor(x)) + 1n).toString())(2 ** int(53, 200) * (1 + r())); };
  rule("anyNumber", String, { random: () => [any()], runs: 40000 }); rule("anyText", Number, { random: () => [digits()], runs: 40000, fixed: ["9007199254740993", "9007199254740993." + "0".repeat(900) + "1", "2.4703282292062327e-324", "2.4703282292062328e-324", "1.7976931348623158e308", "1.7976931348623159e308", "0." + "0".repeat(400) + "1e401", "1" + "0".repeat(400) + "e-400", "2.2250738585072011e-308", "2.2250738585072014e-308"].map((x) => [x]) });
  rule("toNumber", Number, { random: () => [numberText()], runs: 4000 });
  const value = (d) => pick(null, true, false, () => text(), () => odd(1e6), () => (d ? list(4, () => value(d - 1)) : 0), () => (d ? Object.fromEntries(list(4, () => [text(1), value(d - 1)])) : ""), "\u2028\u{1f600}"), solid = (v) => (typeof v === "function" ? solid(v()) : Array.isArray(v) ? v.map(solid) : v && typeof v === "object" ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, solid(x)])) : v);
  const spoil = (s) => { const k = r(); if (k < .5) return s; const at = int(0, s.length); return k < .75 ? s.slice(0, at) + pick("", ",", "\"", "]", "}", ":", "0", "-", ".", "e", "\\u12", " ", "\n", "tru", "\\x") + s.slice(at) : s.slice(0, at) + s.slice(at + int(1, 3)); };
  rule("readJson", (t) => { try { return { v: JSON.parse(t) }; } catch { return { $: "not JSON" }; } }, { got: (x) => (x?.$ === "not JSON" ? x : { v: x }), runs: 12000, fixed: ["", " ", "{}", "[]", "[1,]", "{\"a\":1,}", "[,1]", "01", "-", "1.", ".5", "1e", "\"\\ud83d\\ude00\\u00e9\\/\"", "nul", "truex", "[1 2]", "{\"a\" 1}", "{a:1}", "1 1", "\"\t\"", "[[[[[[1]]]]]]", "{\"a\":1,\"a\":[2]}", "-0", "1E+2", "\ufeff1", "\u00a01"].map((x) => [x]), random: () => [spoil(JSON.stringify(solid(value(3)), null, pick(0, 0, 2)).toWellFormed())] });
  rule("fixed", (x, n) => x.toFixed(n), { args: (x, n) => (Math.abs(x) < 2 ** 53 || !(Math.abs(x) < 1e21) ? [x, n] : null), random: () => [pick(odd(), odd(1e6), int(-400, 400) / 8, int(-2000, 2000) / 200, 1e21, 9e15 * r()), int(0, 3)], runs: 4000 });
  rule("round", Math.round, { random: () => [odd()], fixed: [[.49999999999999994], [-.5], [2 ** 52 + 1], [-2.5]] });
  const letters = []; for (let c = 1; c < 0x110000; c += 1) if ((c < 0xd800 || c > 0xdfff) && (c < 0x3000 || /\p{L}/u.test(String.fromCodePoint(c)) && (c < 0x3400 || c > 0xd7ff) && c < 0x1f000)) letters.push(c);
  // std follows Unicode 17, this node an earlier one: these letters have got their other form since.
  const newer = new Set([0x277, 0x27c]);
  const runs = []; for (let i = 0; i < letters.length; i += 40) runs.push([letters.slice(i, i + 40).filter((c) => !newer.has(c)).map((c) => String.fromCodePoint(c)).join(" ")]);
  rule("lower", (s) => s.toLowerCase(), { random: () => [text()], fixed: runs }); rule("upper", (s) => s.toUpperCase(), { random: () => [text()], fixed: runs });
  rule("trim", (s) => s.trim(), { random: () => [pick("", " ", "\u2003", "\ufeff\n") + text() + pick("", "\u3000", "\u200b", "\t\v")], fixed: runs }); rule("percent", encodeURIComponent, { random: () => [text()], fixed: runs.slice(0, 60) });
  rule("isoDate", (x) => new Date(x).toISOString(), { throws: "null", want: (x) => x, random: () => [Math.floor((r() - .5) * pick(1e13, 1e14, 1.7e16)) + pick(0, .5)] });
  const two = (n) => String(n).padStart(2, "0");
  rule("parseDate", (s) => Date.parse(s), { random: () => [`${pick(int(1000, 2100), "0000", "+012026", "-000001", "026")}-${two(int(0, 13))}-${two(int(1, 31))}` + pick("", `T${two(int(0, 24))}:${two(int(0, 60))}` + pick("", `:${two(int(0, 60))}`, `:${two(int(0, 59))}.${int(0, 99999)}`) + pick("Z", "Z", "+02:00", "-11:30", "+0530", "z"))] });

  // formatting
  for (const n of ["formatTime", "formatMinutes", "formatDurationLabel"]) rule(n, f[n], { random: () => [on()] });
  rule("countLabel", f.countLabel, { random: () => [pick(0, 1, 2, int(0, 5000), 1.5), "book", pick(undefined, "stories")] });
  rule("formatFileSize", f.formatFileSize, { random: () => [Math.abs(odd(pick(5000, 5e6, 5e12)))] });
  rule("formatLibationMessage", (message, libationFilesDir, url) => { globalThis.__serverUrl = url; return f.formatLibationMessage(message === null ? null : { message, libationFilesDir }); }, { random: () => [pick(null, "", "  ", text(), " \ufeffcannot FIND settings files at /x ", "Cannot find settings files at"), pick(null, "", "/data/x"), "http://s"] });
  rule("bookSubtitle", f.bookSubtitle, { random: () => [book()], args: (b) => [full(b)] });
  rule("currentTrackIndex", (b, t) => f.currentTrackIndex(b, { id: t }), { random: () => [book(), "t" + int(0, 4)] });
  rule("trackOffsetSeconds", f.trackOffsetSeconds, { random: () => [book(), int(0, 6)] }); rule("durationFromTracks", f.durationFromTracks, { random: () => [book()] });
  rule("formatElapsed", (a, b, now) => f.formatElapsed(a, b), { random: () => [pick(null, stamp()), pick(null, stamp(), undefined), NOW] });
  rule("bookProgressLabel", f.bookProgressLabel, { random: () => [book()], args: (b) => [full(b)] });
  rule("readingStatus", bp.readingStatus, { random: () => [book()], args: (b) => [full(b)], want: (s) => [bp.readingStatusLabel(s), bp.readingStatusRank(s)] });
  rule("compactProgressLabel", bp.compactProgressLabel, { random: () => [book()], args: (b) => [full(b)] });
  rule("compareReadingStatus", bp.compareReadingStatus, { random: () => [book(), book()], args: (a, b) => [full(a), full(b)] });
  rule("readerStatusLabel", sp.readerStatusLabel, { random: () => [shared()] }); rule("summarizeSharedProgress", sp.summarizeSharedProgress, { random: () => [pick(undefined, list(5, shared), list(5, shared))] });

  // chapters: Blood keeps where a chapter is in the list instead of a copy of it
  const seg = (s, all) => s && { at: all.findIndex((c) => c.id === s.id), start: s.startSeconds, end: s.endSeconds, seconds: s.durationSeconds };
  const chs = () => list(6, chapter), length = () => pick(0, NaN, -1, 30, 60, r() * 90);
  rule("buildChapterSegments", ch.buildChapterSegments, { random: () => [chs(), length()], want: (out, all) => out.map((s, i) => { if (s.chapterNumber !== i + 1) throw new Error("number"); return { at: i, start: s.startSeconds, end: s.endSeconds, seconds: s.durationSeconds }; }) });
  rule("chapterAtBookPosition", (c, n, x) => ch.chapterAtBookPosition(ch.buildChapterSegments(c, n), x), { random: () => [chs(), length(), pick(odd(70), r() * 70)], recorded: () => null, want: (s, c) => seg(s, c) });
  rule("playedPastChapterEnd", (c, n, a, b) => ch.playedPastChapterEnd(ch.buildChapterSegments(c, n), a, b), { random: () => { const at = r() * 70; return [chs(), length(), at, at + r() * 6 - 1]; }, recorded: () => null });

  // volume
  rule("bookVolumeStorageKey", bv.bookVolumeStorageKey, { random: () => [text(1), text(1)] }); rule("unsyncedBookGainStorageKey", bv.unsyncedBookGainStorageKey, { random: () => [text(1), text(1)] });
  const steps = Array.from({ length: 80 }, (_, i) => [i / 2 - 10]), near = []; for (let d = -7; d <= 25; d += .5) for (const e of [0, 1e-15, -1e-15, 1e-9, -1e-9]) near.push([10 ** (d / 20) * (1 + e)]);
  for (const n of ["normalizeBookGainDb", "bookGainFromDb", "formatBookGainDb"]) rule(n, bv[n], { random: () => [odd(30)], fixed: steps });
  for (const n of ["normalizeBookGain", "bookGainToDb"]) rule(n, bv[n], { random: () => [odd(20)], fixed: near });
  const gains = () => Object.fromEntries(list(4, () => [pick("b0", "b1", "b2", "b3"), pick(1, 2, .1, 99, r() * 17)]));
  const gainText = () => pick(null, "", "null", "[1]", "{", "5", "{\"b1\":\"2\",\"b2\":null,\"b3\":3,\"b1\":4}", "{\"b\":-1,\"c\":1,\"d\":1e999}", JSON.stringify(gains()));
  rule("readBookGains", (t) => bv.readBookGains(store(t), "k"), { random: () => [gainText()], args: (t) => (t === null || typeof t === "string" ? [t] : null) }); rule("readUnsyncedBookGains", (t) => bv.readUnsyncedBookGains(store(t), "k"), { random: () => [gainText()], args: (t) => (t === null || typeof t === "string" ? [t] : null) });
  for (const n of ["writeBookGains", "writeUnsyncedBookGains"]) rule(n, (g) => written((s) => bv[n](s, "k", g)), { got: JSON.parse, random: () => [gains()], args: (g) => (typeof g === "object" && !("$" in g) ? [g] : null) });
  const nearly = (g) => Object.fromEntries(Object.entries(g).map(([k, v]) => [k, v * pick(1, 1, 1 + 1e-9, 1.1)]));
  rule("mergeServerBookGains", (l, b, p) => { const m = p instanceof Map ? new Map(p) : new Map(Object.entries(p)); return [bv.mergeServerBookGains(l, b, m), Object.fromEntries(m)]; }, { random: () => { const g = gains(); return [g, list(4, () => ({ ...book(int(0, 3)), volumeGain: pick(undefined, 1, r() * 17, ...Object.values(g)) })), nearly(g)]; }, args: (l, b, p) => [l, b.map(full), p instanceof Map ? Object.fromEntries(p) : p] });
  rule("resolveBookGain", (manualGain, autoVolume, suggestedGain) => av.resolveBookGain({ manualGain, autoVolume, suggestedGain }), { random: () => [pick(null, odd(20)), r() < .5, pick(null, 1, odd(20))].map((x) => (Number.isNaN(x) ? null : x)), recorded: (a) => [a.manualGain, a.autoVolume, a.suggestedGain] });
  rule("withAutoVolume", av.withAutoVolume, { random: () => [book(), r() < .5], args: (b, x) => [full(b), x] });
  rule("describeAutoVolume", (b) => av.describeAutoVolume(av.autoVolumeStatus(b)), { random: () => [{ ...book(), audioAnalysis: analysis() }], args: (b) => [full(b)], recorded: () => null });
  rule("audioIssues", av.audioIssues, { random: () => [pick(undefined, analysis(), analysis())] });

  // speed and the sleep timer
  for (const n of ["normalizePlaybackSpeed", "formatPlaybackSpeed"]) rule(n, ps[n], { random: () => [pick(odd(3), .7 + r() * 1.4)], fixed: Array.from({ length: 150 }, (_, i) => [.7 + i / 100]) });
  rule("PLAYBACK_SPEED_VALUES", () => ps.PLAYBACK_SPEED_VALUES, { fixed: [[]] }); rule("readPlaybackSpeed", (t) => ps.readPlaybackSpeed(store(t)), { random: () => [pick(null, numberText(), String(r() * 3))] });
  rule("listeningSeconds", ps.listeningSeconds, { random: () => [odd(9000), odd(3)] });
  rule("normalizeSleepTimerMinutes", st.normalizeSleepTimerMinutes, { random: () => [pick(odd(700), numberText(), null, .5, 600.5, 600.4)], args: (v) => (["string", "number"].includes(typeof v) ? [v] : [NaN]) });
  rule("formatSleepTimerMinutes", st.formatSleepTimerMinutes, { random: () => [odd(700)] });
  const kept = () => list(6, () => pick(odd(90), 5, 22, 33, 44, 15));
  rule("mergeCustomSleepTimer", st.mergeCustomSleepTimer, { random: () => [kept(), pick(odd(90), 22)] }); rule("sleepTimerChoices", st.sleepTimerChoices, { random: () => [kept()] });
  rule("readCustomSleepTimers", (t) => st.readCustomSleepTimers(store(t)), { random: () => [pick(null, "", "{}", "x", "[\"22\",null,true,[7],33.4,\" 8 \"]", JSON.stringify(kept()))] }); rule("writeCustomSleepTimers", (k) => { let o; st.writeCustomSleepTimers({ setItem: (_, v) => { o = v; } }, k); return o; }, { random: () => [kept()] });

  // playback
  rule("playbackReportPosition", (t, s, p, c) => pr.playbackReportPosition(t, s === null ? null : { trackId: s, positionSeconds: p }, c), { random: () => [id(), pick(null, id()), odd(), odd()], recorded: (t, s, c) => [t, s && s.trackId, s ? s.positionSeconds : 0, c] });
  rule("ownsPendingPlay", (b, g, n, p) => pp.ownsPendingPlay({ bookId: b, cancelGeneration: g }, n, p), { random: () => [pick(null, id()), int(0, 2), int(0, 2), pick(null, id())], recorded: (b, g, p) => [b.bookId, b.cancelGeneration, g, p] });
  rule("playbackEventOwnsPendingPlay", pp.playbackEventOwnsPendingPlay, { random: () => [r() < .5, pick(null, id()), pick(null, id())] }); rule("playbackIntentBelongsToBook", pp.playbackIntentBelongsToBook, { random: () => [r() < .5, pick(null, id()), pick(null, id()), r() < .5] });
  // streamFailureMessage is asynchronous, so its answers are taken beforehand
  const failure = new Map(); for (const s of [null, 200, 206, 299, 300, 401, 403, 404, 416, 500, 502, 503]) failure.set(s, await sf.streamFailureMessage("/s", async () => { if (s === null) throw new Error("offline"); return { ok: s >= 200 && s < 300, status: s, body: null }; }));
  rule("streamFailureMessage", (s) => failure.get(s), { fixed: [...failure.keys()].map((s) => [s]) });
  const sources = new Map(); for (const l of [null, "", "file:///x"]) sources.set(l, (await op.resolveLocalFirstSources([1], async () => l, () => "/remote"))[0]); rule("localFirst", (l) => sources.get(l), { fixed: [[null, "/remote"], ["", "/remote"], ["file:///x", "/remote"]] });
  rule("buildNativeQueue", (b, first, n, s) => op.buildNativeQueue(b, first, ch.buildChapterSegments(b.chapters, n), s), { random: () => { const b = book(); b.tracks.forEach((t, i) => { t.id = `t${i}`; }); b.chapters.forEach((c) => { c.trackId = "t" + int(0, 3); }); return [b, int(0, 3), 40, b.tracks.map((_, i) => ({ url: `/u${i}`, local: r() < .5 }))]; }, recorded: () => null });
  const src = () => list(3, () => ({ url: "/", local: r() < .7 })), oid = () => pick(null, id(), id());
  rule("canPublishNativeQueue", op.canPublishNativeQueue, { random: () => [src(), r() < .5] }); rule("nativeQueueIdentity", op.nativeQueueIdentity, { random: () => [pick(oid(), text()), oid(), r() < .5, r() < .5] });
  rule("nativeQueueIdentityAfterRestore", op.nativeQueueIdentityAfterRestore, { random: () => [r() < .5, oid(), oid(), oid(), r() < .5, r() < .5] }); rule("playbackRestoreBookAfterAction", op.playbackRestoreBookAfterAction, { random: () => [oid(), oid(), r() < .5] });
  rule("nativeQueueIsReady", op.nativeQueueIsReady, { random: () => [r() < .5, oid(), oid()] }); rule("nativeQueueRefreshShouldResume", op.nativeQueueRefreshShouldResume, { random: () => [r() < .7, r() < .7, oid(), oid()] });

  // places
  rule("serverStorageKey", rel.serverStorageKey, { random: () => [pick("operalibre", "jellyfin"), pick("http://Host:8080", "https://ÄÖ.example/😀" + text(), text())] });
  rule("checkpointKey", (s, u, b) => { let k; rel.writeProgressCheckpoint({ setItem: (key) => { k = key; } }, s, u, { bookId: b }); return k; }, { random: () => [text(1), text(1), text(1)] });
  rule("readProgressCheckpoint", (t, b) => rel.readProgressCheckpoint(store(t), "s", "u", b), { random: () => [pick(null, "", "{", "null", "[]", JSON.stringify(progress()), JSON.stringify({ ...progress(), positionSeconds: "5" }), JSON.stringify({ ...progress(), updatedAt: undefined }), JSON.stringify({ ...progress(), durationSeconds: pick(undefined, "5", null, true) }), JSON.stringify({ ...progress(), finishedOverride: pick("yes", 0, null, true) })), pick("b", "b", "c")], args: (t, b) => (t && typeof t === "object" ? null : [t, b]) });
  rule("progressTimestamp", rel.progressTimestamp, { random: () => [stamp()] });
  const books = () => list(5, book), oneOf = () => pick(null, "", "b1", "b2", "b9", undefined);
  rule("resolveBookId", rel.resolveBookId, { random: () => [books(), oneOf(), oneOf()], args: (b, p, q) => [b.map((x) => full({ ...x, progress: x.progress && { status: "", ...x.progress } })), p, q] });
  rule("resolveActivePlaybackBookId", rel.resolveActivePlaybackBookId, { random: () => [books(), oneOf(), r() < .3], args: (b, p, q) => [b.map((x) => ({ ...x, tracks: x.tracks.map((t) => ({ id: "t", ...(typeof t === "object" ? t : {}) })) })), p, q ?? false] });
  rule("progressFromBookSummary", rel.progressFromBookSummary, { random: () => ["b", pick(null, summary(), summary(), summary())] }); rule("shouldResumeSavedPosition", rel.shouldResumeSavedPosition, { random: () => [pick(null, summary(), summary())] });
  rule("serverRevisionFromSummary", rel.serverRevisionFromSummary, { random: () => [pick(null, summary(), summary())], args: (s) => [s && { status: "", ...s }] });
  const filled = (p) => p && { bookId: "", trackId: "", positionSeconds: 0, durationSeconds: null, updatedAt: "", ...p };
  const op1 = () => pick(null, progress(), progress(), progress());
  rule("freshestProgress", rel.freshestProgress, { random: () => list(5, op1), args: (...a) => [a.map((x) => x ?? null)] });
  rule("adoptedProgressBaseline", (p, s) => rel.adoptedProgressBaseline(p, s), { random: () => [op1(), r() < .5, new Date(NOW).toISOString()], args: (p, s) => [p, s, new Date(NOW).toISOString()] });
  rule("progressNeedsSync", (p, s) => rel.progressNeedsSync(p, s === null ? null : { updatedAt: s }), { random: () => [op1(), pick(null, stamp())], recorded: (p, s) => [p, s?.updatedAt ?? null] });
  const like = (p) => (p && r() < .6 ? pick(p, { ...p, updatedAt: stamp() }, { ...p, bookPositionSeconds: p.bookPositionSeconds + r() * 4 }, { ...p, recording: p.recording && { ...p.recording, editId: "e" } }) : op1());
  rule("progressAfterSave", rel.progressAfterSave, { random: () => { const p = op1(); return [p, like(p), { ...progress(), mark: 1 }]; }, args: (l, a) => [l, a], want: (out, l, a, s) => isEqual(out, s) && !(l && isEqual(l, s) && !isEqual(l, a)) });
  rule("adoptableServerProgress", rel.adoptableServerProgress, { random: () => { const p = op1(); return [p, like(p)]; }, want: (x) => x !== null }); rule("saveWasOverruled", rel.saveWasOverruled, { random: () => { const p = progress(); return [p, like(p) ?? p]; }, recorded: (p, q) => [filled(p), filled(q)] });
  rule("shouldFlagIntentionalRegression", rel.shouldFlagIntentionalRegression, { random: () => [on(), on()] }); rule("endedShortOfTrack", rel.endedShortOfTrack, { random: () => [odd(5000), on(), pick(undefined, 5)] }); rule("isSuspectProgressReset", rel.isSuspectProgressReset, { random: () => [op1(), op1()] });
  const place = (p, t) => p && { track: t.findIndex((x) => x.id === p.trackId), seconds: p.positionSeconds }, tracks = () => { const n = int(0, 5); return Array.from({ length: n }, (_, i) => ({ ...track(i), id: `t${i}` })); };
  rule("resolveProgressLocation", rel.resolveProgressLocation, { random: () => [tracks(), op1()], recorded: (t, p) => [t, filled(p)], want: place }); rule("resolveBookPosition", rel.resolveBookPosition, { random: () => [tracks(), pick(odd(9000), r() * 9000, 0, 30)], want: place });
  rule("summarizeBookProgress", (d, t, p) => rel.summarizeBookProgress({ durationSeconds: d, tracks: t }, p), { random: () => [len(), tracks(), op1()], recorded: (b, p) => [b.durationSeconds, b.tracks.map(full), p] });
  rule("normalizedBookTitle", rel.normalizedBookTitle, { random: () => [text()], fixed: runs }); rule("normalizedAsin", rel.normalizedAsin, { random: () => [pick(null, undefined, " b0\u00a0", text(1))] });
  rule("deviceBookMatchesServer", rel.deviceBookMatchesServer, { random: () => { const b = book(); b.trackCount = pick(b.tracks.length, b.trackCount); b.asin = pick(null, b.asin); const c = structuredClone(b); if (r() < .3) c.asin = null; if (r() < .3) c.title = c.title.toUpperCase() + "!"; if (r() < .2) c.tracks = tracks(); for (const t of c.tracks) { if (r() < .2) t.fileName += ".m4b"; if (t.durationSeconds && r() < .3) t.durationSeconds *= 1.004; } return [b, c]; }, args: (a, b) => (a.tracks && b.tracks ? [whole(a), whole(b)] : a.asin ? [full(a), full(b)] : null) });
  rule("splitRoundedHours", rel.splitRoundedHours, { random: () => [odd(900)] });

  rule("writerScript", writer(rel), { runs: 12, random: writerCase });
  // The tests' own calls of the four, each as a short life of a page.
  const life = writer(rel), given = (p) => ["given", p ? { bookId: "b", ...p } : null]; for (const [name, recorded] of [["pendingProgress", (p, q, v, k, to) => [WRITER, [given(p), given(q), ["edit", 0, 1, v ?? null, hex(), !!k, to ?? null]]]], ["identifyProgressRecording", (p) => [WRITER, [given(p), ["identify", 0, null, null, hex()]]]], ["syncedProgress", (p, at, a) => [WRITER, [given(p), given(a), ["synced", 0, 1, at ?? new Date(NOW).toISOString()]]]], ["rebasePendingProgress", (p, a, v) => [WRITER, [given(p), given(a), given(v), ["rebase", 0, 1, 2, hex()]]]]]) rule(name, life, { as: "writerScript", recorded, need: "tests" });
  rule("gainScript", (owed, s) => s.log, { fixed: await Promise.all(Array.from({ length: 400 }, () => gainCase(bv))) });
  rule("listeningScript", (s) => s.log, { random: () => [listeningCase(le)], args: (s) => [s] });
  rule("queueScript", (s) => s.log, { fixed: await Promise.all(Array.from({ length: 400 }, () => queueCase(pr, av))) });
}
const isEqual = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** One long life of one page: its edits, saves and answers. */
const WRITER = hex();
function writerCase() {
  const steps = [["given", null]];
  for (let i = 1; i < 700; i++) {
    const any = () => int(Math.max(0, i - 12), i - 1), last = () => (r() < .6 ? i - 1 : any());
    steps.push(pick(() => ["given", pick(null, progress())], () => ["given", { ...progress(), accepted: true }], () => ["identify", last(), null, null, hex()], () => ["edit", any(), last(), pick(null, stamp()), hex(), r() < .4, pick(null, int(0, 9000) / 7)], () => ["edit", last(), last(), pick(null, stamp()), hex(), r() < .4, pick(null, int(0, 9000) / 7)], () => ["synced", last(), pick(null, any()), new Date(NOW - int(0, 1e6)).toISOString()], () => ["rebase", last(), any(), any(), hex()], () => ["accept", last(), hex()])());
  }
  return [WRITER, steps];
}
const writer = (rel) => { let first = true; return (id, steps) => {
  if (first) { named.next = id; rel.fromOtherProgressWriter({ localWriterId: "x" }); named.next = "0".repeat(32); rel.identifyProgressRecording({}); first = false; }
  const all = [];
  for (const s of steps) {
    const [op, a, b, c, d, e, f] = s, p = all[a], q = b === null ? null : all[b]; let out = null;
    if (op === "given") out = a;
    else if (op === "accept") { out = p && { ...p, accepted: true, updatedAt: "1783894099" }; }
    else if (p) {
      named.next = d ?? "";
      if (op === "identify") out = rel.identifyProgressRecording(p);
      if (op === "edit") out = rel.pendingProgress(p, q ?? null, c ?? undefined, e, f ?? undefined);
      if (op === "synced") out = rel.syncedProgress(p, c, q);
      if (op === "rebase") out = q && all[c] ? rel.rebasePendingProgress(p, q, all[c]) : null;
    }
    all.push(out === null || out === undefined ? null : JSON.parse(JSON.stringify(out)));
  }
  return all.map((p) => [p, rel.fromOtherProgressWriter(p)]);
}; };

const settled = async () => { for (let i = 0; i < 90; i++) await null; };
async function gainCase(bv) {
  const owed = Object.fromEntries(list(3, () => [pick("a", "b", "c"), pick(1, 2, 3)])), pending = new Map(), flying = []; let sent = [], stored = false, kept = structuredClone(owed);
  const sync = bv.createBookGainSync((book, gain) => new Promise((yes, no) => { sent.push({ book, gain }); flying.push({ book, gain, yes, no }); }), pending, { read: () => structuredClone(owed), write: (e) => { stored = true; kept = e; } });
  const log = [], steps = [], note = () => { log.push([{ send: sent, store: stored }, Object.fromEntries(pending), kept]); sent = []; stored = false; };
  note();
  for (let i = 0; i < 25; i++) {
    const k = r();
    if (k < .5) { const s = ["write", pick("a", "b", "c"), pick(1, 2, 3, 4)]; steps.push(s); sync.write(s[1], s[2]); }
    else if (k < .6) { steps.push(["retry"]); sync.retry(); }
    else if (flying.length) { const [w] = flying.splice(int(0, flying.length - 1), 1), how = pick("stored", "nowhere", "failed"); steps.push([how, w.book, w.gain]); if (how === "failed") w.no(new Error("offline")); else w.yes(how === "stored"); }
    else continue;
    await settled(); note();
  }
  steps.log = log; return [owed, steps];
}
function listeningCase(le) {
  let now = 1000, did = [], n = 0; const timers = new Map();
  const l = le.createListeningEventReporter({ now: () => now, send: (b, e, k) => did.push(["send", b, e, k]), setTimer: (run, ms) => { const kind = ms === le.SKIP_BURST_MS ? "skip" : "stop"; timers.set(++n, { run, kind }); did.push(["set", kind, ms]); return n; }, clearTimer: (t) => { did.push(["clear", timers.get(t)?.kind ?? gone.get(t)]); timers.delete(t); } });
  const gone = new Map(), steps = [], log = []; let book = null, playing = false, at = 0;
  for (let i = 0; i < 40; i++) {
    now += pick(0, 100, 1000, 1600, 5000, 200000); did = []; const k = r();
    if (k < .45) { if (r() < .2) book = pick(null, "a", "b"); if (r() < .5) playing = !playing; at = pick(at, at + 5, r() * 900, NaN); steps.push(["update", now, book, playing, at]); l.update({ bookId: book, playing, positionSeconds: at }); if (!Number.isFinite(at)) at = 0; }
    else if (k < .55) { const why = pick("paused", "sleepTimer", "bookEnd"); steps.push(["explain", now, why]); l.explainStop(why); }
    else if (k < .75) { const to = pick(at + 30, at + 4, at - 9, r() * 900, NaN), b = pick("a", "b", book ?? "a"), s = pick("button", "scrub"); steps.push(["skip", now, b, to, s]); l.skipTo(b, to, s); if (b === book && Number.isFinite(to) && r() < .7) at = to; }
    else if (k < .82) { const m = pick(15, 0, -1, NaN), w = r() < .5; steps.push(["sleep", now, m, w]); l.sleepTimerSet(m, w); }
    else if (k < .86) { steps.push(["closing", now]); l.pageClosing(); }
    else if (timers.size) { const [t, { run, kind }] = pick(...timers); timers.delete(t); gone.set(t, kind); steps.push(["timer", now, kind]); run(); }
    else continue;
    log.push(did);
  }
  steps.log = log; return steps;
}
async function queueCase(pr, av) {
  let out = null; const wait = {}, steps = [], log = []; const until = (k) => new Promise((yes, no) => { wait[k] = { yes, no }; });
  const rep = pr.createPlaybackReporter((e, t, p) => { out = [e, t, p]; return until("report"); }), q = av.createKeyedQueue(), tr = pr.createPlaybackTransitions(); let job = 0;
  for (let i = 0; i < 40; i++) {
    out = null; let s = pick(["start", pick("a", "b"), int(0, 9)], ["stop", pick("a", "b"), int(0, 9)], ["other", ++job], ["sent", r() < .7], ["sent", true], ["add", pick("x", "y"), ++job], ["done", pick("x", "y")], ["change", ++job], ["turned"], ["turned"]);
    const [op, a, b] = s, end = (k, good) => { const w = wait[k]; if (!w) return false; delete wait[k]; if (good) w.yes(); else w.no(new Error("no")); return true; };
    if (op === "start") rep.start(a, b).catch(() => 0); else if (op === "stop") rep.stop(a, b).catch(() => 0); else if (op === "other") rep.write(() => { out = ["other", a]; return until("report"); }).catch(() => 0);
    else if (op === "sent") { if (!end("report", a)) continue; } else if (op === "add") q(a, () => { out = b; return until("key" + a); }).catch(() => 0); else if (op === "done") { if (!end("key" + a, r() < .5)) continue; }
    else if (op === "change") tr.stopAfterProgress(() => { out = ["drain", a]; return until("turn"); }, () => { out = ["stop", a]; return until("turn"); }); else if (!end("turn", r() < .5)) continue;
    await settled(); steps.push(s); log.push(out);
  }
  steps.log = log; return [steps];
}
