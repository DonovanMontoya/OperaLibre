// The year in review's soundtrack, played live with the Web Audio API.
//
// Nothing is recorded: every slide has a mood (a tempo, a scale, a chord
// progression and a pattern for each instrument) and a small sequencer plays
// it on synthesised drums, bass, pads, arpeggios and bells. Moving to another
// slide sweeps a riser into the next downbeat and switches mood there. Each
// listener's soundtrack is in a key taken from their name, so no two are quite
// the same.
//
// Scheduling follows the usual Web Audio pattern: a short timer looks a
// little way ahead and books every note against the audio clock, so a busy
// main thread delays nothing that has already been booked.

import { releaseWrappedAudioContext, takeWrappedAudioContext } from "./wrappedAudioUnlock.ts";
import type { GenreThemeName, WrappedSlide, WrappedSlideKind } from "./wrappedModel.ts";

export type MoodName =
  | "rise" | "drive" | "glow" | "bounce" | "groove" | "night" | "rush" | "anthem" | "hush"
  | GenreThemeName;

type ScaleName = "minor" | "major" | "dorian" | "lydian" | "phrygian" | "harmonic" | "mixolydian";

type Mood = {
  bpm: number;
  scale: ScaleName;
  /** Scale degree of each bar's chord, zero-based. */
  chords: number[];
  /** Sixteen steps a bar; "x" plays, "." rests. */
  kick: string;
  snare: string;
  hat: string;
  /** "x" plays the root, "o" the octave above. */
  bass: string;
  arp: string;
  bell: string;
  /** Pad level, 0 to 1. */
  pad: number;
  /** Brightness of the pitched voices, in hertz. */
  cutoff: number;
  /** The arpeggio's waveform and how long each note rings, in seconds. */
  lead?: OscillatorType;
  leadRelease?: number;
  /** Four-note chords instead of triads. */
  sevenths?: boolean;
  /** How late the off-beat eighths land, as a share of a sixteenth. */
  swing?: number;
  /** Timpani-like toms; "x" high, "o" low. */
  toms?: string;
  /** A low sustained root and fifth under everything, 0 to 1. */
  drone?: number;
  /** The bass walks up the chord a beat at a time. */
  walk?: boolean;
  /** How far out of tune the bells are, in cents, like an old music box. */
  wobble?: number;
  kickLevel?: number;
};

const SCALES: Record<ScaleName, number[]> = {
  minor: [0, 2, 3, 5, 7, 8, 10],
  major: [0, 2, 4, 5, 7, 9, 11],
  dorian: [0, 2, 3, 5, 7, 9, 10],
  lydian: [0, 2, 4, 6, 7, 9, 11],
  phrygian: [0, 1, 3, 5, 7, 8, 10],
  harmonic: [0, 2, 3, 5, 7, 8, 11],
  mixolydian: [0, 2, 4, 5, 7, 9, 10]
};

const REST = "................";

