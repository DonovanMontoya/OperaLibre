"""Run the build tools against disposable source trees, including on case-insensitive volumes."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


TOOLS = Path(__file__).resolve().parent
IOS = TOOLS.parents[1] / "web/ios"


class OutputTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.caller = self.root / "caller with spaces"
        self.caller.mkdir()
        self.work = self.root / "apple"
        self.phone = self.work / "phone"
        (self.phone / "tools").mkdir(parents=True)
        self.project = self.phone / "tools/project.py"
        shutil.copy(TOOLS.parent / "phone/tools/project.py", self.project)
        self.ios = self.root / "ios"
        self.web = self.root / "web"
        self.ios.mkdir()
        self.web.mkdir()
        (self.web / "index.html").touch()
        for name in ("app", "swift", "App", "Swift"):
            folder = self.phone / name
            folder.mkdir(exist_ok=True)
            (folder / "source").write_text("keep")

    def project_refuses(self, out):
        result = subprocess.run([sys.executable, self.project, self.ios, self.web, out],
                                cwd=self.caller, text=True, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("OUT", result.stderr)
        for name in ("app", "swift", "App", "Swift"):
            self.assertEqual((self.phone / name / "source").read_text(), "keep")

    def test_project_rejects_source_and_aliases_even_with_a_marker(self):
        (self.phone / ".operalibre-project").touch()
        (self.caller / "alias").symlink_to(self.phone, target_is_directory=True)
        if not (self.work / "PHONE").exists():
            (self.work / "PHONE").symlink_to(self.phone, target_is_directory=True)
        for out in ("../apple/phone", "../apple/PHONE", "alias", "alias/tools/..", self.phone / "app", self.ios, self.web, self.root):
            with self.subTest(out=out):
                self.project_refuses(out)

    def test_project_checks_all_targets_before_removing_any(self):
        (self.caller / "App").mkdir()
        keep = self.caller / "App/unrelated"
        keep.touch()
        self.project_refuses(".")
        (self.caller / ".operalibre-project").touch()
        (self.caller / "Swift").symlink_to(self.phone / "swift", target_is_directory=True)
        self.project_refuses(".")
        self.assertTrue(keep.exists())

    @unittest.skipUnless(IOS.is_dir(), "needs apps/web/ios from the full checkout")
    def test_rebuild_replaces_generated_pages_and_keeps_the_library(self):
        project = TOOLS.parent / "phone/tools/project.py"
        out = self.caller / "iOS build"
        library = out / "lib/iphoneos/libopera.a"
        library.parent.mkdir(parents=True)
        library.write_text("keep")
        for build in ("1", "2"):
            (self.web / "index.html").write_text(build)
            subprocess.run([sys.executable, project, IOS, self.web, out.name, build], cwd=self.caller,
                           check=True, capture_output=True)
            self.assertEqual((out / "App/public/index.html").read_text(), build)
            self.assertEqual(library.read_text(), "keep")

    def install_tools(self):
        tools = self.work / "tools"
        tools.mkdir()
        for name in ("objects.sh", "library.sh", "output.py"):
            shutil.copy(TOOLS / name, tools)
        # Stand in for the compilers and their Mach-O check. No Apple SDK or mount privileges needed.
        (tools / "macho.py").touch()
        for command, body in {
            "blood": """echo 'target triple = "aarch64-apple-darwin"' > "${!#}/unit.ll" """,
            "clang": 'echo object > "${!#}"',
            "unshare": 'echo library > "$OUT/libopera.a"',
            "cc": "true",
        }.items():
            stub = tools / command
            stub.write_text('#!/bin/bash\nset -eu\nif [ -n "$FAIL_BUILD" ]; then exit 42; fi\n' + body + "\n")
            stub.chmod(0o755)

    def translate(self, tool, out, *, fail=False):
        tools = self.work / "tools"
        args = ["macapp.main", "aarch64-apple-darwin"] if tool == "objects" else ["ios-arm64"]
        env = dict(os.environ, PATH=f"{tools}:{os.environ['PATH']}", BLOOD_CC="clang", FAIL_BUILD="yes" if fail else "")
        return subprocess.run(["bash", tools / f"{tool}.sh", *args, out], env=env, cwd=self.caller,
                              text=True, capture_output=True)

    def test_translation_uses_callers_directory_and_preserves_prior_build_on_failure(self):
        self.install_tools()
        for tool, product in (("objects", "unit.ll.o"), ("library", "libopera.a")):
            with self.subTest(tool=tool):
                out = self.caller / "phone" / tool
                for path in (f"phone/{tool}", out):
                    r = self.translate(tool, path)
                    self.assertEqual(r.returncode, 0, r.stderr)
                    self.assertTrue((out / product).is_file())
                    self.assertFalse((self.phone / tool).exists())
                self.assertEqual(self.translate(tool, out, fail=True).returncode, 42)
                self.assertTrue((out / product).is_file())
                (out / product).write_text("edited by hand")
                self.assertNotEqual(self.translate(tool, out).returncode, 0)
                self.assertEqual((out / product).read_text(), "edited by hand")

    def test_translation_rejects_unowned_and_linked_outputs(self):
        self.install_tools()
        (self.caller / "alias").symlink_to(self.phone, target_is_directory=True)
        other = self.caller / "other"
        other.mkdir()
        (other / "work.o").write_text("mine")
        for tool in ("objects", "library"):
            for out in ("", ".", "alias", "alias/app", "../apple/phone", other):
                with self.subTest(tool=tool, out=out):
                    self.assertNotEqual(self.translate(tool, out).returncode, 0)
                    self.assertEqual((self.phone / "app/source").read_text(), "keep")
                    self.assertEqual((other / "work.o").read_text(), "mine")
                    self.assertTrue((self.caller / "alias").is_symlink())


if __name__ == "__main__":
    unittest.main()
