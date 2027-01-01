#!/usr/bin/env python3
"""project.py IOS WEB OUT [BUILD]   makes OUT/OperaLibre.xcodeproj and all it needs but the Blood library. IOS is OperaLibre's
apps/web/ios: names, pictures, rights, widgets, team and version come from there, so that this app installs over that one. WEB is
the built web page. BUILD is the build's number, 1 without it. The library goes to OUT/lib/iphoneos or OUT/lib/iphonesimulator, and
its header to OUT/lib/blood.h. With ASIDE in the environment the app gets a name, an id and a link of its own and no shared folder, no file
types and no CarPlay, so that it stands beside the real one on a phone and touches nothing of it."""
import hashlib, os, pathlib, plistlib, re, shutil, sys

FRAMEWORKS = """AVFoundation AppIntents CarPlay CoreFoundation CoreGraphics CoreMedia Foundation ImageIO MediaPlayer QuartzCore Security UIKit
UniformTypeIdentifiers UserNotifications WebKit WidgetKit""".split()
SWIFT = ["Opera.swift", "Shortcuts.swift", "Fold.swift"]
C = ["held.c", "support.c", "asserts.m"]
WIDGET = ["ResumeWidget.swift", "ReadingStreakWidget.swift"]


def read(text):
    """A project file as dictionaries, lists and texts."""
    words = re.compile(r'/\*.*?\*/|//[^\n]*|"(?:[^"\\]|\\.)*"|[{}()=;,]|[^\s{}()=;,"]+', re.S)
    todo = [w for w in words.findall(text) if not w.startswith(("/*", "//"))][::-1]

    def one():
        w = todo.pop()
        if w == "{":
            d = {}
            while todo[-1] != "}":
                key = one(); assert todo.pop() == "="; d[key] = one(); assert todo.pop() == ";"
            todo.pop(); return d
        if w == "(":
            a = []
            while todo[-1] != ")":
                a.append(one())
                if todo[-1] == ",": todo.pop()
            todo.pop(); return a
        return re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t"}.get(m[1], m[1]), w[1:-1]) if w[0] == '"' else w
    return one()


def write(x, deep=0):
    tab = "\t" * (deep + 1)
    if isinstance(x, dict): return "{\n" + "".join(f"{tab}{write(k)} = {write(v, deep + 1)};\n" for k, v in x.items()) + "\t" * deep + "}"
    if isinstance(x, list): return "(\n" + "".join(f"{tab}{write(v, deep + 1)},\n" for v in x) + "\t" * deep + ")"
    return x if re.fullmatch(r"[\w./]+", x) and "//" not in x else '"' + x.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'


def settings_of(project, target):
    """The build settings that a target of a project states itself, and those of the project, by the name of the configuration."""
    o = project["objects"]
    def lists(ref): return {o[c]["name"]: o[c]["buildSettings"] for c in o[ref]["buildConfigurations"]}
    root = o[project["rootObject"]]
    mine = next(o[t] for t in root["targets"] if o[t]["name"] == target)
    return lists(mine["buildConfigurationList"]), lists(root["buildConfigurationList"])


