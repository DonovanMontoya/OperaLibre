#!/usr/bin/env python3
"""make_zone_rules.py > core/zone_rules.blood   from this machine's time zone files.

Windows has no such files. This keeps what each zone does from now on, which is all a nightly time needs, and not its past."""
import collections, pathlib, zoneinfo

base, by_rule = pathlib.Path("/usr/share/zoneinfo"), collections.defaultdict(list)
for name in sorted(zoneinfo.available_timezones()):
    f = base / name
    if name in ("Factory", "localtime") or not f.is_file(): continue
    by_rule[f.read_bytes().rstrip(b"\n").rsplit(b"\n", 1)[-1].decode()].append(name)
lines = [f"{rule} {' '.join(names)}" for rule, names in sorted(by_rule.items())]
print("""/// What every time zone does from now on, for a system without zone files. Made by `make_zone_rules.py`; not written by hand.
namespace operalibre

/// A rule as in a zone's file, then the zones that follow it.
priv const ZONE_RULES: str = \"""" + "\\n".join(lines) + "\"")
print("""
/// The rule of the zone called `name`.
pub fn zone_rule(name: str) -> Option<str> {
    for line in ZONE_RULES.split("\\n") {
        let words = line.split(" ")
        for i in 1..words.len() { if words[i] == name { return .Some(words[0].clone()) } }
    }
    .None
}""")
