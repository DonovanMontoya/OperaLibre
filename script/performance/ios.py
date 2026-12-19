#!/usr/bin/env python3
"""Run the native iOS benchmarks and export their results for compare.mjs.

Usage: python3 script/performance/ios.py [booted-simulator-udid]
Without an argument, creates a simulator matching the Xcode SDK (device type from
PERF_IOS_DEVICE_TYPE, else the first iPhone) and deletes it afterwards.
"""
import os
from pathlib import Path
import subprocess
import sys
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ios_simulator_tests import ROOT, generate_project, run_tests, simulator, simulator_argument  # noqa: E402
from native_test_bundles import PERFORMANCE  # noqa: E402

OUT = Path(os.environ.get('PERF_OUTPUT_DIR', ROOT / 'output/performance')) / 'ios'

udid = simulator_argument(sys.argv, __doc__)
project = generate_project(OUT, 'Performance', [PERFORMANCE], configuration='Release')
with simulator(udid, device_type=os.environ.get('PERF_IOS_DEVICE_TYPE'), label='Performance') as device:
    result = OUT / f'run-{uuid.uuid4().hex[:8]}.xcresult'
    run_tests(project, 'Performance', device, OUT, time_allowance=120,
              result_bundle=result, quiet=True, configuration='Release')
    for kind in ['summary', 'metrics']:
        contents = subprocess.check_output(
            ['xcrun', 'xcresulttool', 'get', 'test-results', kind, '--path', str(result)])
        (OUT / f'{kind}.json').write_bytes(contents)
    print('Native results:', result)