def make(old, build):
    o = {}
    def add(name, /, **what): key = hashlib.sha256(name.encode()).hexdigest()[:24].upper(); assert key not in o, name; o[key] = what; return key
    def file(path, kind, tree="<group>", name=None): return add("file " + path, isa="PBXFileReference", lastKnownFileType=kind, name=name or path.split("/")[-1], path=path, sourceTree=tree)
    def use(target, f, **more): return add(f"use {target} {f}", isa="PBXBuildFile", fileRef=f, **more)
    def phase(target, kind, files, **more): return add(f"phase {target} {kind}", isa=kind, buildActionMask="2147483647", files=files, runOnlyForDeploymentPostprocessing="0", **more)
    def both(name, settings): return add("list " + name, isa="XCConfigurationList", defaultConfigurationIsVisible="0", defaultConfigurationName="Release", buildConfigurations=[
        add(f"settings {name} {c}", isa="XCBuildConfiguration", name=c, buildSettings=s) for c, s in settings.items()])

    app, common = settings_of(old, "App"); widget, _ = settings_of(old, "ResumeWidget")
    for c, s in app.items():
        for gone in ("OTHER_SWIFT_FLAGS", "SWIFT_ACTIVE_COMPILATION_CONDITIONS", "OTHER_LDFLAGS"): s.pop(gone, None)
        s |= {"SWIFT_OBJC_BRIDGING_HEADER": "Swift/opera.h", "CAPACITOR_DEBUG": "true" if c == "Debug" else "false",
              "HEADER_SEARCH_PATHS": ["$(inherited)", "$(SRCROOT)/lib"], "LIBRARY_SEARCH_PATHS": ["$(inherited)", "$(SRCROOT)/lib/$(PLATFORM_NAME)"], "OTHER_LDFLAGS": ["$(inherited)", "-lopera"],
              # Everything in the program itself: Blood looks for one of our functions by name while the app runs.
              "ENABLE_DEBUG_DYLIB": "NO", "STRIP_STYLE": "non-global"}
    for s in [*app.values(), *widget.values()]:
        s |= {"IPHONEOS_DEPLOYMENT_TARGET": "17.0", "CURRENT_PROJECT_VERSION": build}
    for s in common.values():
        # Blood builds for Apple's processors alone.
        s |= {"IPHONEOS_DEPLOYMENT_TARGET": "17.0", "EXCLUDED_ARCHS[sdk=iphonesimulator*]": "x86_64"}

    code = [file("Swift/" + n, "sourcecode.swift") for n in SWIFT] + [file("Swift/" + n, "sourcecode.c.c" if n.endswith(".c") else "sourcecode.c.objc") for n in C]
    shared = file("App/ResumeWidgetBook.swift", "sourcecode.swift"); widgets = [file("ResumeWidget/" + n, "sourcecode.swift") for n in WIDGET]
    alice = file("ResumeWidget/Alice.png", "image.png")
    things = [file("App/Assets.xcassets", "folder.assetcatalog"), file("App/PrivacyInfo.xcprivacy", "text.xml"), file("App/public", "folder"),
              *(add("base " + n, isa="PBXVariantGroup", children=[file(f"App/Base.lproj/{n}.storyboard", "file.storyboard", name="Base")], name=n + ".storyboard", sourceTree="<group>") for n in ("Main", "LaunchScreen"))]
    others = [file("Swift/opera.h", "sourcecode.c.h"), file("App/Info.plist", "text.plist.xml"), file("App/App.entitlements", "text.plist.entitlements"),
              file("ResumeWidget/Info.plist", "text.plist.xml"), file("ResumeWidget/ResumeWidget.entitlements", "text.plist.entitlements")]
    frames = [file(f"System/Library/Frameworks/{n}.framework", "wrapper.framework", "SDKROOT") for n in FRAMEWORKS]
    made = add("app", isa="PBXFileReference", explicitFileType="wrapper.application", includeInIndex="0", path="OperaLibre.app", sourceTree="BUILT_PRODUCTS_DIR")
    made_widget = add("appex", isa="PBXFileReference", explicitFileType="wrapper.app-extension", includeInIndex="0", path="ResumeWidget.appex", sourceTree="BUILT_PRODUCTS_DIR")
    products = add("products", isa="PBXGroup", children=[made, made_widget], name="Products", sourceTree="<group>")
    group = add("files", isa="PBXGroup", children=[*code, shared, *widgets, alice, *things, *others, *frames, products], sourceTree="<group>")

    root = hashlib.sha256(b"project").hexdigest()[:24].upper()
    w = add("target widget", isa="PBXNativeTarget", name="ResumeWidget", productName="ResumeWidget", productReference=made_widget, productType="com.apple.product-type.app-extension",
            buildConfigurationList=both("widget", widget), buildRules=[], dependencies=[], buildPhases=[
                phase("widget", "PBXSourcesBuildPhase", [use("widget", f) for f in [*widgets, shared]]), phase("widget", "PBXFrameworksBuildPhase", []), phase("widget", "PBXResourcesBuildPhase", [use("widget", alice)])])
    needs = add("needs widget", isa="PBXTargetDependency", target=w, targetProxy=add("proxy", isa="PBXContainerItemProxy", containerPortal=root, proxyType="1", remoteGlobalIDString=w, remoteInfo="ResumeWidget"))
    a = add("target app", isa="PBXNativeTarget", name="App", productName="App", productReference=made, productType="com.apple.product-type.application",
            buildConfigurationList=both("app", app), buildRules=[], dependencies=[needs], buildPhases=[
                phase("app", "PBXSourcesBuildPhase", [use("app", f) for f in code]), phase("app", "PBXFrameworksBuildPhase", [use("app", f) for f in frames]),
                phase("app", "PBXResourcesBuildPhase", [use("app", f) for f in things]),
                phase("app", "PBXCopyFilesBuildPhase", [use("app", made_widget, settings={"ATTRIBUTES": ["RemoveHeadersOnCopy"]})], name="Embed App Extensions", dstPath="", dstSubfolderSpec="13")])
    add("project", isa="PBXProject", attributes={"LastUpgradeCheck": "1600"}, buildConfigurationList=both("project", common), compatibilityVersion="Xcode 14.0", developmentRegion="en",
        hasScannedForEncodings="0", knownRegions=["en", "Base"], mainGroup=group, productRefGroup=products, projectDirPath="", projectRoot="", targets=[a, w])
    return {"archiveVersion": "1", "classes": {}, "objectVersion": "56", "objects": o, "rootObject": root}


