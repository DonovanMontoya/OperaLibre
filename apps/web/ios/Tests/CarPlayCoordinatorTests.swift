import AVFoundation
import UIKit
import XCTest

/// CarPlayCoordinator with a real AudiobookPlayer: what a CarPlay session hands
/// back to the app after seeks and after playback stops at a missing track.
@MainActor
final class CarPlayCoordinatorTests: XCTestCase {
    /// The first UIScreen use in a hostless test process waits for SpringBoard
    /// to register it, which a launched app has done before playback starts.
    /// The car's placeholder artwork is that first use here, so without this
    /// the wait lands mid-playback and a busy simulator held it for 100 s.
    nonisolated override class func setUp() {
        super.setUp()
        _ = UIGraphicsImageRendererFormat.default()
    }

    private func carTestAudio() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".wav")
        try writeSilentWAV(to: url, seconds: 6)
        return url
    }

    private func until(_ name: String, _ predicate: @escaping () -> Bool) {
        until(name, timeout: 15, predicate)
    }
    func testCarSeekAcknowledgementWaitsForReachedCheckpoint() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let queue = SeekControlledQueuePlayer()
        let engine = AudiobookPlayer(checkpointStore: NativeAudioCheckpointStore(directory: directory), makeQueuePlayer: { items in
            for item in items { queue.insert(item, after: nil) }
            return queue
        })
        let coordinator = CarPlayCoordinator(engine: engine)
        engine.monitor = coordinator
        let store = CarLibraryStore.shared
        let url = try carTestAudio()
        defer {
            engine.stopOnMainThread(releaseSession: true)
            store.clear()
            try? FileManager.default.removeItem(at: url)
            try? FileManager.default.removeItem(at: directory)
        }
        store.clear()
        let book = CarLibraryBook(id: "rewind", title: "Rewind", author: nil, artworkUrl: nil,
            durationSeconds: 6, positionSeconds: 3, status: "inProgress", downloaded: true, volumeGain: nil,
            tracks: [CarLibraryTrack(id: "one", title: "One", url: url.absoluteString, durationSeconds: 6, bookOffsetSeconds: 0)],
            chapters: [])
        store.save(CarLibrarySnapshot(scopePrefix: "seek-test", playbackRate: 1, updatedAt: 0, books: [book]))
        XCTAssertTrue(coordinator.play(book: book, atBookPosition: nil))
        until("resume position is reached") { engine.status.isPlaying && engine.status.positionSeconds >= 3 }
        engine.pause()
        coordinator.carSceneDidDisconnect()
        queue.holdNextSeek = true
        engine.skip(bySeconds: -2)
        until("remote rewind is waiting on the media engine") { queue.heldSeek != nil }
        let before = try XCTUnwrap(coordinator.pendingSessions().first)
        XCTAssertGreaterThanOrEqual(before.positionSeconds, 3)
        XCTAssertFalse(before.intentionalRegression)
        engine.pause()
        let pending = try XCTUnwrap(engine.recoveryState(forScope: "seek-test:rewind"))
        XCTAssertEqual(pending.positionSeconds, before.positionSeconds - 2, accuracy: 0.1)
        coordinator.carSceneDidDisconnect()
        let whileSeeking = try XCTUnwrap(coordinator.pendingSessions().first)
        XCTAssertEqual(whileSeeking.positionSeconds, before.positionSeconds, accuracy: 0.1)
        XCTAssertFalse(whileSeeking.intentionalRegression)
        coordinator.acknowledgeSessions([book.id: whileSeeking.updatedAt])
        queue.releaseHeldSeek()
        until("reached rewind published") {
            guard let saved = coordinator.pendingSessions().first else { return false }
            return saved.positionSeconds < before.positionSeconds - 1 && saved.intentionalRegression
        }
        let after = try XCTUnwrap(coordinator.pendingSessions().first)
        XCTAssertGreaterThan(after.updatedAt, whileSeeking.updatedAt)
        coordinator.acknowledgeSessions([book.id: whileSeeking.updatedAt])
        XCTAssertEqual(coordinator.pendingSessions().first?.intentionalRegression, true)
        coordinator.acknowledgeSessions([book.id: after.updatedAt])
        coordinator.carSceneDidDisconnect()
        XCTAssertEqual(coordinator.pendingSessions().first?.intentionalRegression, false)
    }

    func testCarGapStopSavesTheRetriedEndOfTrack() throws {
        try exerciseCarGapStop(retrySucceeds: true)
    }

    func testCarGapStopKeepsTheLastSavedPositionWhenEveryWriteFails() throws {
        try exerciseCarGapStop(retrySucceeds: false)
    }

    /// CarPlay reaches the end of the last playable track before a missing
    /// one while the checkpoint folder refuses writes. The session handed to
    /// the app must hold the newest position on disk, never a reset or a
    /// finished book.
    private func exerciseCarGapStop(retrySucceeds: Bool) throws {
        let checkpointDirectory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let engine = AudiobookPlayer(checkpointStore: NativeAudioCheckpointStore(directory: checkpointDirectory))
        let coordinator = CarPlayCoordinator(engine: engine)
        let monitor = GapStopMonitor(coordinator: coordinator)
        engine.monitor = monitor
        let store = CarLibraryStore.shared
        let url = try carTestAudio()
        func setWritable(_ writable: Bool) throws {
            try FileManager.default.setAttributes([.posixPermissions: writable ? 0o755 : 0o555],
                                                  ofItemAtPath: checkpointDirectory.path)
        }
        defer {
            try? setWritable(true)
            engine.stopOnMainThread(releaseSession: true)
            store.clear()
            try? FileManager.default.removeItem(at: url)
            try? FileManager.default.removeItem(at: checkpointDirectory)
        }

        store.clear()
        let book = CarLibraryBook(
            id: "gap-book", title: "Gap Book", author: nil, artworkUrl: nil, durationSeconds: 18,
            positionSeconds: 1, status: "inProgress", downloaded: true, volumeGain: nil,
            tracks: [
                CarLibraryTrack(id: "one", title: "One", url: url.absoluteString, durationSeconds: 6, bookOffsetSeconds: 0),
                CarLibraryTrack(id: "two", title: "Two", url: "", durationSeconds: 6, bookOffsetSeconds: 6),
                CarLibraryTrack(id: "three", title: "Three", url: url.absoluteString, durationSeconds: 6, bookOffsetSeconds: 12)
            ],
            chapters: []
        )
        store.save(CarLibrarySnapshot(scopePrefix: "gap-test", playbackRate: 1.5, updatedAt: 0, books: [book]))
        XCTAssertTrue(coordinator.play(book: book, atBookPosition: nil, restorePendingSession: false))

        let scope = "gap-test:gap-book"
        until("a checkpoint past the resume point is saved") {
            engine.status.isPlaying && (engine.recoveryState(forScope: scope)?.positionSeconds ?? 0) >= 1
        }
        try setWritable(false)
        let durable = try XCTUnwrap(engine.recoveryState(forScope: scope))
        monitor.beforeFinish = { if retrySucceeds { try? setWritable(true) } }
        until("the car stops before the missing track") { monitor.finished && !engine.status.isLoaded }

        XCTAssertNil(coordinator.carOwnedBookId)
        let session = try XCTUnwrap(store.pendingSessions().first { $0.bookId == "gap-book" })
        XCTAssertFalse(session.finished)
        XCTAssertEqual(session.trackId, "one")
        if retrySucceeds {
            XCTAssertEqual(session.positionSeconds, 6, accuracy: 0.25)
            XCTAssertEqual(session.bookPositionSeconds, 6, accuracy: 0.25)
        } else {
            XCTAssertEqual(session.positionSeconds, durable.positionSeconds, accuracy: 0.001)
            XCTAssertGreaterThanOrEqual(session.positionSeconds, 1)
        }
    }
}

