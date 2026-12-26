from contextlib import contextmanager
from pathlib import Path
import sys
import tempfile
from threading import Event
import unittest
from unittest.mock import patch

with patch.object(sys, 'path', [str(Path(__file__).resolve().parents[1]), *sys.path]):
    import test_ios_native as native


class NativeRunnerTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.out = Path(tmp.name)
        self.manifest = self.out / 'DerivedData/Build/Products/NativeTests.xctestrun'
        self.enterContext(patch.object(native, 'OUT', self.out))
        self.enterContext(patch.dict('os.environ', GITHUB_ACTIONS='true', IOS_SIMULATOR_SPM_CACHE='/cache'))

    def test_build_overlaps_boot_and_both_finish_before_tests(self):
        building, booting = Event(), Event()
        calls = []

        @contextmanager
        def device(label):
            booting.set()
            self.assertTrue(building.wait(5))
            calls.append('ready')
            yield 'test-device'
            calls.append('cleanup')

        def run(command, check):
            self.assertTrue(check)
            if command[-1] == 'build-for-testing':
                building.set()
                self.assertTrue(booting.wait(5))
                self.assertIn('/cache', command)
                self.manifest.parent.mkdir(parents=True)
                self.manifest.touch()
                calls.append('built')
            else:
                self.assertCountEqual(calls, ['ready', 'built'])
                self.assertIn('test-without-building', command)
                self.assertIn(str(self.manifest), command)
                self.assertIn('platform=iOS Simulator,id=test-device', command)
                calls.append('tested')

        with patch.object(native, 'simulator', device), patch.object(native.subprocess, 'run', run):
            native.main(['runner'])
        self.assertEqual(calls[-2:], ['tested', 'cleanup'])

    def test_missing_manifest_fails_and_releases_device(self):
        with patch.object(native, 'simulator') as device, patch.object(native.subprocess, 'run') as run:
            with self.assertRaises(ValueError):
                native.main(['runner'])
            run.assert_called_once()
            device.return_value.__exit__.assert_called_once()

    def test_supplied_device_keeps_single_invocation(self):
        with patch.object(native, 'simulator'), patch.object(native, 'run_tests') as run:
            native.main(['runner', 'device'])
            run.assert_called_once()