def aside(out, project):
    """Makes another app of it."""
    for x in project["objects"].values():
        s = x.get("buildSettings", {}); id = s.get("PRODUCT_BUNDLE_IDENTIFIER")
        if id: s["PRODUCT_BUNDLE_IDENTIFIER"] = id.replace("com.donovanmontoya.operalibre", "com.donovanmontoya.operalibre-aside")
    for f in ("App/App.entitlements", "ResumeWidget/ResumeWidget.entitlements"): (out / f).write_bytes(plistlib.dumps({}))
    p = out / "App/Info.plist"; d = plistlib.loads(p.read_bytes()); d["CFBundleDisplayName"] = "Opera Blood"
    for t in d.get("CFBundleURLTypes", []): t["CFBundleURLSchemes"] = [s + "-aside" for s in t["CFBundleURLSchemes"]]
    for gone in ("CFBundleDocumentTypes", "UTExportedTypeDeclarations", "UTImportedTypeDeclarations"): d.pop(gone, None)
    p.write_bytes(plistlib.dumps(d))


SCHEME = """<?xml version="1.0" encoding="UTF-8"?>
<Scheme LastUpgradeVersion="1600" version="1.7">
   <BuildAction parallelizeBuildables="YES" buildImplicitDependencies="YES">
      <BuildActionEntries><BuildActionEntry buildForTesting="YES" buildForRunning="YES" buildForProfiling="YES" buildForArchiving="YES" buildForAnalyzing="YES">REF</BuildActionEntry></BuildActionEntries>
   </BuildAction>
   <LaunchAction buildConfiguration="Debug" selectedDebuggerIdentifier="Xcode.DebuggerFoundation.Debugger.LLDB" selectedLauncherIdentifier="Xcode.DebuggerFoundation.Launcher.LLDB" launchStyle="0" useCustomWorkingDirectory="NO" debugDocumentVersioning="YES" allowLocationSimulation="YES">
      <BuildableProductRunnable runnableDebuggingMode="0">REF</BuildableProductRunnable>
   </LaunchAction>
   <ArchiveAction buildConfiguration="Release" revealArchiveInOrganizer="YES"/>
</Scheme>
"""


def inside(path, root):
    # On a case-insensitive volume resolve() can leave different spellings of the same directory.
    return root.exists() and any(p.exists() and p.samefile(root) for p in (path, *path.parents))