export const MOODS: Record<MoodName, Mood> = {
  // Opening: wide and bright, building.
  rise: {
    bpm: 96, scale: "lydian", chords: [0, 1, 0, 1],
    kick: "x.......x.......", snare: REST, hat: "....x.......x...",
    bass: "x.......x.......", arp: "x.x.x.x.x.x.x.x.", bell: "x.........x.....",
    pad: 0.9, cutoff: 1500
  },
  // The big numbers: four on the floor.
  drive: {
    bpm: 120, scale: "minor", chords: [0, 5, 2, 6],
    kick: "x...x...x...x...", snare: "....x.......x...", hat: "..x...x...x...x.",
    bass: "x.x.o.x.x.x.o.x.", arp: "xxxxxxxxxxxxxxxx", bell: REST,
    pad: 0.5, cutoff: 2400
  },
  // The book of the year and the closing card: warm and wide.
  glow: {
    bpm: 90, scale: "major", chords: [0, 4, 5, 3],
    kick: "x.........x.....", snare: "........x.......", hat: "..x...x...x...x.",
    bass: "x.....x...x.....", arp: "x..x..x..x..x.x.", bell: "x...x...x.....x.",
    pad: 0.85, cutoff: 1800
  },
  // Rankings and genres: light and bouncy.
  bounce: {
    bpm: 112, scale: "major", chords: [0, 5, 3, 4],
    kick: "x..x..x...x..x..", snare: "....x.......x...", hat: "x.x.x.x.x.x.x.x.",
    bass: "x..x..x.o..x..x.", arp: "x.xx.xx.x.xx.xx.", bell: "......x.......x.",
    pad: 0.4, cutoff: 3000
  },
  // People: a laid-back groove.
  groove: {
    bpm: 100, scale: "dorian", chords: [0, 3, 0, 3],
    kick: "x.....x...x.....", snare: "....x.......x...", hat: "x.xxx.xxx.xxx.xx",
    bass: "x..x.x....o.x...", arp: "....x.......x...", bell: "..x.......x.....",
    pad: 0.6, cutoff: 1600
  },
  // The listening clock: late-night and soft, the hats ticking like a clock.
  night: {
    bpm: 80, scale: "minor", chords: [0, 5, 3, 4],
    kick: "x.......x.x.....", snare: "....x.......x...", hat: "x.x.x.x.x.x.x.x.",
    bass: "x.......x.......", arp: "x...x...x...x...", bell: "x.......x.......",
    pad: 0.7, cutoff: 950
  },
  // Speed: fast and rolling.
  rush: {
    bpm: 138, scale: "minor", chords: [0, 6, 5, 6],
    kick: "x...x...x...x.x.", snare: "....x.......x.xx", hat: "xxxxxxxxxxxxxxxx",
    bass: "xoxxxoxxxoxxxoxx", arp: "xxxxxxxxxxxxxxxx", bell: REST,
    pad: 0.3, cutoff: 4000
  },
  // Books finished: the anthem.
  anthem: {
    bpm: 116, scale: "major", chords: [5, 3, 0, 4],
    kick: "x...x...x...x...", snare: "....x.......x...", hat: "..x...x...x...x.",
    bass: "x.x.x.x.o.x.x.x.", arp: "xxxxxxxxxxxxxxxx", bell: "x...x...x.x.x...",
    pad: 1, cutoff: 3200
  },
  // Nothing to show yet, and the invitation: barely there.
  hush: {
    bpm: 72, scale: "lydian", chords: [0, 1],
    kick: REST, snare: REST, hat: REST,
    bass: "x...............", arp: "x.......x.......", bell: "........x.......",
    pad: 0.8, cutoff: 1100
  },

  // Genre of the year: one for each theme.
  // Science fiction: synthwave. Pulsing octave bass, a bright saw arpeggio.
  scifi: {
    bpm: 108, scale: "minor", chords: [0, 5, 2, 6],
    kick: "x...x...x...x...", snare: "....x.......x...", hat: "..x...x...x...x.",
    bass: "xoxoxoxoxoxoxoxo", arp: "xxxxxxxxxxxxxxxx", bell: REST,
    pad: 0.9, cutoff: 2600, lead: "sawtooth", leadRelease: 0.14
  },
  // Fantasy: a harp running up a lydian scale, timpani and bells.
  fantasy: {
    bpm: 92, scale: "lydian", chords: [0, 1, 5, 1],
    kick: "x...............", snare: REST, hat: REST, toms: "x.......x.....o.",
    bass: "x.......x.......", arp: "xxxxxxxxxxxxxxxx", bell: "x...x...x...x...",
    pad: 1, cutoff: 2000, lead: "triangle", leadRelease: 0.5
  },
  // Horror: a heartbeat, a ticking clock, a drone and an out-of-tune music box.
  horror: {
    bpm: 64, scale: "phrygian", chords: [0, 1, 0, 4],
    kick: "x..x............", snare: REST, hat: "x...x...x...x...",
    bass: REST, arp: REST, bell: "x.....x...x.....",
    pad: 0.5, cutoff: 700, drone: 1, wobble: 45, kickLevel: 0.9
  },
  // Romance: slow, soft, seventh chords and sine-wave keys.
  romance: {
    bpm: 76, scale: "major", chords: [0, 5, 3, 4],
    kick: "x.......x.......", snare: REST, hat: "..x...x...x...x.",
    bass: "x.....x.x.......", arp: "x..x..x...x..x..", bell: "x.......x.......",
    pad: 1, cutoff: 1500, lead: "sine", leadRelease: 0.45, sevenths: true, kickLevel: 0.5
  },
  // Mystery: swung, noir jazz in harmonic minor with a walking bass.
  mystery: {
    bpm: 90, scale: "harmonic", chords: [0, 3, 4, 0],
    kick: "x.........x.....", snare: "....x.......x...", hat: "x...x.x.x...x.x.",
    bass: "x...x...x...x...", arp: "..x.....x.x.....", bell: REST,
    pad: 0.6, cutoff: 1100, lead: "triangle", leadRelease: 0.3, sevenths: true, swing: 0.35, walk: true, kickLevel: 0.6
  },
  // History: stately, timpani and a plucked lute line over a choir-like pad.
  history: {
    bpm: 80, scale: "dorian", chords: [0, 6, 5, 6],
    kick: REST, snare: REST, hat: REST, toms: "x.......x...o...",
    bass: "x.......x.......", arp: "x...x...x.x.x...", bell: "x...............",
    pad: 1, cutoff: 1300, lead: "triangle", leadRelease: 0.6
  },
  // Comedy: oom-pah bass and short, bouncy plucks.
  comedy: {
    bpm: 124, scale: "major", chords: [0, 3, 4, 0],
    kick: "x.......x.......", snare: "....x.......x...", hat: "..x...x...x...x.",
    bass: "x.o.x.o.x.o.x.o.", arp: "x.x..x.x.x.x..x.", bell: "......x.......x.",
    pad: 0.25, cutoff: 2400, leadRelease: 0.07
  },
  // Adventure: galloping toms and a heroic mixolydian progression.
  adventure: {
    bpm: 132, scale: "mixolydian", chords: [0, 6, 3, 0],
    kick: "x.......x.......", snare: "....x.......x...", hat: "x.x.x.x.x.x.x.x.", toms: "x.xo.xo.x.xo.xo.",
    bass: "x.xx.xx.x.xx.xx.", arp: "x.x.x.x.x.x.x.x.", bell: "x.......x.......",
    pad: 1, cutoff: 2200, lead: "sawtooth", leadRelease: 0.18
  },
  // Literary fiction: slow, piano-like notes over gentle seventh chords.
  literary: {
    bpm: 70, scale: "major", chords: [0, 3, 5, 4],
    kick: REST, snare: REST, hat: REST,
    bass: "x.......x.......", arp: "x..x..x.x..x..x.", bell: REST,
    pad: 0.7, cutoff: 1400, lead: "triangle", leadRelease: 0.8, sevenths: true
  },
  // Nonfiction: tidy and focused, clean sine blips on a steady beat.
  nonfiction: {
    bpm: 112, scale: "dorian", chords: [0, 3, 0, 4],
    kick: "x...x...x...x...", snare: "....x.......x...", hat: "..x...x...x...x.",
    bass: "x..x..x...x..x..", arp: "x.x.x.x.x.x.x.x.", bell: "x.......x.......",
    pad: 0.5, cutoff: 1600, lead: "sine", leadRelease: 0.12
  }
};

