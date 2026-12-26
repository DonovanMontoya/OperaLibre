#!/usr/bin/env python3
"""Run the native iOS XCTest suites on a simulator: CarPlay cover cache, playback,
CarPlay hand-off, lock screen metadata, native tabs and fold geometry.

Usage: python3 script/test_ios_native.py [booted-simulator-udid]
Requires Xcode. Without an argument, creates and removes its own simulator.
Does not install or modify the OperaLibre app.
"""
from concurrent.futures import ThreadPoolExecutor
import os
import platform
import subprocess
import sys
import uuid

from ios_simulator_tests import ROOT, generate_project, run_tests, simulator, simulator_argument
from native_test_bundles import CAR_ARTWORK, NATIVE_TABS, PLAYBACK

OUT = ROOT / 'output/ios-native-tests'


def build_tests(project, derived):
    # A generic destination lets compilation start before the device even exists.
    command = [
        'xcodebuild', '-project', str(project), '-scheme', 'NativeTests', '-configuration', 'Debug',
        '-destination', 'generic/platform=iOS Simulator', '-derivedDataPath', str(derived),
        f'ARCHS={platform.machine()}', '-resultBundlePath', str(OUT / 'Build.xcresult'),
    ]
    if cache := os.environ.get('IOS_SIMULATOR_SPM_CACHE'):
        command += ['-clonedSourcePackagesDirPath', cache]
    subprocess.run(command + ['build-for-testing'], check=True)
    # Never pick an arbitrary test manifest if the scheme changes.
    manifest, = (derived / 'Build/Products').glob('*.xctestrun')
    return manifest


def main(argv):
    udid = simulator_argument(argv, __doc__)
    project = generate_project(OUT, 'NativeTests', [CAR_ARTWORK, PLAYBACK, NATIVE_TABS])
    result = OUT / f'NativeTests-{uuid.uuid4().hex}.xcresult'
    if udid or os.environ.get('GITHUB_ACTIONS') != 'true':
        with simulator(udid, label='NativeTests') as device:
            run_tests(project, 'NativeTests', device, OUT, time_allowance=120, result_bundle=result)
        return

    with ThreadPoolExecutor(max_workers=1) as pool:
        build = pool.submit(build_tests, project, OUT / 'DerivedData')
        with simulator(label='NativeTests') as device:
            # Use the built products directly, without resolving packages again.
            subprocess.run([
                'xcodebuild', 'test-without-building', '-xctestrun', str(build.result()),
                '-destination', f'platform=iOS Simulator,id={device}',
                '-parallel-testing-enabled', 'NO', '-test-timeouts-enabled', 'YES',
                '-maximum-test-execution-time-allowance', '120', '-resultBundlePath', str(result),
            ], check=True)


if __name__ == '__main__':
    main(sys.argv)
