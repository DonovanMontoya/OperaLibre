"""Check Blood's password hashes and tokens against the Rust crates, in both directions.
Usage: python3 -I verify_credentials.py BLOOD_PROBE RUST_ORACLE"""
import random, subprocess, sys

blood, rust = sys.argv[1:3]
r = random.Random(3)


def run(exe, lines):
    p = subprocess.run([exe], input="\n".join(lines) + "\n", capture_output=True, text=True, check=True)
    return p.stdout.splitlines()


alphabet = "abcXYZ019 !$,=éß雪🎧'\"\\"
words = ["correct horse battery", "a", "x" * 1024] + ["".join(r.choices(alphabet, k=r.randint(1, 60))) for _ in range(30)]
bad = 0


def check(name, ok):
    global bad
    bad += not ok
    print("ok  " if ok else "FAIL", name)


for maker, checker, name in ((blood, rust, "Rust accepts Blood hashes"), (rust, blood, "Blood accepts Rust hashes")):
    hashes = run(maker, [f"hash\t{w}" for w in words])
    check(name, run(checker, [f"verify\t{w}\t{h}" for w, h in zip(words, hashes)]) == ["true"] * len(words))
    check(name + ", and refuses wrong passwords", run(checker, [f"verify\t{w}?\t{h}" for w, h in zip(words, hashes)]) == ["false"] * len(words))
    check("salts differ", len(set(run(maker, ["hash\tsame"] * 5))) == 5)

h = run(rust, ["hash\tsecret"])[0]
broken = [h[:-1], h[1:], h.replace("m=19456", "m=4294967295"), h.replace("t=2", "t=0"), h.replace("argon2id", "argon2i"), h + "$x", "", "$$$$$", h.replace("v=19", "v=16")]
check("damaged hashes match nothing", run(blood, [f"verify\tsecret\t{b}" for b in broken]) == ["false"] * len(broken))

tokens = [f"token\t{r.getrandbits(256):x}" for _ in range(2000)]
check("2000 derived session, media and lookup tokens agree", run(blood, tokens) == run(rust, tokens))
sys.exit(bad > 0)