const SLIDE_MOODS: Record<WrappedSlideKind, MoodName> = {
  intro: "rise",
  empty: "hush",
  minutes: "drive",
  topBook: "glow",
  pullBooks: "glow",
  topBooks: "bounce",
  fastest: "rush",
  author: "groove",
  narrator: "groove",
  genres: "bounce",
  clock: "night",
  rhythm: "drive",
  speed: "rush",
  finished: "anthem",
  summary: "glow"
};

/** A genres slide plays its theme's mood; every other slide has its own. */
export function moodForSlide(slide: Pick<WrappedSlide, "kind" | "theme">): MoodName {
  return slide.theme ?? SLIDE_MOODS[slide.kind];
}

/** A key a few semitones either side of A, chosen by the listener's name. */
export function keyOffsetFor(seed: string): number {
  let hash = 2166136261;
  for (let index = 0; index < seed.length; index += 1) {
    hash ^= seed.charCodeAt(index);
    hash = Math.imul(hash, 16777619);
  }
  return ((hash >>> 0) % 8) - 3;
}

/** The semitone offsets of a chord built on a scale degree, from the root. */
export function chordTones(scale: ScaleName, degree: number, sevenths = false): number[] {
  const steps = SCALES[scale];
  return (sevenths ? [0, 2, 4, 6] : [0, 2, 4]).map((third) => {
    const position = degree + third;
    return steps[position % 7] + 12 * Math.floor(position / 7);
  });
}

