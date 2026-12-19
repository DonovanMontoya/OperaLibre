"""The iOS XCTest bundles shared by the functional and performance runners."""
from ios_simulator_tests import TestBundle, app_sources, test_sources

# The actual store and models; the tests replace only network image I/O.
CAR_ARTWORK = TestBundle(
    'CarArtworkTests',
    app_sources('CarLibrary.swift', 'CarLibraryStore.swift', 'StoredRecords.swift')
    + test_sources('CarArtworkTests.swift'),
    hosted=True,
)

# Everything AudiobookPlayer, NativeAudioPlugin and CarPlayCoordinator compile against.
PLAYBACK_SOURCES = app_sources(
    'NativeAudio.swift', 'AudiobookPlayer.swift', 'PacketAudioAsset.swift', 'CarLibrary.swift',
    'CarLibraryStore.swift', 'CarPlayCoordinator.swift', 'CarPlayBridge.swift', 'ResumeWidgetBook.swift',
    'BackgroundDownloads.swift', 'BackgroundDownloadPolicy.swift', 'StoredRecords.swift',
) + test_sources('AudioTestSupport.swift')

PLAYBACK = TestBundle(
    'PlaybackTests',
    PLAYBACK_SOURCES + test_sources(
        'AudiobookPlayerTests.swift', 'CarPlayCoordinatorTests.swift', 'NativeAudioPluginTests.swift'),
    capacitor=True,
)

# The real UIKit controller, without booting Capacitor's web app and unrelated
# plugins: a plain ViewController with an optional web view stands in for the app's.
# Hosted in a running app. WebKit cannot take foreground assertions for a bare
# xctest process, so the web process for an off-screen page drops to the
# background role, and on CI's iOS 18.5 simulator a page load there sometimes
# did not finish within 45 seconds.
NATIVE_TABS = TestBundle(
    'NativeTabsTests',
    app_sources('NativeTabs.swift', 'DeviceFold.swift')
    + test_sources('NativeTabsTests.swift', 'DeviceFoldTests.swift'),
    capacitor=True,
    hosted=True,
    stubs={'ViewController.swift': (
        'import UIKit\nimport WebKit\nclass ViewController: UIViewController { var webView: WKWebView? }\n'
        'extension UIView { func frozenSnapshot() -> UIImageView { UIImageView() } }\n')},
)

PERFORMANCE = TestBundle(
    'PerformanceTests',
    PLAYBACK_SOURCES + test_sources('PerformanceTests.swift'),
    capacitor=True,
)
