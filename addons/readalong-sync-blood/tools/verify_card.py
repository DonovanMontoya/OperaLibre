#!/usr/bin/env python3
"""verify_card.py RECOGNIZER MODELS SPEECH.wav [layout|answers|faults|lasting]...   the graphics card part of the recogniser, on a machine that need
not have a card. MODELS holds parakeet-tdt-110m and, for one more answer, whisper.cpp-tiny. SPEECH.wav is English, a minute or more.

layout   what recognizer/card.c says of Vulkan's structures, against Khronos' own header (Debian's libvulkan-dev, or VULKAN=folder)
answers  the trial and the words from the card that the processor plays (Debian's mesa-vulkan-drivers)
faults   drivers that are missing, crash, never answer or fail in the middle: the words come all the same, from the processor
lasting  a driver that takes the program down each time, and a card that serves each time

Without a part all four are done in turn. They do not need each other, so they may also run side by side."""
import concurrent.futures, difflib, json, os, pathlib, re, shutil, subprocess, sys, tempfile, time, wave
if len(sys.argv) < 4: sys.exit("Usage: verify_card.py RECOGNIZER MODELS SPEECH.wav [layout|answers|faults|lasting]...")
HERE = pathlib.Path(__file__).resolve().parent.parent; bad = 0
rec, models, speech = (pathlib.Path(a).resolve() for a in sys.argv[1:4]); only = sys.argv[4:] or ["layout", "answers", "faults", "lasting"]; tmp = pathlib.Path(tempfile.mkdtemp(prefix="opl-card-"))
FAST, TINY = "parakeet-tdt-110m", "whisper.cpp-tiny"


def check(what, ok, more=""):
    global bad; bad += not ok; print(("ok   " if ok else "FAIL ") + what, more, flush=True)


def home(name):
    """A folder of its own for each test: the models, and whatever is kept beside them."""
    d = tmp / name; d.mkdir()
    for m in (FAST, TINY):
        if (models / m).is_dir(): (d / m).symlink_to(models / m)
    return d


def setup(d, setting="", fault=""):
    env = {"HOME": str(d), "PATH": "/usr/bin", "OPERALIBRE_READALONG_MODELS": str(d), "OPERALIBRE_RECOGNIZER_CARD": setting, "DISPLAY": ":0", "WAYLAND_DISPLAY": "wayland-0"}
    if fault: env |= {"LD_LIBRARY_PATH": str(tmp / "fake"), "FAULT": fault, "REAL_VULKAN": real}
    return env


def run(d, *args, setting="", fault="", limit=100, one=False):
    """`one`: on two processors at most, where the recogniser has one thread and takes one piece of the sound after the other."""
    few = ["taskset", "-c", ",".join(map(str, sorted(os.sched_getaffinity(0))[:2]))] if one else []
    env = setup(d, setting, fault); t = time.time(); p = subprocess.run([*few, rec, *map(str, args)], env=env, capture_output=True, text=True, timeout=limit); p.took = time.time() - t; return p


def hear(d, model=FAST, **more):
    o = d / "o.json"; o.unlink(missing_ok=True)
    p = run(d, "transcribe", speech, o, *([f"--model={model}"] if model == FAST else ["--engine=whisper", "--whisper.model=tiny", "--language=en"]), **more)
    p.out = o.read_text(encoding="utf-8") if o.exists() else ""; return p


def words(text):
    out = []
    def go(x):
        if isinstance(x, list): [go(i) for i in x]
        elif x.get("type") == "word": out.append((re.sub(r"\W", "", x["text"].lower()), x["startTime"]))
        else: go(x.get("timeline", []))
    go(json.loads(text)); return out


def apart(ours, theirs):
    """How many words both have, how many each has, and by how much the same ones are apart at most."""
    a, b = words(ours), words(theirs); same = [(i + n, j + n) for i, j, size in difflib.SequenceMatcher(None, [w for w, _ in a], [w for w, _ in b], autojunk=False).get_matching_blocks() for n in range(size)]
    return len(same), len(a), len(b), max((abs(a[i][1] - b[j][1]) for i, j in same), default=9.0)


