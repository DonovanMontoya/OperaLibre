#!/usr/bin/env python3
"""verify_project.py IOS OUT   holds the project that project.py made against today's: same identity, rights and pictures, nothing
that points nowhere. Xcode has the last word, but not here."""
import filecmp, pathlib, plistlib, re, sys, xml.dom.minidom
sys.path.insert(0, str(pathlib.Path(__file__).parent)); import project as P
ios, out = map(pathlib.Path, sys.argv[1:3]); old = P.read((ios / "App/App.xcodeproj/project.pbxproj").read_text()); text = (out / "OperaLibre.xcodeproj/project.pbxproj").read_text(); new = P.read(text)
good, bad = 0, []
def need(ok, what):
    global good; good += bool(ok)
    if not ok: bad.append(what)
o = new["objects"]; need(P.read(P.write(new)) == new and P.read(P.write(old)) == old, "a project does not survive writing and reading")
used = set(re.findall(r"\b[0-9A-F]{24}\b", text)); need(used <= set(o), f"points nowhere: {used - set(o)}")
seen, todo = set(), [new["rootObject"]]
while todo:
    k = todo.pop()
    if k not in seen: seen.add(k); todo += [x for x in re.findall(r"\b[0-9A-F]{24}\b", P.write(o[k])) if x in o]
need(seen == set(o), f"used by nobody: {set(o) - seen}")
for k, v in o.items():
    if v["isa"] == "PBXFileReference" and v["sourceTree"] == "<group>": need((out / v["path"]).exists(), f"missing file {v['path']}")
CHANGED = {"App": {"SWIFT_OBJC_BRIDGING_HEADER", "OTHER_LDFLAGS", "OTHER_SWIFT_FLAGS", "SWIFT_ACTIVE_COMPILATION_CONDITIONS", "IPHONEOS_DEPLOYMENT_TARGET", "CURRENT_PROJECT_VERSION"}, "ResumeWidget": {"IPHONEOS_DEPLOYMENT_TARGET", "CURRENT_PROJECT_VERSION"}}
for t in ("App", "ResumeWidget"):
    a, b = P.settings_of(old, t)[0], P.settings_of(new, t)[0]; need(set(a) == set(b) == {"Debug", "Release"}, f"{t}: configurations")
    for c in a:
        for k, v in a[c].items(): need(k in CHANGED[t] or b[c].get(k) == v, f"{t} {c} {k}: {b[c].get(k)} instead of {v}")
        for k in ("PRODUCT_BUNDLE_IDENTIFIER", "DEVELOPMENT_TEAM", "MARKETING_VERSION", "CODE_SIGN_ENTITLEMENTS", "INFOPLIST_FILE"): need(b[c].get(k), f"{t} {c}: no {k}")
        for k in ("INFOPLIST_FILE", "CODE_SIGN_ENTITLEMENTS", "SWIFT_OBJC_BRIDGING_HEADER"):
            if k in b[c]: need((out / b[c][k]).is_file(), f"{t} {c}: {k} names no file")
def same(a, b, but=()):
    for f in sorted(p for p in a.rglob("*") if p.is_file()):
        r = f.relative_to(a)
        if str(r) not in but: need((b / r).is_file() and filecmp.cmp(f, b / r, False), f"{b / r} is not today's")
same(ios / "App/App/Assets.xcassets", out / "App/Assets.xcassets"); same(ios / "App/App/Base.lproj", out / "App/Base.lproj", ("Main.storyboard",)); same(ios / "App/ResumeWidget", out / "ResumeWidget")
for n in ("Info.plist", "App.entitlements", "ResumeWidgetBook.swift"): need(filecmp.cmp(ios / "App/App" / n, out / "App" / n, False), f"{n} is not today's")
info = plistlib.loads((out / "App/Info.plist").read_bytes()); swift = "".join(p.read_text() for p in (out / "Swift").glob("*.swift"))
for role in info["UIApplicationSceneManifest"]["UISceneConfigurations"].values():
    name = role[0]["UISceneDelegateClassName"].split(".")[1]; need(f"class {name}:" in swift, f"no Swift class {name}")
kinds = [d["NSPrivacyAccessedAPIType"][28:] for d in plistlib.loads((out / "App/PrivacyInfo.xcprivacy").read_bytes())["NSPrivacyAccessedAPITypes"]]; need(sorted(kinds) == ["DiskSpace", "FileTimestamp", "UserDefaults"], f"privacy: {kinds}")
for f in [*out.glob("App/Base.lproj/*.storyboard"), out / "OperaLibre.xcodeproj/xcshareddata/xcschemes/App.xcscheme"]: xml.dom.minidom.parse(str(f)); good += 1
# The three sides of the line between Swift, C and Blood name the same functions. The compiler compares what they take.
blood = "".join(p.read_text() for p in (pathlib.Path(__file__).parents[1] / "app").glob("*.blood")); header, held = ((out / "Swift" / n).read_text() for n in ("opera.h", "held.c"))
exports = set(re.findall(r'@c_fn\("opera_phone_(\w+)"\)', blood)); asked = set(re.findall(r'(?: = |@c_symbol\()"opera_(\w+)"', blood)); given = set(re.findall(r'@_cdecl\("opera_(\w+)"\)', swift))
ways = set(re.findall(r"^(?:ANSWERS|DOES)\((\w+)", held, re.M)); called = set(re.findall(r"\bopera_(\w+)\(", swift)); told = set(re.findall(r"\bopera_(\w+)\(", header)) - {"waits_are_ours"}
need(exports == ways, f"not held: {exports ^ ways}"); need(asked <= ways | given and given <= asked, f"Blood asks for {asked - ways}, Swift gives {given}"); need(called - {"waits_are_ours"} <= told <= ways, f"opera.h: {called - told} {told - ways}")
print(f"{good} ok, {len(bad)} failed"); print("\n".join(bad)); sys.exit(bool(bad))
