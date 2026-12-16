import MediaPlayer
import UIKit
import XCTest

/// NativeAudioPlugin's lock screen metadata, through the Capacitor bridge calls the web app makes.
@MainActor
final class NativeAudioPluginTests: XCTestCase {
    nonisolated override class func setUp() {
        super.setUp()
        finishFirstNowPlayingUpdate()
    }

    func testChangedCoverSourceIsNotHiddenByTheCachedCover() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let plugin = try loadNowPlayingFixture(in: directory)
        defer { call(plugin.stop, name: "stop") }
        let cover = try writeCover(in: directory, name: "cover.png", size: 1024, color: .blue, scale: 1)
        var options: [String: Any] = ["title": "Chapter", "artist": "Fixture", "album": "Artwork",
            "artworkUrl": cover.absoluteString, "chapterStartSeconds": 0.0, "chapterDurationSeconds": 10.0]
        call(plugin.setNowPlaying, name: "setNowPlaying", options: options)
        waitForArtwork(title: "Chapter", expectedWidth: 1024)
        XCTAssertEqual(MPNowPlayingInfoCenter.default().nowPlayingInfo?[MPMediaItemPropertyAlbumTitle] as? String, "Artwork")

        // Reusing a cover across chapter updates must not hide a changed source.
        let replacement = try writeCover(in: directory, name: "replacement.png", size: 128, color: .red, scale: 1)
        options["title"] = "Changed cover"
        options["artworkUrl"] = replacement.absoluteString
        call(plugin.setNowPlaying, name: "setNowPlaying", options: options)
        waitForArtwork(title: "Changed cover", expectedWidth: 128)
    }
}