def noted(d, model=FAST): f = d / f"card-{model}.json"; return json.loads(f.read_text(encoding="utf-8")) if f.exists() else {}


real = next((l.split("=> ")[1] for l in subprocess.run(["/sbin/ldconfig", "-p"], capture_output=True, text=True).stdout.splitlines() if "libvulkan.so.1 " in l and ("x86-64" in l or "AArch64" in l)), "")
if "layout" in only:
    source = (HERE / "recognizer/card.c").read_text(encoding="utf-8"); own = source[source.index("typedef struct { int32_t sType"):source.index("// Every function of Vulkan's")]
    lines = ["#include <stdio.h>", f'#include "{HERE}/recognizer/card.c"', "int main(void) {"]
    for body, name in re.findall(r"^typedef struct \{ (.*?) \} (Vk\w+);$", own, re.M):
        # Fields that stand for others that are not used here carry other names, and are only measured by the whole.
        fields = [f for part in body.split(";") for f in re.findall(r"(\w+)(?:\[\w+\])*\s*(?:,|$)", part.strip()) if f not in ("before", "after", "align", "sparseProperties")]
        lines.append(f'  printf("{name} %zu\\n", sizeof({name}));')
        lines += [f'  printf("{name}.{f} %zu %zu\\n", offsetof({name}, {f}), sizeof((({name} *)0)->{f}));' for f in fields]
    enum = source[source.index("enum { VK_SUCCESS"):]; names = re.findall(r"(VK_\w+) = ", enum[:enum.index("};")])
    lines += [f'  printf("{n} %lld\\n", (long long){n});' for n in names]
    # Places that were never given out are refused, and not looked up beside the table.
    for n in ("-1", "0", "4096", "2000000000"):
        for call in (f"opl_card_put(4, {n}, 0, (const uint8_t *)few, 1)", f"opl_card_get(4, {n}, 0, (uint8_t *)few, 1)", f"opl_card_copy({n}, 0, 0, 0, 0)", f"opl_card_copy(0, 0, {n}, 0, 0)"): lines.append(f'  {{ float few[1] = {{ 0 }}; card.broken = 0; printf("refused %d\\n", {call}); }}')
    # Only floats are read back: a place that is there, and things of another size.
    lines += ['  { static uint8_t much[64]; uint8_t few[8]; card.broken = 0; card.part_count = card.room_count = 1; card.parts[0] = (Part){ 0, 0, 64 }; card.rooms[0].mapped = much;',
              '    printf("floats %d\\n", opl_card_get(4, 0, 0, few, 2)); printf("bytes %d\\n", opl_card_get(1, 0, 0, few, 8)); }', "}"]
    (tmp / "say.c").write_text("\n".join(lines)); (tmp / "none.c").write_text("#include <stdint.h>\nconst uint32_t *const opl_card_programs[1]; const uint32_t opl_card_program_sizes[1], opl_card_program_count;\n"); said = []
    for more in ([], ["-DOPL_CARD_CHECK", *([f"-I{os.environ['VULKAN']}"] if "VULKAN" in os.environ else [])]):
        subprocess.run([os.environ.get("CC", "cc"), "-w", *more, str(tmp / "say.c"), str(tmp / "none.c"), "-o", str(tmp / "say"), "-ldl"], check=True); said.append(subprocess.run([str(tmp / "say")], capture_output=True, text=True, check=True).stdout.splitlines())
    off = [f"{a} / {b}" for a, b in zip(*said) if a != b]
    check("structures and numbers as Khronos has them", len(said[0]) == len(said[1]) > 200 and not off, f"{len(said[0])} compared {'; '.join(off[:5])}")
    check("places that were never given out are refused", said[0].count("refused -1") == 16, f"{said[0].count('refused -1')} of 16")
    check("only floats are read back", {"floats 0", "bytes -1"} <= {*said[0]}, said[0][-2:])