/**
 * White noise for the drums and a decaying noise burst for the reverb. The
 * context lasts the life of the page, so they are made once per context.
 */
const buffersByContext = new WeakMap<BaseAudioContext, { noise: AudioBuffer; impulse: AudioBuffer }>();
function sharedBuffers(context: BaseAudioContext) {
  let buffers = buffersByContext.get(context);
  if (buffers) return buffers;
  const noise = context.createBuffer(1, context.sampleRate * 2, context.sampleRate);
  const samples = noise.getChannelData(0);
  for (let index = 0; index < samples.length; index += 1) samples[index] = Math.random() * 2 - 1;
  const length = Math.floor(context.sampleRate * 2.6);
  const impulse = context.createBuffer(2, length, context.sampleRate);
  for (let channel = 0; channel < 2; channel += 1) {
    const data = impulse.getChannelData(channel);
    for (let index = 0; index < length; index += 1) data[index] = (Math.random() * 2 - 1) * (1 - index / length) ** 3;
  }
  buffers = { noise, impulse };
  buffersByContext.set(context, buffers);
  return buffers;
}

const midiToHz = (note: number) => 440 * 2 ** ((note - 69) / 12);

const MUTED_KEY = "operalibre.wrapped.muted";

export function readMusicMuted(): boolean {
  try {
    return window.localStorage.getItem(MUTED_KEY) === "true";
  } catch {
    return false;
  }
}

export function writeMusicMuted(muted: boolean) {
  try {
    window.localStorage.setItem(MUTED_KEY, String(muted));
  } catch {
    // The choice just lasts this session.
  }
}

// ---------------------------------------------------------------------------

type AudioSessionNavigator = Navigator & { audioSession?: { type: string } };

export class WrappedMusic {
  readonly context: BaseAudioContext;
  private readonly live: AudioContext | null;
  private readonly master: GainNode;
  /** The last stage before the speakers, where a recording taps in. */
  private readonly output: AudioNode;
  private recording: MediaStreamAudioDestinationNode | null = null;
  private readonly onBeat: (strength: number) => void;
  private readonly reverb: ConvolverNode;
  private readonly reverbSend: GainNode;
  private readonly delay: DelayNode;
  private readonly delaySend: GainNode;
  private readonly noise: AudioBuffer;
  private readonly root: number;
  private mood: Mood;
  private pending: Mood | null = null;
  private step = 0;
  private bar = 0;
  private nextTime = 0;
  private timer = 0;
  private muted: boolean;
  private disposed = false;
  private readonly beatTimers = new Set<number>();
  private readonly previousSession: string | null;
  private readonly onVisibility = () => {
    if (document.hidden) void this.live?.suspend();
    else if (!this.muted) void this.live?.resume().then(this.syncTimer);
  };
  /** Notes are laid down only while the context runs: not muted, hidden or held back. */
  private readonly syncTimer = () => {
    if (this.disposed || this.context.state !== "running") {
      window.clearInterval(this.timer);
      this.timer = 0;
    } else if (!this.timer && !this.muted) {
      // The clock stood still in between, so nothing has piled up; start just ahead of it.
      this.nextTime = Math.max(this.nextTime, this.context.currentTime + 0.05);
      this.timer = window.setInterval(() => this.schedule(), 25);
      this.schedule();
    }
  };

