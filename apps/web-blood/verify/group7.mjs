/** What a Jellyfin server says, turned into books, places and accounts: jellyfin.ts against rules/jellyfin.blood. */
import { N, r, pick, int, some, list, text } from "./kit.mjs";
export default async function ({ rule, load }) {
  globalThis.window ??= { setTimeout, clearTimeout, localStorage: { getItem: () => "d", setItem() {} } };
  const real = await load("jellyfin"), base = "http://jelly.test", json = JSON.stringify; let answers = {}; globalThis.fetch = async url => { const p = new URL(url).pathname; return new Response(answers[p], { status: 200 }); };
  const maybe = f => pick(undefined, null, f(), f(), f(), f()), T = 1e7, date = () => pick("0001-01-01T00:00:00.0000000Z", `20${int(10, 25)}-0${int(1, 9)}-1${int(0, 9)}T00:00:00.0000000Z`, "2025-01-02T03:04:05.0000000Z", ""), name = () => pick("Part 1", "Part 2", "Part 10", "a", "B", "Vol. 1", "x.mp3", "x.toolongending", "", "é", "“q” <b>", "a.b.c");
  const item = () => ({ Id: pick(`i${int(0, 9)}`, `i ${int(0, 9)}/x`, `i${int(0, 99)}`, `i${int(0, 99)}`, "", undefined), Name: maybe(name), Path: maybe(() => pick("/a/b.c/d.m4b", "C:\\x\\y.MP3", "plain", "/dir/", "a/.hidden", "/a/b.", "")), Container: maybe(() => pick("m4b,mp4", " MP3 ", "", "ogg")), MediaSources: maybe(() => list(2, () => ({ Container: maybe(() => pick("flac", "WAV,x")) }))),
    Album: maybe(() => pick("One", "Two", "", "É")), AlbumId: maybe(() => pick("al1", "al2", "al 3", "")), AlbumArtist: maybe(() => pick("Ann", "", "Bo")), Artists: maybe(() => list(2, () => pick("X", "Y Z"))), Overview: maybe(() => text()), Genres: maybe(() => list(3, () => pick("Fantasy", "Épique"))), ProductionYear: maybe(() => pick(0, 1, 2, 1999, 2020)), PremiereDate: maybe(date), DateCreated: maybe(date),
    RunTimeTicks: maybe(() => pick(0, -5, int(1, 9000) * T, int(1, 1e11), 6e9)), IndexNumber: maybe(() => int(0, 4)), ParentIndexNumber: maybe(() => int(0, 2)), ImageTags: maybe(() => pick({}, { Primary: "t" }, { Primary: null }, { Logo: "x" })), PrimaryImageItemId: maybe(() => pick("", "pic 1")), AlbumPrimaryImageTag: maybe(() => pick("", "t")), ProviderIds: maybe(() => pick({}, { ASIN: "B0" }, { Audible: "A1", ASIN: "B0" }, { Audible: null, ASIN: "B2" }, { Imdb: "x" })), Studios: maybe(() => list(2, () => ({ Name: maybe(() => pick("Tor", "")) }))),
    People: maybe(() => list(4, () => ({ Name: maybe(() => pick("Nora", "Sam", "")), Role: maybe(() => pick("Narrator", "second narrator", "Author", "")), Type: maybe(() => pick("Narrator", "NARRATOR", "Author", "Actor")) }))), Chapters: maybe(() => list(4, i => ({ Name: maybe(() => pick("Start", "")), StartPositionTicks: pick(undefined, i * 60 * T, i * 60 * T, i * 60 * T) }))),
    UserData: maybe(() => ({ PlaybackPositionTicks: pick(undefined, 0, 0, int(1, 900) * T), Played: pick(undefined, true, true, false), LastPlayedDate: maybe(date) })) });
  // An answer of the page's own parser: the same text goes to both. A name for a book that sorts otherwise there is no matter of this.
  const users = [], books = [], places = [], heard = new Map(), keep = async (k, f) => heard.set(k, await f().catch(() => null));
  for (let i = 0; i < N; i++) {
    const u = { Id: pick("u1", "u 2", "", undefined, null), Name: pick("Jo", "Jo <b>", "", null), LastLoginDate: maybe(date), Policy: maybe(() => ({ IsAdministrator: pick(true, false, undefined), EnableContentDownloading: pick(true, false, undefined, null) })) }, s = json(u); answers = { "/Users/Me": s }; await keep(`u${s}`, () => real.getJellyfinUser(base, "t")); users.push([s]);
    const token = `t${i}`, t = json({ Items: pick(undefined, null, list(9, item), list(9, item), list(9, item), list(9, item)), TotalRecordCount: 3 }); answers = { "/Users/Me": '{"Id":"u"}', "/Items": t }; let l = null;
    await keep(`b${t}`, async () => { l = await real.getJellyfinBooks(base, token); return Promise.all(l.map(async b => ({ book: b, place: real.getCachedJellyfinProgress(base, token, b.id) }))); }); books.push([t]);
    if (!l?.length) continue; const b = pick(...l), all = JSON.parse(t).Items.map(x => ({ ...x, UserData: r() < .7 ? { PlaybackPositionTicks: int(0, 3) * 50 * T, Played: r() < .4, LastPlayedDate: maybe(date) } : x.UserData })).filter(() => r() < .97).reverse(), again = json({ Items: all }); answers["/Items"] = again;
    // A file that is missing in the answer leaves the place as it was; the probe says "missing" then.
    const whole = b.tracks.every(x => all.some(y => y.Id === x.id)), k = [again, b.id, json(b.tracks)]; await keep(`p${json(k)}`, async () => { const x = await real.refreshJellyfinProgress(base, token, b); return whole ? x : "missing"; }); if (new Set(all.map(x => x.Id)).size === all.length) places.push(k);
  }
  rule("jellyUser", s => heard.get(`u${s}`), { fixed: users });
  rule("jellyBooks", s => heard.get(`b${s}`), { fixed: books, want: x => x && JSON.parse(json(x)) });
  rule("jellyPlace", (...k) => heard.get(`p${json(k)}`), { fixed: places });
  rule("jellyTicks", s => { const n = Math.round(s * T); return Number.isFinite(n) ? Math.max(0, n) : null; }, { random: () => [pick(0, -1, r() * 9000, 1e300, NaN, Infinity, .00000005, .25, 1e15)] });
  rule("formText", s => new URLSearchParams({ a: s }).toString().slice(2), { random: () => [pick(text(), "a b!~'()*-._", "%20 %", "é&=+", "u 1/~'")] });
}
