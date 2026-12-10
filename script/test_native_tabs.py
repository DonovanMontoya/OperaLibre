#!/usr/bin/env python3
"""Run only the native tab and fold geometry tests on a simulator.

Usage: python3 script/test_native_tabs.py [booted-simulator-udid]
script/test_ios_native.py runs these together with the playback suites.
Requires Xcode. Without an argument, creates and removes its own simulator.
Does not install or modify the OperaLibre app.
"""
import sys

from ios_simulator_tests import ROOT, generate_project, run_tests, simulator, simulator_argument
from native_test_bundles import NATIVE_TABS

OUT = ROOT / 'output/native-tabs-tests'

udid = simulator_argument(sys.argv, __doc__)
project = generate_project(OUT, 'NativeTabs', [NATIVE_TABS])
with simulator(udid, label='NativeTabs') as device:
    run_tests(project, 'NativeTabs', device, OUT, time_allowance=30)