  private constructor(context: BaseAudioContext, seed: string, muted: boolean, onBeat: (strength: number) => void) {
    this.context = context;
    this.onBeat = onBeat;
    this.live = context instanceof AudioContext ? context : null;
    this.root = 45 + keyOffsetFor(seed);
    this.muted = muted;
    this.mood = MOODS.rise;

    // iOS keeps web audio silent under the ringer switch unless the page
    // declares it is playing media. Put back whatever was there on close.
    const session = this.live ? (navigator as AudioSessionNavigator).audioSession : undefined;
    this.previousSession = session?.type ?? null;
    if (session) {
      try {
        session.type = "playback";
      } catch {
        // Older WebKit: the ringer switch wins.
      }
    }

    this.master = context.createGain();
    this.master.gain.value = 0;
    const compressor = context.createDynamicsCompressor();
    compressor.threshold.value = -14;
    compressor.ratio.value = 4;
    // A fast, hard second stage so stacked hits never clip the output.
    const limiter = context.createDynamicsCompressor();
    limiter.threshold.value = -4;
    limiter.knee.value = 0;
    limiter.ratio.value = 20;
    limiter.attack.value = 0.001;
    limiter.release.value = 0.08;
    this.master.connect(compressor).connect(limiter).connect(context.destination);
    this.output = limiter;

    const buffers = sharedBuffers(context);
    this.noise = buffers.noise;
    this.reverb = context.createConvolver();
    this.reverb.buffer = buffers.impulse;
    this.reverbSend = context.createGain();
    this.reverbSend.gain.value = 0.32;
    this.reverbSend.connect(this.reverb).connect(this.master);

    this.delay = context.createDelay(2);
    const feedback = context.createGain();
    feedback.gain.value = 0.34;
    const darken = context.createBiquadFilter();
    darken.type = "lowpass";
    darken.frequency.value = 2600;
    this.delay.connect(darken).connect(feedback).connect(this.delay);
    this.delaySend = context.createGain();
    this.delaySend.gain.value = 0.22;
    this.delaySend.connect(this.delay);
    darken.connect(this.master);
    this.setDelayTime();

    if (this.live) document.addEventListener("visibilitychange", this.onVisibility);
  }

  /** Start the soundtrack, or return null where Web Audio is missing. */
  static start(seed: string, muted: boolean, onBeat: (strength: number) => void): WrappedMusic | null {
    const context = takeWrappedAudioContext();
    if (!context) return null;
    const music = new WrappedMusic(context, seed, muted, onBeat);
    music.nextTime = context.currentTime + 0.08;
    context.addEventListener("statechange", music.syncTimer);
    if (muted) {
      void context.suspend();
    } else {
      music.syncTimer();
      music.fadeTo(0.8, 1.2);
    }
    return music;
  }

  /** Switch mood on the next beat, with a riser into it. */
  setMood(name: MoodName) {
    const next = MOODS[name];
    if (next === this.mood && !this.pending) return;
    this.pending = next;
    if (this.muted) return;
    // The switch lands on the next beat; the riser is timed to arrive with it.
    const sixteenth = 60 / this.mood.bpm / 4;
    const beat = this.nextTime + ((4 - (this.step % 4)) % 4) * sixteenth;
    const now = this.context.currentTime;
    if (beat - now > 0.15) this.riser(now, beat - now);
  }

  setMuted(muted: boolean) {
    this.muted = muted;
    if (muted) {
      this.fadeTo(0, 0.25);
      window.setTimeout(() => {
        if (this.muted && !this.disposed) void this.live?.suspend();
      }, 300);
    } else {
      void this.live?.resume().then(() => {
        this.syncTimer();
        this.fadeTo(0.8, 0.4);
      });
    }
  }

  /** The soundtrack as a media stream, for recording a share video with sound. */
  recordingStream(): MediaStream | null {
    if (!this.live || this.disposed) return null;
    if (!this.recording) {
      this.recording = this.live.createMediaStreamDestination();
      this.output.connect(this.recording);
    }
    return this.recording.stream;
  }

  get isMuted() {
    return this.muted;
  }

  /** Whether the context is actually running; a blocked start leaves it suspended. */
  get running() {
    return this.context.state === "running";
  }

  /** Try again from inside a tap, for a start the browser held back. */
  resume() {
    if (this.muted) return;
    void this.live?.resume().then(() => {
      this.syncTimer();
      this.fadeTo(0.8, 0.6);
    });
  }