/// Lets a test act between the player's end-of-queue write and the car's
/// response to it, then forwards everything to the coordinator.
private final class GapStopMonitor: AudiobookPlayerMonitor {
    let coordinator: CarPlayCoordinator
    var beforeFinish: (() -> Void)?
    private(set) var finished = false
    init(coordinator: CarPlayCoordinator) { self.coordinator = coordinator }

    func audiobookPlayer(_ player: AudiobookPlayer, didPersist checkpoint: NativeAudioCheckpoint) {
        coordinator.audiobookPlayer(player, didPersist: checkpoint)
    }
    func audiobookPlayerDidChangePlaybackState(_ player: AudiobookPlayer) {
        coordinator.audiobookPlayerDidChangePlaybackState(player)
    }
    func audiobookPlayerDidFinishPlayback(_ player: AudiobookPlayer) {
        beforeFinish?()
        coordinator.audiobookPlayerDidFinishPlayback(player)
        finished = true
    }
    func audiobookPlayer(_ player: AudiobookPlayer, didFail message: String) {
        coordinator.audiobookPlayer(player, didFail: message)
    }
    func audiobookPlayerDidSeekDeliberately(_ player: AudiobookPlayer) {
        coordinator.audiobookPlayerDidSeekDeliberately(player)
    }
}
