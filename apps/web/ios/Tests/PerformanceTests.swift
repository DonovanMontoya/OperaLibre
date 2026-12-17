import MediaPlayer
import UIKit
import XCTest

/// Benchmarks only, run by script/performance/ios.py. Behaviour belongs in the
/// functional suites that script/test_ios_native.py runs in CI.
final class PerformanceTests: XCTestCase {
    override class func setUp() {
        super.setUp()
        finishFirstNowPlayingUpdate()
    }

    @MainActor
    func testChapterMetadataAndArtworkPerformance() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let plugin = try loadNowPlayingFixture(in: directory)
        defer { call(plugin.stop, name: "stop") }
        let cover = try writeCover(in: directory, name: "cover.png", size: 1024, color: .blue, scale: nil)
        let options: [String: Any] = ["title": "Chapter", "artist": "Fixture", "album": "Performance",
            "artworkUrl": cover.absoluteString, "chapterStartSeconds": 0.0, "chapterDurationSeconds": 10.0]
        call(plugin.setNowPlaying, name: "setNowPlaying", options: options)
        waitForArtwork(title: "Chapter")
        let measureOptions = XCTMeasureOptions(); measureOptions.iterationCount = 5
        measure(metrics: [XCTClockMetric(), XCTCPUMetric(), XCTMemoryMetric()], options: measureOptions) {
            for index in 0..<10 {
                var chapter = options; chapter["title"] = "Chapter \(index)"
                call(plugin.setNowPlaying, name: "setNowPlaying", options: chapter)
                // Include asynchronous artwork completion, not merely bridge dispatch.
                waitForArtwork(title: "Chapter \(index)")
            }
        }
        XCTAssertEqual(MPNowPlayingInfoCenter.default().nowPlayingInfo?[MPMediaItemPropertyAlbumTitle] as? String, "Performance")
    }

    func testMissingDownloadStatusPerformance() throws {
        let key = "operalibre.background-download-jobs"
        defer { UserDefaults.standard.removeObject(forKey: key) }
        let jobs = Dictionary(uniqueKeysWithValues: (0..<200).map { index in
            ("fixture-\(index)", ["title": "Fixture", "state": "completed", "total": 2,
                "requiredTotal": 2, "completed": 2, "completedRequired": 2,
                "handledTaskIds": [1, 2], "errors": []] as [String: Any])
        })
        let data = try JSONSerialization.data(withJSONObject: jobs)
        UserDefaults.standard.set(data, forKey: key)
        let options = XCTMeasureOptions(); options.iterationCount = 5
        measure(metrics: [XCTClockMetric(), XCTCPUMetric(), XCTMemoryMetric()], options: options) {
            for index in 0..<20 {
                let done = expectation(description: "missing job")
                BackgroundDownloadManager.shared.status(jobId: "missing-\(index)") { result in
                    if case .success = result { XCTFail("An unknown job must not appear downloaded") }
                    done.fulfill()
                }
                wait(for: [done], timeout: 10)
            }
        }
        let stored = try XCTUnwrap(UserDefaults.standard.data(forKey: key))
        let decoded = try XCTUnwrap(JSONSerialization.jsonObject(with: stored) as? [String: Any])
        XCTAssertTrue(NSDictionary(dictionary: decoded).isEqual(to: jobs), "Status reads must preserve stored jobs")
    }
}