  dispose() {
    if (this.disposed) return;
    this.disposed = true;
    this.context.removeEventListener("statechange", this.syncTimer);
    this.syncTimer();
    for (const timer of this.beatTimers) window.clearTimeout(timer);
    document.removeEventListener("visibilitychange", this.onVisibility);
    this.fadeTo(0, 0.5);
    window.setTimeout(() => {
      // Off the shared context entirely, so the next showing starts clean.
      this.master.disconnect();
      this.output.disconnect();
    }, 600);
    if (this.live) releaseWrappedAudioContext(650);
    const session = (navigator as AudioSessionNavigator).audioSession;
    if (session && this.previousSession !== null) {
      try {
        session.type = this.previousSession;
      } catch {
        // Nothing to restore.
      }
    }
  }

  private fadeTo(level: number, seconds: number) {
    const now = this.context.currentTime;
    this.master.gain.cancelScheduledValues(now);
    this.master.gain.setValueAtTime(this.master.gain.value, now);
    this.master.gain.linearRampToValueAtTime(level, now + seconds);
  }

  private setDelayTime() {
    // A dotted eighth: the echo lands between the beats.
    this.delay.delayTime.value = (60 / this.mood.bpm) * 0.75;
  }

  private schedule() {
    if (this.context.state !== "running") return;
    while (this.nextTime < this.context.currentTime + 0.12) {
      if (this.pending && this.step % 4 === 0) {
        this.mood = this.pending;
        this.pending = null;
        this.step = 0;
        this.bar = 0;
        this.setDelayTime();
        this.crash(this.nextTime);
      }
      this.playStep(this.step, this.nextTime);
      const sixteenth = 60 / this.mood.bpm / 4;
      this.nextTime += sixteenth;
      this.step += 1;
      if (this.step % 16 === 0) this.bar += 1;
    }
  }

  private playStep(step: number, time: number) {
    const mood = this.mood;
    const index = step % 16;
    const degree = mood.chords[this.bar % mood.chords.length];
    const tones = chordTones(mood.scale, degree, mood.sevenths);
    const on = (pattern: string | undefined) => pattern?.[index] === "x" || pattern?.[index] === "o";
    const sixteenth = 60 / mood.bpm / 4;
    // Swing: the eighth that falls between beats lands a little late.
    if (mood.swing && index % 4 === 2) time += mood.swing * sixteenth;

    if (on(mood.kick)) {
      this.kick(time, mood.kickLevel ?? 0.95);
      this.beatAt(time, index % 8 === 0 ? 1 : 0.6);
    }
    if (on(mood.snare)) this.snare(time);
    if (on(mood.hat)) this.hat(time, index % 4 === 2 ? 0.16 : 0.09);
    if (on(mood.toms)) this.tom(time, mood.toms?.[index] === "o" ? 82 : 118);
    if (on(mood.bass)) {
      // A walking bass climbs the chord a beat at a time.
      const walked = mood.walk ? tones[Math.floor(index / 4) % tones.length] : tones[0];
      this.bass(this.root - 12 + walked + (mood.bass[index] === "o" ? 12 : 0), time, mood);
    }
    if (on(mood.arp)) {
      // Up through the chord over two octaves, then back down.
      const run = [0, 1, 2, 3, 4, 5, 4, 3];
      const position = run[step % run.length];
      const note = this.root + 12 + tones[position % tones.length] + 12 * Math.floor(position / tones.length);
      this.pluck(note, time, mood);
    }
    if (on(mood.bell)) {
      const top = tones[(this.bar + Math.floor(index / 4)) % tones.length];
      this.bell(this.root + 24 + top, time, mood.wobble ?? 0);
    }
    if (index === 0 && mood.pad > 0) this.pad(tones, time, sixteenth * 16, mood);
    if (index === 0 && mood.drone) this.drone(tones[0], time, sixteenth * 16, mood.drone);
  }

  private beatAt(time: number, strength: number) {
    const delay = Math.max(0, (time - this.context.currentTime) * 1000);
    const timer = window.setTimeout(() => {
      this.beatTimers.delete(timer);
      if (!this.muted && !this.disposed) this.onBeat(strength);
    }, delay);
    this.beatTimers.add(timer);
  }

  private envelope(gain: GainNode, time: number, peak: number, attack: number, release: number) {
    gain.gain.setValueAtTime(0.0001, time);
    gain.gain.exponentialRampToValueAtTime(peak, time + attack);
    gain.gain.exponentialRampToValueAtTime(0.0001, time + attack + release);
  }

