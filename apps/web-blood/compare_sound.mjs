// What the phone suites compare when sound plays: as in verify_lib.mjs, the clock may differ by a moment and all else may not.
export const heard = () => [...document.querySelectorAll("main > audio, .book-sample > audio")].map(m => ({ src: m.getAttribute("src"), at: m.currentTime, rate: m.playbackRate, volume: +m.volume.toFixed(4), paused: m.paused, muted: m.muted }));
const TIMES = /(?<=[ >"])<?\d+(?=%[ <])|(?<=(?:left|top|width|height|right): )[\d.-]+(?=px)|(?<=<progress[^\n]*? =)[\d.]+|\d+:\d\d(?::\d\d)?|(?<=(?:progress|width|left): )[\d.e-]+(?=%)|(?<=aria-valuenow=")[\d.]+|(?<= type="range"[^\n]*? =)[\d.]+/g, seconds = x => x.split(":").reduce((n, p) => n * 60 + +p, 0);
export function near(a, b, most = 2.01) { for (let i = 0; i < Math.max(a.length, b.length); i++) { const [x, y] = [a[i] ?? "", b[i] ?? ""]; if (x === y) continue; if (x.replace(TIMES, "T") !== y.replace(TIMES, "T")) return i; const [p, q] = [x, y].map(z => (z.match(TIMES) ?? []).map(seconds)); if (p.some((v, k) => Math.abs(v - q[k]) > most)) return i; } return -1; }
const NOW = Date.now(), PLACES = /^(at|sequence|positionSeconds|bookPositionSeconds|fromSeconds|toSeconds|targetBookPosition|startSeconds|endSeconds)$/;
const plainValue = (v, k) => typeof v === "string" ? (/^[0-9a-f]{32}$/.test(v) || /^\d+-\d+-\d+-\d+$/.test(v) ? "ID" : /^\d{4}-\d\d-\d\dT[\d:.]+Z$/.test(v) && Math.abs(Date.parse(v) - NOW) < 864e5 ? "NOW" : v) : typeof v === "number" && Math.abs(v - NOW) < 864e5 ? "NOW" : v;
function alikeValue(a, b, k = "") {
  // React notes a paused place again when it moved the clock there; here only what is heard or chosen is noted.
  if (k === "priorBranches" && !(a && b)) return Object.keys(a ?? b ?? {}).length <= 1;
  if (k === "parentEditId" || k === "sequence" || k === "syncStatus" && a === "pending" && b === "synced" || k === "accepted" && a === undefined && b === true) return true; a = plainValue(a, k); b = plainValue(b, k); if (a === b || (a ?? null) === (b ?? null)) return true; if (typeof a === "number" && typeof b === "number") return k === "PositionTicks" ? Math.abs(a - b) <= 3e7 : PLACES.test(k) && Math.abs(a - b) <= 2; if (!a || !b || typeof a !== "object" || typeof b !== "object") return false;
  const keys = o => k === "priorBranches" ? Object.keys(o).map((_, i) => i) : Object.keys(o); if (k === "priorBranches") { const [x, y] = [a, b].map(Object.values); return x.length === y.length && x.every((n, i) => Math.abs(n - y[i]) <= 2); } // How often a place was noted before is a matter of the clock.
  return [...new Set([...keys(a), ...keys(b)])].every(x => alikeValue(a[x], b[x], x));
}
// What differs, each with the way to it.
export function apart(a, b, path = "", k = "") { if (alikeValue(a, b, k)) return []; if (!a || !b || typeof a !== "object" || typeof b !== "object") return [`${path || "all"}: React ${JSON.stringify(a)}, Blood ${JSON.stringify(b)}`]; if (Array.isArray(a) && a.length !== b.length) return [`${path}: React has ${a.length}, Blood ${b.length}: ${[a, b].map(l => l.map(x => { const y = x?.[2] ?? x; return y?.trackId ? `${y.trackId}@${y.positionSeconds}` : y?.kind ? y.kind + (y.reason ?? "") : "-"; }).join(" ")).join(" | ")}`]; return [...new Set([...Object.keys(a), ...Object.keys(b)])].flatMap(x => apart(a[x], b[x], `${path}.${x}`, x)); }
// While it plays, a place is told every so often, and whether that falls before or after a moment is chance. So of the places
// told every chosen one counts, and the last; and stops only where a scenario leaves
// them their second and a half to count (`diary`).
function settledList(k, l, diary) {
  if (/^PUT .*progress$/.test(k)) return l.filter((x, i) => x[2].intentionalSeek || i === l.length - 1).filter((x, i, all) => !i || x[2].trackId !== all[i - 1][2].trackId || Math.abs(x[2].positionSeconds - all[i - 1][2].positionSeconds) > 0.05)
    // A chosen place, told once by itself and once a moment later, is one place.
    .reduce((l, x) => { const o = l.at(-1); if (o && o[2].trackId === x[2].trackId && Math.abs(o[2].positionSeconds - x[2].positionSeconds) <= 2) { l[l.length - 1] = [x[0], x[1], { ...x[2], ...(o[2].intentionalSeek && { intentionalSeek: true }), ...(o[2].intentionalRegression && { intentionalRegression: true }), ...(o[2].intentionalSeek && { baseUpdatedAt: o[2].baseUpdatedAt }) }]; } else l.push(x); return l; }, []);
  // Jellyfin is told places file by file: the last of each stretch in one file counts.
  if (/Sessions\/Playing\/Progress$/.test(k)) return l.filter((x, i) => i === l.length - 1 || l[i + 1][2].ItemId !== x[2].ItemId);
  if (/listening-events$/.test(k)) { return diary ? l : l.filter(x => x[2].kind !== "sessionEnded"); } return l;
}
// The requests to each address in their order, and how each reported place follows the one before.
export function alike(check, out, name, both, leave, diary) {
  const lists = both.map(({ s, clean }) => { const m = {}, last = {}, before = {}; for (const [method, url, body, auth, type] of s.asked) { if (url.includes("/cover") || leave.some(l => l.test(url))) continue; const x = body ? JSON.parse(body) : null; if (x?.recording) { const o = last[url], r = x.recording; last[url] = r; } const l = m[clean(`${method} ${url}`)] ??= [], sent = JSON.stringify([body, auth]), to = method + url; if (before[to] === sent) continue; before[to] = sent; l.push([auth, type, x]); } return m; });
  for (const k of [...new Set(lists.flatMap(l => Object.keys(l)))].sort()) { const [a, b] = lists.map(l => settledList(k, l[k] ?? [], diary)), once = k.startsWith("GET") && !/progress|clips|rating/.test(k); check(out, `${name}: ${k}`, once ? !a.length === !b.length : alikeValue(a, b), `\n  ${apart(a, b).join("\n  ")}`); }
}
export function alikeKept(check, out, name, [a, b]) { for (const k of [...new Set([...Object.keys(a), ...Object.keys(b)])].sort()) { const v = [a, b].map(x => { try { return JSON.parse(x[k]); } catch { return x[k]; } }); check(out, `${name}: keeps ${decodeURIComponent(k)}`, alikeValue(...v), `\n  ${apart(...v).join("\n  ")}`); } }