if "answers" in only:
    def heard(model):
        d = home(f"answers-{model}"); t = json.loads(run(d, "probe", model, "--provider=card", setting="software").stdout); return model, t, hear(d, model, setting="off"), hear(d, model, setting="software")
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        for model, t, ours, theirs in pool.map(heard, [m for m in (FAST, TINY) if (models / m).is_dir()]):
            check(f"{model}: the trial says that the card serves", t["why"] == "" and t["card"] != "" and t["there"] > 0 < t["here"], json.dumps(t))
            same, a, b, late = apart(ours.out, theirs.out)
            check(f"{model}: the same words at the same times", a > 100 and same >= 0.97 * max(a, b) and late < 0.25 and ours.out != "", f"{same} of {a} and {b}, at most {late:.2f} s apart")

if {"faults", "lasting"} & {*only}:
    (tmp / "fake").mkdir(); subprocess.run([os.environ.get("CC", "cc"), "-w", "-shared", "-fPIC", str(HERE / "tools/fake_vulkan.c"), "-o", str(tmp / "fake/libvulkan.so.1"), "-ldl"], check=True)
    right = hear(home("right"), setting="off").out; assert right

if "faults" in only:
    # What the trial says of a driver, and that the words come from the processor.
    def refused(name, fault, why, longest=60):
        d = home(name); p = hear(d, fault=fault); t = noted(d); return name, p.returncode == 0 and p.out == right and re.search(why, t.get("why", "")) and p.took < longest, f"{p.took:.1f} s, noted: {t.get('why')}"
    # A card that was tried before and is used now, until it fails: the same words, and a note.
    # With `rest`, what the card had heard until then stays, and only the rest is heard once more.
    def failing(name, fault, why, rest=False):
        d = home(name); name_ = json.loads(run(d, "probe", FAST, "--provider=card", fault="card").stdout)["card"]
        (d / f"card-{FAST}.json").write_text(json.dumps({"program": PROGRAM, "card": name_, "ready": 0.1, "there": 0.1, "here": 99.0, "why": "", "at": time.time(), "begun": 0}))
        p = hear(d, fault=fault, one=rest); t = noted(d); same, a, b, late = apart(right, p.out) if p.out else (0, 1, 1, 9.0)
        return name, p.returncode == 0 and (p.out != right and same >= 0.97 * max(a, b) and late < 0.25 if rest else p.out == right) and t["card"] == "failed" and re.search(why, t["why"]), f"{p.took:.1f} s, noted: {t.get('why')}"
    PROGRAM = re.search(r'TRIAL: str = "([^"]+)"', (HERE / "recognizer/card_use.blood").read_text(encoding="utf-8"))[1]
    jobs = [(refused, "no card but the processor's", "none", "no card"), (refused, "a driver that crashes", "crash", "did not survive"), (refused, "a driver that never answers", "hang", "did not survive", 30),
            (refused, "a card without memory", "card,room=3", "vkAllocateMemory -2"), (refused, "a card that is lost in the trial", "card,lost=12", "vkQueueSubmit -4"), (refused, "a card that leaves out every 40th program", "card,skip=40", "off by|no number"), (refused, "a card that answers with what is no number", "card,odd=12", "no number"),
            (failing, "a card that is lost while it is used", "card,lost=30", "vkQueueSubmit -4"), (failing, "a card that stops answering while it is used", "card,late=30", "vkWaitForFences 2"), (failing, "a card whose memory is taken when it is used", "card,room=2", "vkAllocateMemory -2"),
            (failing, "a card whose answers stop being numbers while it is used", "card,odd=30", "no number"), (failing, "a card that is lost after the first piece", "card,lost=30", "vkQueueSubmit -4", True)]
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        for what, ok, more in pool.map(lambda j: j[0](*j[1:]), jobs): check(what, bool(ok), more)