  private kick(time: number, level: number) {
    const osc = this.context.createOscillator();
    const gain = this.context.createGain();
    osc.frequency.setValueAtTime(150, time);
    osc.frequency.exponentialRampToValueAtTime(42, time + 0.14);
    this.envelope(gain, time, level, 0.004, 0.36);
    osc.connect(gain).connect(this.master);
    osc.start(time);
    osc.stop(time + 0.42);
  }

  private noiseHit(time: number, type: BiquadFilterType, frequency: number, level: number, release: number, send = 0) {
    const source = this.context.createBufferSource();
    source.buffer = this.noise;
    const filter = this.context.createBiquadFilter();
    filter.type = type;
    filter.frequency.value = frequency;
    const gain = this.context.createGain();
    this.envelope(gain, time, level, 0.002, release);
    source.connect(filter).connect(gain).connect(this.master);
    if (send) {
      const wet = this.context.createGain();
      wet.gain.value = send;
      gain.connect(wet).connect(this.reverbSend);
    }
    source.start(time, Math.random() * 1.5);
    source.stop(time + release + 0.05);
  }

  private snare(time: number) {
    this.noiseHit(time, "bandpass", 1900, 0.42, 0.18, 0.5);
    const body = this.context.createOscillator();
    body.type = "triangle";
    body.frequency.setValueAtTime(210, time);
    body.frequency.exponentialRampToValueAtTime(140, time + 0.08);
    const gain = this.context.createGain();
    this.envelope(gain, time, 0.25, 0.002, 0.1);
    body.connect(gain).connect(this.master);
    body.start(time);
    body.stop(time + 0.14);
  }

  /** A tuned drum that sags in pitch as it rings, like a timpani. */
  private tom(time: number, frequency: number) {
    const osc = this.context.createOscillator();
    osc.type = "sine";
    osc.frequency.setValueAtTime(frequency * 1.6, time);
    osc.frequency.exponentialRampToValueAtTime(frequency, time + 0.06);
    const gain = this.context.createGain();
    this.envelope(gain, time, 0.5, 0.003, 0.55);
    osc.connect(gain);
    gain.connect(this.master);
    const wet = this.context.createGain();
    wet.gain.value = 0.4;
    gain.connect(wet).connect(this.reverbSend);
    osc.start(time);
    osc.stop(time + 0.6);
    this.noiseHit(time, "lowpass", 900, 0.12, 0.08);
  }

  private hat(time: number, level: number) {
    this.noiseHit(time, "highpass", 7500, level, 0.045);
  }

  private crash(time: number) {
    this.noiseHit(time, "highpass", 4200, 0.16, 1.6, 0.6);
  }

  /** White noise swept up a band-pass, landing on the next downbeat. */
  private riser(time: number, seconds: number) {
    const source = this.context.createBufferSource();
    source.buffer = this.noise;
    const filter = this.context.createBiquadFilter();
    filter.type = "bandpass";
    filter.Q.value = 3;
    filter.frequency.setValueAtTime(300, time);
    filter.frequency.exponentialRampToValueAtTime(7000, time + seconds);
    const gain = this.context.createGain();
    gain.gain.setValueAtTime(0.0001, time);
    gain.gain.exponentialRampToValueAtTime(0.22, time + seconds * 0.9);
    gain.gain.exponentialRampToValueAtTime(0.0001, time + seconds + 0.08);
    source.connect(filter).connect(gain).connect(this.reverbSend);
    gain.connect(this.master);
    source.start(time);
    source.stop(time + seconds + 0.1);
  }

  private bass(note: number, time: number, mood: Mood) {
    const osc = this.context.createOscillator();
    osc.type = "sawtooth";
    osc.frequency.value = midiToHz(note);
    const filter = this.context.createBiquadFilter();
    filter.type = "lowpass";
    filter.Q.value = 6;
    filter.frequency.setValueAtTime(Math.min(1400, mood.cutoff * 0.6), time);
    filter.frequency.exponentialRampToValueAtTime(140, time + 0.22);
    const gain = this.context.createGain();
    this.envelope(gain, time, 0.32, 0.006, 0.26);
    osc.connect(filter).connect(gain).connect(this.master);
    osc.start(time);
    osc.stop(time + 0.3);
  }

