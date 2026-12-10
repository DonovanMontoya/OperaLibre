#!/usr/bin/env python3
"""Run CarPlay artwork cache regressions in a disposable UIKit test host.

Usage: python3 script/test_car_artwork.py [booted-simulator-udid]
Requires Xcode. Without an argument, creates and removes its own simulator.
Does not install or modify the OperaLibre app.
"""
import sys
import uuid

from ios_simulator_tests import ROOT, TestBundle, app_sources, generate_project, run_tests, simulator
from ios_simulator_tests import simulator_argument, test_sources

OUT = ROOT / 'output/car-artwork-tests'
# The actual store and models; the tests replace only network image I/O.
BUNDLE = TestBundle(
    'CarArtworkTests',
    app_sources('CarLibrary.swift', 'CarLibraryStore.swift', 'StoredRecords.swift')
    + test_sources('CarArtworkTests.swift'),
    hosted=True,
)

udid = simulator_argument(sys.argv, __doc__)
project = generate_project(OUT, 'CarArtwork', [BUNDLE])
with simulator(udid, label='CoverTests') as device:
    run_tests(project, 'CarArtwork', device, OUT, time_allowance=30,
              result_bundle=OUT / f'CarArtwork-{uuid.uuid4().hex}.xcresult')