if "lasting" in only:
    tried = json.loads(run(home("tried"), "probe", FAST, "--provider=card", fault="card").stdout) | {"there": 0.1, "here": 99.0}
    def begin(name, begun): d = home(name); (d / f"card-{FAST}.json").write_text(json.dumps(tried | {"begun": begun})); return d
    # A driver that passed the trial and takes the program down in use, or when it is opened since it was updated: that is noted the first and
    # the second time. The third time the trial is done again, and finds out without harm. After five the driver is not asked at all.
    def dying(fault, begun): d = begin(f"dies-{fault}-{begun}", begun); p = hear(d, fault="card," + fault); return p.returncode, noted(d).get("begun"), p.out == right, noted(d).get("why")
    # The same when somebody only stopped listening: the trial goes well, and says what is so here, that the processor is faster.
    def stopped(): d = begin("stopped", 2); p = hear(d, fault="card"); return p, noted(d)
    # Another card than the one that was tried is tried first.
    def another():
        d = begin("another", 2); f = d / f"card-{FAST}.json"; f.write_text(json.dumps(tried | {"card": "another|1|2|3", "begun": 2})); p = hear(d, fault="card"); return p, noted(d)
    # A card that serves is used again and again. All of it is heard on a card that the processor plays, beside the other tests:
    # 55 to 66 s on GitHub's faster machines, and more than 100 s on those that play it half as fast.
    def serving(begun): d = begin("serves", begun); return hear(d, fault="card", limit=300), noted(d), d
    # One program for many sounds: how often the card is noted as begun after each, and what is noted when a later one takes the program down.
    # They are short, however long SPEECH.wav is, so that the driver is not yet at its 100th order when the first ends.
    def staying():
        with wave.open(str(speech)) as w, wave.open(str(tmp / "short.wav"), "wb") as o: o.setparams(w.getparams()); o.writeframes(w.readframes(45 * w.getframerate()))
        d = begin("stays", 1); env = setup(d, fault="card,die=100"); seen = []
        with subprocess.Popen([rec, "serve", f"--model={FAST}"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True) as p:
            for n in range(9):
                try: p.stdin.write(json.dumps({"audio": str(tmp / "short.wav"), "output": str(d / f"{n}.json")}) + "\n"); p.stdin.flush()
                except BrokenPipeError: break
                line = next((l for l in p.stdout if "ok" in l), "")
                seen.append(noted(d)["begun"])
                if not line: break
        return p.returncode, seen
    with concurrent.futures.ThreadPoolExecutor(4) as pool: served, stays, other, stop, *falls = pool.submit(serving, 1), pool.submit(staying), pool.submit(another), pool.submit(stopped), *(pool.submit(dying, *a) for a in (("die=10", 0), ("crash", 1), ("crash", 2), ("hang", 2), ("die=10", 5)))
    a, b, c, h, five = (f.result() for f in falls); q, n, _ = served.result()
    check("a driver that takes the program down is noted before, in use and when it is opened", a[0] < 0 and a[1] == 1 and b[0] < 0 and b[1] == 2, f"{a}, {b}")
    check("after two uses without an end the trial finds out that it crashes or never answers", all(x[0] == 0 and x[2] and "did not survive the trial" in x[3] for x in (c, h)), f"{c}, {h}")
    check("after five the card is left alone", five[0] == 0 and five[2] and "the last 5 sounds" in five[3], five)
    check("a card that serves is used, and stays noted as one", q.returncode == 0 and q.out not in ("", right) and n["why"] == "" and n["begun"] == 0, f"{q.took:.1f} s")
    p, n = stop.result(); check("a card that somebody stopped twice is tried again, and not given up", p.returncode == 0 and p.out == right and n["why"] == "" and n["begun"] == 0 and n["here"] != 99, f"{p.took:.1f} s, {n}")
    p, n = other.result(); check("another card than the one that was tried is tried first", p.returncode == 0 and p.out == right and n["card"] == tried["card"] and n["begun"] == 0, f"{p.took:.1f} s, {n}")
    r, seen = stays.result(); check("a program that hears one sound after the other notes each", r < 0 and len(seen) > 1 and seen == [0] * (len(seen) - 1) + [1], f"{r}, begun after each: {seen}")
shutil.rmtree(tmp); sys.exit(bool(bad))
