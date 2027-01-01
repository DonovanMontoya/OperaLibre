// AVPlayer as NativeAudio.swift and AudiobookPlayer.swift answer for it, without sound: a clock that runs, a queue, a sleep
// timer and the last place it noted by itself. It lives with the phone and not with the page, so it goes on when that is
// asleep or gone. `away` is an app in the background: what happens then is told when it is back.
const ERRORS = { load: "The audio URL is invalid.", play: "Playback was refused.", pause: "Playback paused, but the listening position could not be saved.", seek: "The playback position is invalid." };
export class Engine {
  constructor(phone, lengths = {}) { Object.assign(this, { phone, lengths, noted: {}, refuse: {}, log: [], rate: 1, volume: 1, gain: 1, sleep: 0, chapterEnd: false, base: 0, playing: false, wants: false, loaded: null, ready: false, away: false, owed: {}, truth: [], slow: 40 }); this.beat = setInterval(() => this.tick(), 100); }
  end() { clearInterval(this.beat); }
  now() { return this.playing ? Math.min(this.long(), this.base + (Date.now() - this.since) / 1000 * this.rate) : this.base; }
  long() { return this.lengths[this.track] ?? 60; }
  hold() { this.base = this.now(); this.since = Date.now(); }
  tell(event, data = {}) { return this.phone.tell?.("NativeAudio", event, data); }
  get track() { return this.loaded?.queue[this.loaded.nth]?.trackId ?? null; }
  state(more = {}) { return { positionSeconds: this.now(), durationSeconds: this.long(), isPlaying: this.playing, isBuffering: this.wants && !this.playing && !this.stuck, readyToPlay: this.ready, positionReady: this.ready, clipPreview: this.clip, trackId: this.track, ...more }; }
  say() { if (this.loaded && !this.away) this.tell("state", this.state()); }
  note() { if (!this.loaded || this.clip || !this.ready) return; const x = this.loaded.queue[this.loaded.nth]; this.noted[this.loaded.scope] = { trackId: x.trackId, positionSeconds: this.now(), bookPositionSeconds: x.bookOffsetSeconds + this.now(), updatedAt: Date.now(), durationSeconds: this.long() }; }
  run() { this.wants = true; if (this.ready && !this.playing && this.loaded) { this.playing = true; this.since = Date.now(); this.say(); } }
  rest() { this.hold(); this.wants = this.playing = false; this.note(); this.say(); }
  settle(at, then) { const turn = this.turn = (this.turn ?? 0) + 1; this.ready = false; this.hold(); this.base = at; setTimeout(() => { if (turn !== this.turn || !this.loaded) return; this.hold(); this.base = at; this.ready = true; then?.(); this.note(); this.say(); if (this.wants) this.run(); }, this.slow); }
  asleep() { this.sleep = 0; this.chapterEnd = false; this.rest(); if (this.away) this.owed.asleep = true; else this.tell("sleepTimerEnded"); }
  changed() { this.tell("trackChanged", { clipPreview: this.clip, trackId: this.track, positionSeconds: this.now(), bookPositionSeconds: this.loaded.queue[this.loaded.nth].bookOffsetSeconds + this.now(), isPlaying: this.playing, isBuffering: false }); }
  tick() {
    if (!this.playing) return; const l = this.loaded, chapters = this.shown?.chapters ?? [], part = () => chapters.findLastIndex(c => this.now() >= c.startSeconds);
    if (this.sleep && (this.sleep = Math.max(0, this.sleep - 0.1)) === 0) return this.asleep();
    if (this.chapterEnd) { const at = part(); if (this.part !== undefined && at !== this.part) { this.part = undefined; return this.asleep(); } this.part = at; } else this.part = undefined;
    if (this.now() >= this.long()) {
      if (l.nth + 1 < l.queue.length) { this.note(); l.nth++; this.base = 0; this.since = Date.now(); this.shown = l.queue[l.nth]; this.part = undefined; if (this.chapterEnd) return this.asleep(); this.note(); if (!this.away) { this.changed(); this.say(); } return; }
      this.hold(); this.playing = this.wants = false; this.note(); const last = this.state({ isPlaying: false }); if (this.away) this.owed.ended = last; else { this.tell("state", last); this.tell("ended", last); } return;
    }
    if (Date.now() - (this.spoke ?? 0) > 450) { this.spoke = Date.now(); this.note(); this.say(); }
  }
  // The app comes back: what is owed is told in Swift's order.
  back() { this.away = false; const o = this.owed; this.owed = {}; if (o.error) this.tell("error", o.error); if (o.asleep) this.tell("sleepTimerEnded"); if (o.moved) this.tell("intentionalSeek", { positionSeconds: this.now() }); if (o.ended) { this.tell("state", o.ended); this.tell("ended", o.ended); } else if (this.loaded) { this.note(); this.changed(); this.say(); } }
  // The buttons of the lock screen.
  skip(by) { this.clip = false; this.settle(Math.max(0, Math.min(this.long(), this.now() + by)), () => { if (this.away) this.owed.moved = true; else this.tell("intentionalSeek", { positionSeconds: this.now() }); }); }
  fail(message, retry) { const at = this.now(), was = this.wants; this.hold(); this.playing = false; if (!retry) this.wants = false; const e = { message, scopeKey: this.loaded?.scope, trackId: this.track, ...(retry && { retryInNative: true, positionSeconds: at }) }; this.stuck = was; if (this.away) this.owed.error = e; else this.tell("error", e); this.stuck = false; }
  do(what, how) {
    if (!/^(get|set)/.test(what)) this.log.push([what, how]);
    if (this.refuse[what]) { const often = this.refuse[what]; if (often > 0) this.refuse[what]--; if (what === "pause") this.rest(); throw Object.assign(Error(ERRORS[what]), what === "pause" ? { code: "CHECKPOINT_WRITE_FAILED" } : {}); }
    switch (what) {
      case "load": { if (!how.url || !Number.isFinite(how.positionSeconds)) throw Error("The audio URL is invalid."); this.phone.car?.webTakes(); this.hold(); this.playing = false; const q = how.queue ?? []; this.loaded = { url: how.url, scope: how.recoveryScopeKey, nth: 0, queue: q[0]?.trackId === how.recoveryTrackId ? q : [{ trackId: how.recoveryTrackId, url: how.url, bookOffsetSeconds: how.recoveryBookOffsetSeconds, chapters: [] }, ...q] }; Object.assign(this, { rate: how.rate, volume: how.volume, gain: how.gain, clip: !!how.clipPreview, wants: !!how.autoplay, sleep: 0, chapterEnd: false, shown: this.loaded.queue[0] }); this.settle(how.positionSeconds); return; }
      case "play": this.run(); return;
      case "pause": this.rest(); return;
      case "seek": if (!this.loaded) return; if (how.clipPreview && !this.clip) this.note(); this.clip = !!how.clipPreview; this.settle(how.positionSeconds); return;
      case "setRate": this.hold(); this.rate = how.rate; return; case "setVolume": this.volume = how.volume; return; case "setGain": this.gain = how.gain; return;
      case "setSleepTimer": this.sleep = Math.max(0, how.seconds); this.chapterEnd = !!how.atChapterEnd; this.part = undefined; return; case "getSleepTimer": return { remainingSeconds: this.sleep };
      case "setNowPlaying": this.shown = this.named = how; return;
      case "getRecoveryState": return this.noted[how.scopeKey] ?? {};
      case "getAdoptableSession": if (!this.loaded || this.clip || !this.playing || this.loaded.scope !== how.scopeKey || this.track !== how.trackId || this.loaded.queue[this.loaded.nth].url !== how.url) return {}; setTimeout(() => this.say(), 5); return { positionSeconds: this.now(), sleepTimerSeconds: this.sleep, sleepAtChapterEnd: this.chapterEnd };
      case "stop": { const l = this.loaded; if (!l) return; this.note(); const at = this.now(), track = this.track, told = how.releaseSession === false && !this.clip; Object.assign(this, { playing: false, wants: false, loaded: null, base: 0, sleep: 0, chapterEnd: false, clip: false }); this.turn = (this.turn ?? 0) + 1; return told ? { scopeKey: l.scope, trackId: track, positionSeconds: at } : undefined; }
    }
  }
  // How it stands, a line for each thing, with places as times so that a moment more or less is no difference.
  lines() {
    const t = s => { const n = Math.max(0, Math.floor(s)); return `${Math.floor(n / 60)}:${String(n % 60).padStart(2, "0")}`; }, l = this.loaded, n = l && this.noted[l.scope];
    if (!l) return ["AVPlayer has nothing"]; const had = x => x ? Object.entries(x).filter(([k, v]) => v !== undefined && v !== null && k !== "chapters").sort().map(([k, v]) => `${k}=${typeof v === "number" ? t(v) : v}`).join(" ") + ` ${(x.chapters ?? []).map(c => `${c.title}@${t(c.startSeconds)}+${t(c.durationSeconds)}`).join(",")}` : "";
    return [`AVPlayer ${this.playing ? "plays" : this.wants ? "waits" : "rests"}${this.clip ? ", a clip" : ""}`, `track ${this.track} at ${t(this.now())} of ${l.scope}`, `rate ${this.rate} volume ${+this.volume.toFixed(3)} gain ${+this.gain.toFixed(3)}`, `sleep ${this.sleep ? t(this.sleep) : "no"} ${this.chapterEnd}`, `named ${had(this.named)}`, ...l.queue.slice(l.nth).map(q => `then ${had(q)}`), `noted ${n ? `${n.trackId} ${t(n.positionSeconds)} ${t(n.bookPositionSeconds)}` : "nothing"}`];
  }
}
// The CarPlay scene: whose book plays there, and the stretches it played until the page says it has them.
export class Car {
  constructor(phone) { Object.assign(this, { phone, owner: null, connected: false, sessions: [], library: null, scope: null, ledger: null, widget: null, log: [] }); }
  tell(event, data = {}) { return this.phone.tell?.("CarPlayBridge", event, data); }
  state() { return { connected: this.connected, ...(this.owner && { carOwnedBookId: this.owner }), sessions: JSON.stringify(this.sessions) }; }
  webTakes() { if (this.owner) { const bookId = this.owner; this.owner = null; this.tell("carPlaybackEnded", { bookId }); } }
  begin(bookId, trackId, at) { this.connected = true; this.owner = bookId; this.phone.engine && Object.assign(this.phone.engine, { loaded: null, playing: false, wants: false }); this.tell("carPlaybackStarted", { bookId, trackId, bookPositionSeconds: at }); }
  play(s) { this.sessions = [...this.sessions.filter(x => x.bookId !== s.bookId), s]; }
  finish() { const bookId = this.owner; this.owner = null; this.tell("carPlaybackEnded", { bookId }); }
  do(what, how) {
    this.log.push([what, how]);
    switch (what) {
      case "setLibrary": this.library = JSON.parse(how.snapshot); return; case "clearLibrary": this.library = this.scope = this.ledger = null; this.sessions = []; this.owner = null; return;
      case "setReadingStreakScope": this.scope = how.scope; return; case "setReadingStreakLedger": this.ledger = how; return;
      case "takeWidgetResume": { const w = this.widget; this.widget = null; return w ? { bookId: w } : undefined; }
      case "getState": return this.state(); case "stopPlayback": if (this.owner === how.bookId) this.webTakes(); return this.state();
      case "acknowledgeSessions": for (const x of how.sessions) this.sessions = this.sessions.filter(s => !(s.bookId === x.bookId && s.updatedAt <= x.updatedAt)); return;
    }
  }
  lines(shelf) { const l = this.library; return [`car: ${this.owner ?? "nobody"}, left ${JSON.stringify(this.sessions).replace(/\d{13}/g, "NOW")}`, `scope ${this.scope}`, `days ${this.ledger ? `${this.ledger.scope} ${this.ledger.snapshot.replace(/"requestedAt":\d+/, "")}` : "none"}`, ...(!shelf ? [] : l ? [`shelf ${l.scopePrefix} rate ${l.playbackRate}`, ...l.books.map(b => JSON.stringify(Object.fromEntries(Object.entries({ ...b, positionSeconds: Math.round(b.positionSeconds / 3), serverRevision: !!b.serverRevision }).sort())))] : ["shelf none"])]; }
}