def prepare(out, sources):
    if any(inside(out, src) or inside(src, out) for src in sources):
        sys.exit("OUT must be separate from the source folders.")
    targets = [out / name for name in ("App", "ResumeWidget", "Swift", "OperaLibre.xcodeproj")]
    marker = out / ".operalibre-project"
    # Check every target before replacing any. lib/ and Xcode's build products live beside them.
    if marker.is_symlink() or (marker.exists() and not marker.is_file()):
        sys.exit("OUT contains an invalid project marker.")
    if any(p.is_symlink() or (p.exists() and (not p.is_dir() or not marker.is_file())) for p in targets):
        sys.exit("OUT contains a linked or unrelated project folder. Choose a fresh OUT.")
    out.mkdir(parents=True, exist_ok=True)
    marker.unlink(missing_ok=True)
    for p in targets:
        if p.exists():
            shutil.rmtree(p)
    return marker


def main():
    ios, web, out = (pathlib.Path(p).resolve() for p in sys.argv[1:4]); build = sys.argv[4] if len(sys.argv) > 4 else "1"
    here = pathlib.Path(__file__).resolve().parent.parent; old = ios / "App"
    if not re.fullmatch(r"\d+(\.\d+)*", build): sys.exit("BUILD has to be a number.")
    if not (web / "index.html").is_file(): sys.exit(f"{web} holds no built web page.")
    if not sys.argv[3] or "\n" in str(out): sys.exit("OUT must name a directory.")
    marker = prepare(out, (ios, web, here / "app", here / "swift", here / "tools"))
    (out / "App").mkdir(parents=True)
    for name in ("Assets.xcassets", "Base.lproj", "Info.plist", "App.entitlements", "PrivacyInfo.xcprivacy", "ResumeWidgetBook.swift"):
        (shutil.copytree if (old / "App" / name).is_dir() else shutil.copy)(old / "App" / name, out / "App" / name)
    shutil.copy(here / "swift/Main.storyboard", out / "App/Base.lproj/Main.storyboard")
    # Blood's file functions ask for the times of files, which Apple wants to be told about: for the app's own files.
    privacy = out / "App/PrivacyInfo.xcprivacy"; text = privacy.read_text()
    if "FileTimestamp" not in text:
        at = text.rindex("\t</array>\n</dict>"); privacy.write_text(text[:at] + "\t\t<dict>\n\t\t\t<key>NSPrivacyAccessedAPIType</key>\n\t\t\t<string>NSPrivacyAccessedAPICategoryFileTimestamp</string>\n"
            "\t\t\t<key>NSPrivacyAccessedAPITypeReasons</key>\n\t\t\t<array>\n\t\t\t\t<string>C617.1</string>\n\t\t\t</array>\n\t\t</dict>\n" + text[at:])
    shutil.copytree(old / "ResumeWidget", out / "ResumeWidget"); shutil.copytree(web, out / "App/public")
    (out / "Swift").mkdir()
    for name in [*SWIFT, *C, "opera.h"]: shutil.copy(here / "swift" / name, out / "Swift" / name)
    project = make(read((old / "App.xcodeproj/project.pbxproj").read_text()), build)
    if os.environ.get("ASIDE"): aside(out, project)
    folder = out / "OperaLibre.xcodeproj/xcshareddata/xcschemes"; folder.mkdir(parents=True)
    (out / "OperaLibre.xcodeproj/project.pbxproj").write_text("// !$*UTF8*$!\n" + write(project) + "\n")
    app = next(k for k, v in project["objects"].items() if v.get("name") == "App")
    (folder / "App.xcscheme").write_text(SCHEME.replace("REF", f'<BuildableReference BuildableIdentifier="primary" BlueprintIdentifier="{app}" BuildableName="OperaLibre.app" BlueprintName="App" ReferencedContainer="container:OperaLibre.xcodeproj"/>'))
    marker.touch(exist_ok=False)
    print(f"{out}/OperaLibre.xcodeproj: {len(project['objects'])} objects, build {build}")


if __name__ == "__main__": main()
