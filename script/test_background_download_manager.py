#!/usr/bin/env python3
"""Run BackgroundDownloadManager recovery tests on macOS against the app's own sources.

The manager takes its session, defaults, media folder and byte limit as
dependencies, so the test builds a disposable one; nothing is rewritten here.
"""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / 'apps/web/ios/App/App'
SOURCES = [
    APP / 'BackgroundDownloadPolicy.swift',
    APP / 'StoredRecords.swift',
    APP / 'BackgroundDownloads.swift',
    ROOT / 'apps/web/ios/Tests/BackgroundDownloadManagerTests.swift',
]

with tempfile.TemporaryDirectory(prefix='ol-manager-') as directory:
    scratch = Path(directory)
    binary = scratch / 'tests'
    subprocess.run(['swiftc', '-parse-as-library', '-module-cache-path', str(scratch / 'cache'),
                    *map(str, SOURCES), '-o', str(binary)], check=True)
    subprocess.run([str(binary)], check=True)
