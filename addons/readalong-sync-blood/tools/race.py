#!/usr/bin/env python3
"""race.py SOUND_FOLDER MODELS_FOLDER ROUNDS PROGRAM...   how fast each PROGRAM hears the longer recordings of make_audio.sh,
taking turns, starting anew for each and with the threads it takes by itself. One ending in .mjs is run with Node."""
import os, pathlib, statistics, subprocess, sys, tempfile, time
sounds, models, rounds = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2]).resolve(), int(sys.argv[3]); out = pathlib.Path(tempfile.mkdtemp(prefix="opl-race-")) / "o.json"
env = {**os.environ, "OPERALIBRE_READALONG_MODELS": str(models)}; took = {p: [] for p in sys.argv[4:]}
wavs = [p for p in sorted(sounds.glob("*.wav")) if p.stat().st_size > 400_000 and p.name != "stereo44.wav"]; long = sum(p.stat().st_size for p in wavs) / 32000
for _ in range(rounds):
    for program, times in took.items():
        t = time.time()
        for w in wavs: subprocess.run([*(["node"] if program.endswith(".mjs") else []), program, "transcribe", str(w), str(out), "--model=parakeet-tdt-110m"], env=env, check=True, stdout=subprocess.DEVNULL)
        times.append(time.time() - t)
for program, times in took.items(): m = statistics.median(times); print(f"{program}: {m:.1f} s for {long:.0f} s of speech, {long / m:.0f} times as fast ({min(times):.1f} to {max(times):.1f} s)")