  private pluck(note: number, time: number, mood: Mood) {
    const release = mood.leadRelease ?? 0.2;
    const osc = this.context.createOscillator();
    osc.type = mood.lead ?? "square";
    osc.frequency.value = midiToHz(note);
    const filter = this.context.createBiquadFilter();
    filter.type = "lowpass";
    filter.frequency.setValueAtTime(mood.cutoff, time);
    filter.frequency.exponentialRampToValueAtTime(300, time + Math.max(0.06, release * 0.9));
    const gain = this.context.createGain();
    // Rounder waves carry less energy at the same level; even them out.
    const level = osc.type === "sine" ? 0.13 : osc.type === "triangle" ? 0.11 : osc.type === "sawtooth" ? 0.06 : 0.075;
    this.envelope(gain, time, level, 0.004, release);
    osc.connect(filter).connect(gain);
    gain.connect(this.master);
    gain.connect(this.delaySend);
    gain.connect(this.reverbSend);
    osc.start(time);
    osc.stop(time + release + 0.06);
  }

  /** Two sines a little out of a whole ratio: a glassy bell. */
  private bell(note: number, time: number, wobble: number) {
    const gain = this.context.createGain();
    this.envelope(gain, time, 0.09, 0.003, 1.4);
    const detune = wobble ? (Math.random() * 2 - 1) * wobble : 0;
    for (const [ratio, level] of [[1, 1], [2.76, 0.35]] as const) {
      const osc = this.context.createOscillator();
      osc.frequency.value = midiToHz(note) * ratio;
      osc.detune.value = detune;
      const partial = this.context.createGain();
      partial.gain.value = level;
      osc.connect(partial).connect(gain);
      osc.start(time);
      osc.stop(time + 1.5);
    }
    gain.connect(this.master);
    gain.connect(this.reverbSend);
    gain.connect(this.delaySend);
  }

  /** A bar-long chord of detuned saws, swelling in and out. */
  private pad(tones: number[], time: number, length: number, mood: Mood) {
    const filter = this.context.createBiquadFilter();
    filter.type = "lowpass";
    filter.frequency.value = mood.cutoff * 0.8;
    const gain = this.context.createGain();
    const peak = 0.05 * mood.pad;
    gain.gain.setValueAtTime(0.0001, time);
    gain.gain.exponentialRampToValueAtTime(peak, time + Math.min(0.6, length * 0.3));
    gain.gain.setValueAtTime(peak, time + length * 0.8);
    gain.gain.exponentialRampToValueAtTime(0.0001, time + length + 0.4);
    filter.connect(gain);
    gain.connect(this.master);
    gain.connect(this.reverbSend);
    for (const tone of tones) {
      for (const detune of [-9, 8]) {
        const osc = this.context.createOscillator();
        osc.type = "sawtooth";
        osc.frequency.value = midiToHz(this.root + 12 + tone);
        osc.detune.value = detune;
        osc.connect(filter);
        osc.start(time);
        osc.stop(time + length + 0.5);
      }
    }
  }

  /** A low root and fifth, slightly apart so they beat slowly against each other. */
  private drone(tone: number, time: number, length: number, level: number) {
    const gain = this.context.createGain();
    const peak = 0.09 * level;
    gain.gain.setValueAtTime(0.0001, time);
    gain.gain.exponentialRampToValueAtTime(peak, time + Math.min(1, length * 0.4));
    gain.gain.setValueAtTime(peak, time + length * 0.85);
    gain.gain.exponentialRampToValueAtTime(0.0001, time + length + 0.6);
    gain.connect(this.master);
    gain.connect(this.reverbSend);
    for (const [interval, detune] of [[0, 0], [0, 7], [7, -5]] as const) {
      const osc = this.context.createOscillator();
      osc.type = interval ? "sine" : "triangle";
      osc.frequency.value = midiToHz(this.root - 24 + tone + interval);
      osc.detune.value = detune;
      osc.connect(gain);
      osc.start(time);
      osc.stop(time + length + 0.7);
    }
  }
}
