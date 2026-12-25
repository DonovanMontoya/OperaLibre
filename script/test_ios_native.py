#!/usr/bin/env python3
"""Run the native iOS XCTest suites on a simulator: CarPlay cover cache, playback,
CarPlay hand-off, lock screen metadata, native tabs and fold geometry.

Usage: python3 script/test_ios_native.py [booted-simulator-udid]
Requires Xcode. Without an argument, creates and removes its own simulator.
Does not install or modify the OperaLibre app.
"""
import sys
import uuid

from ios_simulator_tests import ROOT, background_build, generate_project, run_tests, simulator, simulator_argument
from native_test_bundles import CAR_ARTWORK, NATIVE_TABS, PLAYBACK

OUT = ROOT / 'output/ios-native-tests'

udid = simulator_argument(sys.argv, __doc__)
project = generate_project(OUT, 'NativeTests', [CAR_ARTWORK, PLAYBACK, NATIVE_TABS])
with (background_build(project, 'NativeTests', OUT) as finish_build,
      simulator(udid, label='NativeTests') as device):
    finish_build()
    # AVPlayer start-up on a cold CI simulator can take tens of seconds.
    run_tests(project, 'NativeTests', device, OUT, time_allowance=120, prebuilt=True,
              result_bundle=OUT / f'NativeTests-{uuid.uuid4().hex}.xcresult')
