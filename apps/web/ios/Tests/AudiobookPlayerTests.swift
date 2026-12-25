import AVFoundation
import MediaPlayer
import UIKit
import XCTest

/// AudiobookPlayer and its checkpoint store, driven through real AVFoundation
/// playback of generated silent WAV files in an isolated simulator test bundle.
@MainActor
final class AudiobookPlayerTests: XCTestCase {
    nonisolated override class func setUp() {
        super.setUp()
        finishFirstNowPlayingUpdate()
    }

    func testCompactAudioSourceKeepsCredentialsAndOtherSources() throws {
        let source = try XCTUnwrap(URL(string: "https://server.test/prefix/api/books/book/tracks/track/stream?token=private%2Bvalue&compact=0"))
        let compact = compactAudioSource(source)
        let query = try XCTUnwrap(URLComponents(url: compact, resolvingAgainstBaseURL: false)?.queryItems)
        XCTAssertEqual(query.filter { $0.name == "compact" }.map(\.value), ["1"])
        XCTAssertEqual(query.first { $0.name == "token" }?.value, "private+value")
        XCTAssertEqual(compactAudioSource(compact), compact)
        XCTAssertTrue(sameAudioSource(source, compact))
        let packet = try XCTUnwrap(packetAudioSource(source))
        XCTAssertEqual(packet.path, "/prefix/api/books/book/tracks/track/packet-stream")
        let packetQuery = try XCTUnwrap(URLComponents(url: packet, resolvingAgainstBaseURL: false)?.queryItems)
        XCTAssertEqual(packetQuery.first { $0.name == "token" }?.value, "private+value")
        XCTAssertFalse(packetQuery.contains { $0.name == "compact" })
        for path in ["file:///downloads/book.m4b", "https://server.test/Audio/id/stream", "https://server.test/api/books/book/download"] {
            let url = try XCTUnwrap(URL(string: path))
            XCTAssertEqual(compactAudioSource(url), url)
            XCTAssertNil(packetAudioSource(url))
        }
    }

    func testCheckpointReadKeepsLegacyUntilFirstAtomicWriteAndScopesRecovery() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: directory)
        }
        let key = "operalibre.native-audio-checkpoint.v1"
        let legacy = NativeAudioCheckpoint(scopeKey: "account:book", trackId: "track",
            positionSeconds: 12, bookPositionSeconds: 112, durationSeconds: 90, updatedAt: 1)
        defaults.set(try JSONEncoder().encode(legacy), forKey: key)
        let store = NativeAudioCheckpointStore(directory: directory, defaults: defaults)
        XCTAssertEqual(store.read()?.positionSeconds, 12)
        let latest = NativeAudioCheckpoint(scopeKey: "account:book", trackId: "track",
            positionSeconds: 53, bookPositionSeconds: 153, durationSeconds: 90, updatedAt: 2)
        try store.write(latest)
        let relaunched = AudiobookPlayer(checkpointStore: store)
        XCTAssertEqual(relaunched.recoveryState(forScope: "account:book")?.bookPositionSeconds, 153)
        XCTAssertNil(relaunched.recoveryState(forScope: "another-account:book"))
    }

    @MainActor
    func testStartupResumeControlsAndBookSwitch() throws {
        try exerciseStartupControls(failPauseWrite: false)
    }

    @MainActor
    func testCheckpointWriteFailureLeavesPlaybackPaused() throws {
        try exerciseStartupControls(failPauseWrite: true)
    }

    @MainActor
    private func exerciseStartupControls(failPauseWrite: Bool) throws {
        let checkpointDirectory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let store = NativeAudioCheckpointStore(directory: checkpointDirectory)
        let engine = AudiobookPlayer(checkpointStore: store)
        let observer = PlayerEventObserver()
        engine.observer = observer
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".wav")
        try writeSilentWAV(to: url, seconds: 10)
        defer {
            engine.stopOnMainThread(releaseSession: true)
            try? FileManager.default.removeItem(at: url)
            try? FileManager.default.removeItem(at: checkpointDirectory)
        }

        func load(_ id: String, position: Double, autoplay: Bool) {
            engine.load(AudiobookLoadRequest(url: url, positionSeconds: position, rate: 1.75,
                volume: 0.9, gain: 1, autoplay: autoplay, recoveryScopeKey: "startup-test",
                recoveryTrackId: id, recoveryBookOffsetSeconds: 0, queue: []))
        }
        load("first", position: 3, autoplay: true)
        until("resume and duration ready") {
            engine.status.isPlaying && engine.status.positionSeconds >= 3 && engine.status.durationSeconds != nil
        }
        XCTAssertLessThan(engine.status.positionSeconds, 4)
        XCTAssertEqual(engine.playbackRate, 1.75)
        XCTAssertEqual(engine.status.durationSeconds ?? 0, 10, accuracy: 0.05)
        until("clock advanced beyond initial checkpoint") { engine.status.positionSeconds >= 4 }
        let paused = expectation(description: "native pause completes after checkpoint")
        if failPauseWrite {
            // A directory at the atomic replacement destination makes the write fail.
            let destination = checkpointDirectory.appendingPathComponent("checkpoint.json")
            if FileManager.default.fileExists(atPath: destination.path) {
                try FileManager.default.removeItem(at: destination)
            }
            try FileManager.default.createDirectory(at: destination, withIntermediateDirectories: true)
            engine.pause { error in
                XCTAssertNotNil(error)
                XCTAssertFalse(engine.status.isPlaying)
                paused.fulfill()
            }
            wait(for: [paused], timeout: 10)
            return
        }
        engine.pause { error in
            XCTAssertNil(error)
            let relaunched = AudiobookPlayer(checkpointStore: store)
            let recovered = relaunched.recoveryState(forScope: "startup-test")
            XCTAssertFalse(engine.status.isPlaying)
            XCTAssertEqual(recovered?.trackId, "first")
            XCTAssertGreaterThanOrEqual(recovered?.positionSeconds ?? 0, 4)
            XCTAssertEqual(recovered?.positionSeconds ?? 0, engine.status.positionSeconds, accuracy: 0.1)
            paused.fulfill()
        }
        wait(for: [paused], timeout: 10)
        engine.seek(toPositionSeconds: 5)
        until("paused seek") { abs(engine.status.positionSeconds - 5) < 0.1 }
        XCTAssertFalse(engine.status.isPlaying)
        observer.ready = false
        engine.seek(toPositionSeconds: 5)
        engine.skip(bySeconds: 1)
        until("superseding remote seek is ready") {
            observer.ready && abs(engine.status.positionSeconds - 6) < 0.1
        }
        XCTAssertFalse(engine.status.isPlaying)
        engine.play()
        until("play again") { engine.status.isPlaying }
        load("second", position: 2, autoplay: true)
        until("switch at selected speed") {
            engine.status.trackId == "second" && engine.status.isPlaying && engine.status.positionSeconds >= 2
        }
        XCTAssertLessThan(engine.status.positionSeconds, 3)
        XCTAssertEqual(engine.playbackRate, 1.75)
        engine.pause()
        until("pause second book") { !engine.status.isPlaying }
        load("third", position: 4, autoplay: false)
        until("paused book loads duration") { engine.status.trackId == "third" && engine.status.durationSeconds != nil }
        XCTAssertFalse(engine.status.isPlaying, "Duration completion must not start a paused book")
        XCTAssertEqual(engine.status.positionSeconds, 4, accuracy: 0.05)
        XCTAssertEqual(engine.playbackRate, 1.75)

        let queue = ["queue-first", "queue-next"].enumerated().map { index, id in
            NativeAudioQueuedTrack(url: url, trackId: id, bookOffsetSeconds: Double(index) * 10,
                title: id, artist: "Fixture", album: "Queue", chapters: [])
        }
        engine.load(AudiobookLoadRequest(url: url, positionSeconds: 9.5, rate: 1.75,
            volume: 0.9, gain: 1.5, autoplay: true, recoveryScopeKey: "queue-test",
            recoveryTrackId: "queue-first", recoveryBookOffsetSeconds: 0, queue: queue))
        until("queue advances with playback settings") {
            engine.status.trackId == "queue-next" && engine.status.isPlaying && observer.ready
        }
        XCTAssertEqual(engine.playbackRate, 1.75)
        XCTAssertEqual(engine.status.title, "queue-next")
        XCTAssertLessThan(engine.status.positionSeconds, 2)
    }

    @MainActor
    func testCancelledRemoteSeekDuringQueueAdvance() throws {
        let queuePlayer = SeekControlledQueuePlayer()
        queuePlayer.holdNextSeek = true
        let engine = AudiobookPlayer(makeQueuePlayer: { items in
            for item in items { queuePlayer.insert(item, after: nil) }
            return queuePlayer
        })
        let observer = PlayerEventObserver()
        engine.observer = observer
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".wav")
        try writeSilentWAV(to: url, seconds: 10)
        defer { engine.stop(releaseSession: true); try? FileManager.default.removeItem(at: url) }

        func publishState() {
            NotificationCenter.default.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        }
        let queue = ["cancel-first", "cancel-next"].enumerated().map { index, id in
            NativeAudioQueuedTrack(url: url, trackId: id, bookOffsetSeconds: Double(index) * 10,
                title: id, artist: "Fixture", album: "Queue", chapters: [])
        }
        engine.load(AudiobookLoadRequest(url: url, positionSeconds: 3, rate: 1.75,
            volume: 0.9, gain: 1, autoplay: false, recoveryScopeKey: "cancel-queue-test",
            recoveryTrackId: "cancel-first", recoveryBookOffsetSeconds: 0, queue: queue))
        until("initial resume seek held") { queuePlayer.heldSeek != nil }
        publishState()
        XCTAssertFalse(observer.positionReady, "Initial activation must wait for the resume seek")
        XCTAssertFalse(observer.ready)
        XCTAssertEqual(engine.status.positionSeconds, 3, accuracy: 0.01)
        XCTAssertEqual(CMTimeGetSeconds(queuePlayer.currentTime()), 0, accuracy: 0.01)
        engine.play()
        let playHandled = expectation(description: "play intent handled")
        DispatchQueue.main.async { playHandled.fulfill() }
        wait(for: [playHandled], timeout: 2)
        XCTAssertFalse(engine.status.isPlaying, "Play must not bypass the initial resume seek")
        queuePlayer.releaseHeldSeek()
        until("initial resume completed") {
            publishState()
            return observer.ready && engine.status.isPlaying
        }
        XCTAssertGreaterThanOrEqual(engine.status.positionSeconds, 3)
        engine.pause()
        until("paused before canceled remote seek") { !engine.status.isPlaying }
        let firstItem = try XCTUnwrap(queuePlayer.currentItem)
        queuePlayer.cancelNextSeekByAdvancing = true
        engine.skip(bySeconds: 1)
        until("real queue advance observed") { engine.status.trackId == "cancel-next" }
        XCTAssertFalse(queuePlayer.currentItem === firstItem)
        XCTAssertEqual(queuePlayer.cancelledSeekCount, 1)
        publishState()
        XCTAssertTrue(observer.positionReady, "Queue advance must restore readiness after a canceled seek")
        XCTAssertEqual(observer.intentionalSeekCount, 0, "The old item's remote seek must not reach the new item")
        engine.play()
        until("next item clock progresses") {
            publishState()
            return observer.ready && engine.status.positionSeconds > 0.5
        }
        XCTAssertEqual(engine.playbackRate, 1.75)
        // The clock stops after pause() returns; on a loaded runner it ran on
        // for 150 ms, past the position pause() saved. Watch only for the save
        // that follows, once the clock has stopped.
        engine.pause()
        let monitor = StoppedClockCheckpointMonitor(player: queuePlayer)
        engine.monitor = monitor
        until("next item paused and saved where its clock stopped") {
            !engine.status.isPlaying && monitor.savedWhileStopped
        }
        let checkpoint = try XCTUnwrap(engine.recoveryState(forScope: "cancel-queue-test"))
        XCTAssertEqual(checkpoint.trackId, "cancel-next")
        XCTAssertGreaterThan(checkpoint.positionSeconds, 0.5)
        XCTAssertEqual(checkpoint.bookPositionSeconds, 10 + checkpoint.positionSeconds, accuracy: 0.01)
        XCTAssertEqual(checkpoint.positionSeconds, engine.status.positionSeconds, accuracy: 0.1)
        observer.ready = false
        engine.seek(toPositionSeconds: 2)
        until("next item app seek completes") {
            publishState()
            return observer.ready && abs(engine.status.positionSeconds - 2) < 0.1
        }
        XCTAssertEqual(observer.intentionalSeekCount, 0)
    }

    @MainActor
    func testPreloadedFailureLetsCurrentTrackFinishAndRetriesTheMissingTrackInOrder() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let audio = directory.appendingPathComponent("healthy.wav")
        let missing = directory.appendingPathComponent("next.wav")
        let format = try XCTUnwrap(AVAudioFormat(standardFormatWithSampleRate: 8_000, channels: 1))
        let pcm = try XCTUnwrap(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 64_000))
        pcm.frameLength = 64_000
        pcm.floatChannelData?[0].initialize(repeating: 0, count: Int(pcm.frameLength))
        try AVAudioFile(forWriting: audio, settings: format.settings).write(from: pcm)

        var firstQueue: [AVPlayerItem] = []
        let engine = AudiobookPlayer(checkpointStore: NativeAudioCheckpointStore(directory: directory)) { items in
            if firstQueue.isEmpty { firstQueue = items }
            return AVQueuePlayer(items: items)
        }
        let observer = PlayerEventObserver()
        engine.observer = observer
        defer {
            engine.stopOnMainThread(releaseSession: true)
            try? FileManager.default.removeItem(at: directory)
        }
        let tracks = [audio, missing, audio].enumerated().map { index, url in
            NativeAudioQueuedTrack(url: url, trackId: "track-\(index)", bookOffsetSeconds: Double(index * 8),
                                   title: "Track \(index)", artist: "Fixture", album: "Queue", chapters: [])
        }
        engine.load(AudiobookLoadRequest(url: audio, positionSeconds: 0, rate: 2, volume: 0, gain: 1,
            autoplay: true, recoveryScopeKey: "future-failure", recoveryTrackId: tracks[0].trackId,
            recoveryBookOffsetSeconds: 0, queue: tracks))
        let preloadedFailure = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            firstQueue.count == 3 && firstQueue[1].status == .failed && engine.status.isPlaying
                && engine.status.trackId == tracks[0].trackId
        }, object: nil)
        wait(for: [preloadedFailure], timeout: 3)
        XCTAssertTrue(observer.errors.isEmpty, "A failed preload interrupted the healthy current track")

        try FileManager.default.copyItem(at: audio, to: missing)
        let retriedTrack = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            engine.status.trackId == tracks[1].trackId && engine.status.isPlaying && engine.status.positionSeconds > 0.1
        }, object: nil)
        wait(for: [retriedTrack], timeout: 6)
        XCTAssertTrue(observer.errors.isEmpty)
    }

    @MainActor
    func testTrackThatCannotLoadKeepsThePlaceAtEveryStart() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let store = NativeAudioCheckpointStore(directory: directory)
        let tracks = (0..<3).map { index in
            NativeAudioQueuedTrack(url: directory.appendingPathComponent("track-\(index).wav"), trackId: "track-\(index)",
                                   bookOffsetSeconds: Double(index * 10), title: "Track \(index)", artist: "Fixture",
                                   album: "Queue", chapters: [])
        }
        // The queue has somewhere to go on to by itself, in tracks shorter than the saved place.
        for track in tracks.dropFirst() { try writeSilentWAV(to: track.url, seconds: 3) }
        var queuePlayer: AVQueuePlayer?
        var firstItem: AVPlayerItem?
        var engine = AudiobookPlayer(checkpointStore: store)
        defer {
            engine.stopOnMainThread(releaseSession: true)
            try? FileManager.default.removeItem(at: directory)
        }
        for launch in 1...3 {
            engine.stopOnMainThread(releaseSession: true)
            engine = AudiobookPlayer(checkpointStore: store) { items in
                firstItem = items.first
                let made = AVQueuePlayer(items: items)
                queuePlayer = made
                return made
            }
            let observer = PlayerEventObserver()
            engine.observer = observer
            engine.load(AudiobookLoadRequest(url: tracks[0].url, positionSeconds: store.read()?.positionSeconds ?? 7,
                rate: 1, volume: 0, gain: 1, autoplay: false, recoveryScopeKey: "no-server",
                recoveryTrackId: tracks[0].trackId, recoveryBookOffsetSeconds: 0, queue: tracks))
            let passedOver = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
                !observer.errors.isEmpty && queuePlayer?.currentItem !== firstItem
            }, object: nil)
            wait(for: [passedOver], timeout: 5)
            // The queue reports its move after the item it left.
            RunLoop.current.run(until: Date().addingTimeInterval(0.3))
            XCTAssertEqual(engine.status.trackId, "track-0", "Launch \(launch) moved the place on")
            XCTAssertEqual(engine.status.positionSeconds, 7, accuracy: 0.01)
            let checkpoint = try XCTUnwrap(engine.recoveryState(forScope: "no-server"))
            XCTAssertEqual(checkpoint.trackId, "track-0")
            XCTAssertEqual(checkpoint.positionSeconds, 7, accuracy: 0.01)

            // The length of the track the queue went on to is not shown for the one that failed.
            let nextLength = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
                abs((queuePlayer?.currentItem?.duration.seconds ?? 0) - 3) < 0.05
            }, object: nil)
            wait(for: [nextLength], timeout: 5)
            engine.pause()
            XCTAssertNil(engine.status.durationSeconds)
            let info = try XCTUnwrap(MPNowPlayingInfoCenter.default().nowPlayingInfo)
            XCTAssertEqual(info[MPMediaItemPropertyTitle] as? String, "Track 0")
            XCTAssertEqual(info[MPNowPlayingInfoPropertyElapsedPlaybackTime] as? Double ?? -1, 7, accuracy: 0.01)
            XCTAssertNil(info[MPMediaItemPropertyPlaybackDuration])
        }

        // Skipping back moves in the track that failed, not in the one the queue went on to.
        engine.skip(bySeconds: -1)
        let skipped = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            store.read()?.positionSeconds == 6
        }, object: nil)
        wait(for: [skipped], timeout: 5)
        RunLoop.current.run(until: Date().addingTimeInterval(0.3))
        XCTAssertEqual(store.read()?.trackId, "track-0")
        XCTAssertEqual(try XCTUnwrap(store.read()).positionSeconds, 6, accuracy: 0.01)

        // Once the file can be reached, play goes on from the same place.
        try writeSilentWAV(to: tracks[0].url, seconds: 10)
        engine.play()
        let playing = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            engine.status.isPlaying && engine.status.trackId == "track-0" && engine.status.positionSeconds > 6.1
        }, object: nil)
        wait(for: [playing], timeout: 6)
    }

    @MainActor
    func testMidstreamFailureStopsTheNativeAndLockScreenClocksAtTheSamePosition() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let audio = directory.appendingPathComponent("silence.wav")
        let format = try XCTUnwrap(AVAudioFormat(standardFormatWithSampleRate: 8_000, channels: 1))
        let pcm = try XCTUnwrap(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 80_000))
        pcm.frameLength = 80_000
        pcm.floatChannelData?[0].initialize(repeating: 0, count: Int(pcm.frameLength))
        try AVAudioFile(forWriting: audio, settings: format.settings).write(from: pcm)
        let player = AVQueuePlayer()
        let engine = AudiobookPlayer(checkpointStore: NativeAudioCheckpointStore(directory: directory)) { items in
            items.forEach { player.insert($0, after: nil) }
            return player
        }
        let observer = PlayerEventObserver()
        engine.observer = observer
        defer {
            engine.stopOnMainThread(releaseSession: true)
            try? FileManager.default.removeItem(at: directory)
        }
        engine.load(AudiobookLoadRequest(url: audio, positionSeconds: 3, rate: 1, volume: 0, gain: 1,
            autoplay: true, recoveryScopeKey: "midstream-failure", recoveryTrackId: "track",
            recoveryBookOffsetSeconds: 10, queue: []))
        let playing = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            engine.status.isPlaying && engine.status.positionSeconds > 3.1
        }, object: nil)
        wait(for: [playing], timeout: 5)
        let item = try XCTUnwrap(player.currentItem)
        let position = engine.status.positionSeconds
        NotificationCenter.default.post(name: .AVPlayerItemFailedToPlayToEndTime, object: item,
            userInfo: [AVPlayerItemFailedToPlayToEndTimeErrorKey: URLError(.networkConnectionLost)])
        NotificationCenter.default.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        XCTAssertFalse(engine.status.isPlaying)
        XCTAssertEqual(MPNowPlayingInfoCenter.default().nowPlayingInfo?[MPNowPlayingInfoPropertyPlaybackRate] as? Double, 0)
        XCTAssertEqual(observer.errors.count, 1)
        // Playback keeps running between reading `position` and the failure, so a
        // slow simulator stops a little later. Compare with where the engine says it
        // stopped: asking the player can block while its pause is still finishing.
        let stopped = engine.status.positionSeconds
        XCTAssertGreaterThanOrEqual(stopped, position - 0.05)
        let checkpoint = try XCTUnwrap(engine.recoveryState(forScope: "midstream-failure"))
        XCTAssertEqual(checkpoint.bookPositionSeconds, 10 + stopped, accuracy: 0.1)
    }

    @MainActor
    func testInitialItemRetryKeepsItsPositionAfterQueueAdvances() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".wav")
        try writeSilentWAV(to: url, seconds: 10)
        let nextURL = url.deletingPathExtension().appendingPathExtension("next.wav")
        try writeSilentWAV(to: nextURL, seconds: 20)
        defer {
            try? FileManager.default.removeItem(at: url)
            try? FileManager.default.removeItem(at: nextURL)
        }

        func until(_ name: String, _ predicate: @escaping () -> Bool) {
            self.until(name, returnIfAlreadyTrue: true, predicate)
        }
        for (pendingSeek, clipPreview) in [(false, false), (true, false), (false, true), (true, true)] {
            let original = SeekControlledQueuePlayer()
            let replacement = SeekControlledQueuePlayer()
            replacement.holdNextSeek = true
            var loads = 0
            let checkpointDirectory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            let store = NativeAudioCheckpointStore(directory: checkpointDirectory)
            let engine = AudiobookPlayer(checkpointStore: store, makeQueuePlayer: { items in
                let player = loads == 0 ? original : replacement
                loads += 1
                for item in items { player.insert(item, after: nil) }
                return player
            })
            defer {
                engine.stopOnMainThread(releaseSession: true)
                try? FileManager.default.removeItem(at: checkpointDirectory)
            }
            let scope = "item-retry-" + UUID().uuidString
            let tracks = ["retry-first", "retry-next"].enumerated().map { index, id in
                NativeAudioQueuedTrack(url: index == 0 ? url : nextURL, trackId: id, bookOffsetSeconds: Double(index) * 10,
                    title: id, artist: "Fixture", album: "Queue", chapters: [])
            }
            engine.load(AudiobookLoadRequest(url: url, positionSeconds: 3, rate: 1.5,
                volume: 0, gain: 1, autoplay: true, recoveryScopeKey: scope,
                recoveryTrackId: "retry-first", recoveryBookOffsetSeconds: 0, queue: tracks))
            until("first item playing") { engine.status.isPlaying && original.currentTime().seconds > 3.1 }
            engine.pause()
            until("first item paused") { !engine.status.isPlaying }
            if clipPreview {
                engine.seek(toPositionSeconds: 5, clipPreview: true)
                until("preview seek established") { engine.isClipPreview && abs(engine.status.positionSeconds - 5) < 0.01 }
            }
            let listeningCheckpoint = try XCTUnwrap(engine.recoveryState(forScope: scope))
            let failedItem = try XCTUnwrap(original.currentItem)
            if pendingSeek {
                original.holdNextSeek = true
                engine.seek(toPositionSeconds: 7, clipPreview: clipPreview)
                until("pending seek held") { original.heldSeek != nil }
            }
            let expected = pendingSeek ? 7.0 : failedItem.currentTime().seconds
            // Stay on this main-queue turn, ahead of the queued current-item observer.
            original.advanceToNextItem()
            original.reportedTime = CMTime(seconds: 0.5, preferredTimescale: 600)
            XCTAssertFalse(original.currentItem === failedItem)
            XCTAssertTrue(engine.retryInitialItem(failedItem))
            XCTAssertEqual(loads, 2)
            let checkpoint = try XCTUnwrap(AudiobookPlayer(checkpointStore: store).recoveryState(forScope: scope))
            XCTAssertEqual(checkpoint.scopeKey, scope)
            XCTAssertEqual(checkpoint.trackId, "retry-first")
            XCTAssertEqual(checkpoint.durationSeconds ?? -1, 10, accuracy: 0.01)
            let expectedRecovery = clipPreview ? listeningCheckpoint.positionSeconds : expected
            XCTAssertEqual(checkpoint.positionSeconds, expectedRecovery, accuracy: 0.01)
            XCTAssertEqual(engine.isClipPreview, clipPreview)
            if clipPreview { XCTAssertEqual(checkpoint.updatedAt, listeningCheckpoint.updatedAt) }
            until("retry resume seek held") { replacement.heldSeek != nil }
            XCTAssertEqual(engine.status.trackId, "retry-first")
            XCTAssertEqual(engine.status.positionSeconds, expected, accuracy: 0.01)
            XCTAssertEqual(engine.recoveryState(forScope: scope)?.positionSeconds ?? -1, expectedRecovery, accuracy: 0.01)
            guard abs(engine.status.positionSeconds - expected) < 0.01 else { return }
            replacement.releaseHeldSeek()
            until("retry reaches its own position") { abs(replacement.currentTime().seconds - expected) < 0.01 }
            XCTAssertEqual(engine.playbackRate, 1.5)
            XCTAssertFalse(engine.status.isPlaying)
            XCTAssertEqual(engine.isClipPreview, clipPreview)
            XCTAssertEqual(engine.recoveryState(forScope: scope)?.positionSeconds ?? -1, expectedRecovery, accuracy: 0.01)
        }
    }

    func testInterruptedSeekOnSameItemRestoresReadiness() throws {
        let queuePlayer = SeekControlledQueuePlayer()
        let engine = AudiobookPlayer(makeQueuePlayer: { items in
            for item in items { queuePlayer.insert(item, after: nil) }
            return queuePlayer
        })
        let observer = PlayerEventObserver()
        engine.observer = observer
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".wav")
        try writeSilentWAV(to: url, seconds: 10)
        defer { engine.stop(releaseSession: true); try? FileManager.default.removeItem(at: url) }

        func publishState() {
            NotificationCenter.default.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        }
        engine.load(AudiobookLoadRequest(url: url, positionSeconds: 3, rate: 1,
            volume: 0.9, gain: 1, autoplay: false, recoveryScopeKey: "interrupted-seek-test",
            recoveryTrackId: "interrupted", recoveryBookOffsetSeconds: 0, queue: []))
        until("initial resume completed") {
            publishState()
            return observer.ready
        }
        XCTAssertEqual(engine.status.positionSeconds, 3, accuracy: 0.05)

        // A single interruption is retried and still reaches the target.
        queuePlayer.interruptSeeksInPlace = 1
        observer.ready = false
        engine.seek(toPositionSeconds: 6)
        until("retried seek reaches target") {
            publishState()
            return observer.ready && abs(engine.status.positionSeconds - 6) < 0.05
        }
        XCTAssertEqual(queuePlayer.cancelledSeekCount, 1)

        // A seek that never lands follows the audio instead of the unreached target.
        queuePlayer.interruptSeeksInPlace = 3
        observer.ready = false
        engine.seek(toPositionSeconds: 9)
        until("unreached seek restores readiness") {
            publishState()
            return queuePlayer.cancelledSeekCount == 4 && observer.positionReady && observer.ready
        }
        XCTAssertEqual(queuePlayer.cancelledSeekCount, 4)
        XCTAssertEqual(engine.status.positionSeconds, 6, accuracy: 0.05)
        let checkpoint = try XCTUnwrap(engine.recoveryState(forScope: "interrupted-seek-test"))
        XCTAssertEqual(checkpoint.positionSeconds, 6, accuracy: 0.05)
        XCTAssertTrue(observer.errors.isEmpty)

        // An initial resume that never lands fails over rather than staying
        // unready or playing from the wrong place.
        queuePlayer.interruptSeeksInPlace = 3
        observer.ready = false
        observer.positionReady = false
        engine.load(AudiobookLoadRequest(url: url, positionSeconds: 4, rate: 1,
            volume: 0.9, gain: 1, autoplay: false, recoveryScopeKey: "interrupted-seek-test",
            recoveryTrackId: "interrupted", recoveryBookOffsetSeconds: 0, queue: []))
        until("unreached resume reports failure") { !observer.errors.isEmpty }
        XCTAssertEqual(queuePlayer.cancelledSeekCount, 7)
        publishState()
        XCTAssertFalse(observer.positionReady)
        XCTAssertEqual(engine.status.positionSeconds, 4, accuracy: 0.01)
        engine.pause()
        let pauseHandled = expectation(description: "pause checkpoint written")
        DispatchQueue.main.async { pauseHandled.fulfill() }
        wait(for: [pauseHandled], timeout: 2)
        let resumeCheckpoint = try XCTUnwrap(engine.recoveryState(forScope: "interrupted-seek-test"))
        XCTAssertEqual(resumeCheckpoint.positionSeconds, 4, accuracy: 0.01)
    }

    @MainActor
    func testInitialStreamRemovalReportsLoadFailure() throws {
        let queuePlayer = AVQueuePlayer()
        let engine = AudiobookPlayer(makeQueuePlayer: { items in
            for item in items { queuePlayer.insert(item, after: nil) }
            return queuePlayer
        })
        let observer = PlayerEventObserver()
        engine.observer = observer
        let url = URL(string: "https://example.invalid/interrupted.m4b")!
        defer { engine.stop(releaseSession: true) }

        engine.load(AudiobookLoadRequest(url: url, positionSeconds: 120, rate: 1,
            volume: 0.9, gain: 1, autoplay: true, recoveryScopeKey: "load-failure-test",
            recoveryTrackId: "interrupted", recoveryBookOffsetSeconds: 0, queue: []))
        let loaded = expectation(description: "player created")
        DispatchQueue.main.async { loaded.fulfill() }
        wait(for: [loaded], timeout: 2)

        queuePlayer.removeAllItems()
        let failed = expectation(description: "missing initial item reports failure")
        let timer = Timer.scheduledTimer(withTimeInterval: 0.01, repeats: true) { timer in
            MainActor.assumeIsolated {
                if !observer.errors.isEmpty { timer.invalidate(); failed.fulfill() }
            }
        }
        defer { timer.invalidate() }
        wait(for: [failed], timeout: 2)
        XCTAssertEqual(observer.errors.last, "The audio track could not be loaded.")
    }
}

/// Answers packet-audio requests from memory, so the shared transport can be
/// exercised without a server. A held reply waits until the test releases it.
final class PacketStubProtocol: URLProtocol {
    enum Reply { case body(status: Int, type: String, Data), failure(URLError.Code), held }
    private static let lock = NSLock()
    private static var handler: (URLRequest) -> Reply = { _ in .failure(.badServerResponse) }
    private static var log: [URL] = []
    private static var waiting: [PacketStubProtocol] = []
    private var thread: Thread?
    private var stopped = false

    static func serve(_ handler: @escaping (URLRequest) -> Reply) {
        lock.lock(); defer { lock.unlock() }
        self.handler = handler; log = []; waiting = []
    }
    static var requests: [URL] { lock.lock(); defer { lock.unlock() }; return log }
    static var heldCount: Int { lock.lock(); defer { lock.unlock() }; return waiting.count }
    /// Delivers every held reply as an audio window, as a late server would.
    static func releaseHeld() {
        lock.lock(); let held = waiting; waiting = []; lock.unlock()
        for request in held {
            guard let thread = request.thread else { continue }
            request.perform(#selector(deliverLate), on: thread, with: nil, waitUntilDone: false)
        }
    }

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        thread = Thread.current
        Self.lock.lock()
        Self.log.append(request.url!)
        let reply = Self.handler(request)
        if case .held = reply { Self.waiting.append(self) }
        Self.lock.unlock()
        switch reply {
        case .body(let status, let type, let body): deliver(status: status, type: type, body: body)
        case .failure(let code): client?.urlProtocol(self, didFailWithError: URLError(code))
        case .held: break
        }
    }
    override func stopLoading() { stopped = true }
    @objc private func deliverLate() {
        guard !stopped else { return }
        deliver(status: 200, type: "application/octet-stream", body: Data(repeating: 0xA, count: 4))
    }
    private func deliver(status: Int, type: String, body: Data) {
        let response = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: "HTTP/1.1",
            headerFields: ["Content-Type": type, "Content-Length": String(body.count)])!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: body)
        client?.urlProtocolDidFinishLoading(self)
    }
}

/// The packet transport one URLSession shares between assets, through the
/// production PacketAudioAsset with only the network replaced.
final class PacketAudioTransportTests: XCTestCase {
    private func makeTransport() -> PacketAudioTransport {
        let configuration = PacketAudioTransport.configuration()
        configuration.protocolClasses = [PacketStubProtocol.self]
        return PacketAudioTransport(configuration: configuration)
    }
    private func asset(_ book: String, _ transport: PacketAudioTransport) -> PacketAudioAsset {
        PacketAudioAsset(source: URL(string: "https://server.test/api/books/\(book)/tracks/t/packet-stream?token=secret")!,
                         transport: transport, onFailure: {})
    }
    private static func query(_ url: URL, _ name: String) -> String? {
        URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == name }?.value
    }
    private static func window(_ request: URLRequest, fill: UInt8) -> PacketStubProtocol.Reply {
        let count = Int(query(request.url!, "count") ?? "0") ?? 0
        return .body(status: 200, type: "application/octet-stream", Data(repeating: fill, count: count))
    }
    private func waitFor(_ name: String, timeout: TimeInterval = 5, _ predicate: @escaping () -> Bool) {
        let check = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in predicate() }, object: nil)
        check.expectationDescription = name
        wait(for: [check], timeout: timeout)
    }
    /// Fetches one window through `asset` and waits for its result on the asset's queue.
    private func window(_ asset: PacketAudioAsset, count: Int = 4) -> Result<Data, Error>? {
        let done = expectation(description: "window delivered")
        var delivered: Result<Data, Error>?
        asset.queue.sync {
            _ = asset.fetch("range", offset: 0, count: count) { result in
                dispatchPrecondition(condition: .onQueue(asset.queue))
                delivered = result
                done.fulfill()
            }
        }
        wait(for: [done], timeout: 10)
        return delivered
    }

    func testAssetsShareOneSessionAndCancelOnlyTheirOwnWindows() throws {
        let transport = makeTransport()
        PacketStubProtocol.serve { request in
            request.url!.path.contains("/books/a/") ? .held : Self.window(request, fill: 0xB)
        }
        let a = asset("a", transport)
        let b = asset("b", transport)
        var aDelivered = false
        a.queue.sync { _ = a.fetch("range", offset: 0, count: 4) { _ in aDelivered = true } }
        waitFor("first asset's window is in flight") { PacketStubProtocol.heldCount == 1 }
        XCTAssertEqual(try window(b)?.get(), Data(repeating: 0xB, count: 4))

        a.cancel()
        XCTAssertEqual(transport.activeTransferCount, 0, "cancel takes effect before the asset's queue runs")
        PacketStubProtocol.releaseHeld()
        XCTAssertEqual(try window(b)?.get(), Data(repeating: 0xB, count: 4), "the shared session outlives a cancelled asset")
        a.queue.sync {}
        XCTAssertFalse(aDelivered, "a cancelled asset receives nothing")
    }

    func testLateReplyForADeallocatedAssetIsDropped() throws {
        let transport = makeTransport()
        PacketStubProtocol.serve { request in
            request.url!.path.contains("/books/gone/") ? .held : Self.window(request, fill: 0xC)
        }
        var lateDelivery = false
        weak var released: PacketAudioAsset?
        autoreleasepool {
            let gone = asset("gone", transport)
            released = gone
            gone.queue.sync { _ = gone.fetch("range", offset: 0, count: 4) { _ in lateDelivery = true } }
            // Released only once the window is at the server. Its deinit cancels the
            // window, and a cancel that beats URLSession's start of the task means the
            // request is never sent, so there is no late reply to drop.
            withExtendedLifetime(gone) {
                waitFor("held window arrived at the server") { PacketStubProtocol.heldCount == 1 }
            }
        }
        waitFor("asset deallocated") { released == nil }
        XCTAssertEqual(transport.activeTransferCount, 0)
        PacketStubProtocol.releaseHeld()
        let survivor = asset("kept", transport)
        XCTAssertEqual(try window(survivor)?.get(), Data(repeating: 0xC, count: 4))
        XCTAssertFalse(lateDelivery)
    }

    func testWindowRetriesOnceForTransientFailuresOnly() throws {
        let transport = makeTransport()
        let a = asset("retry", transport)
        func run(_ replies: [PacketStubProtocol.Reply]) -> (Result<Data, Error>?, Int) {
            var remaining = replies
            PacketStubProtocol.serve { request in
                remaining.isEmpty ? Self.window(request, fill: 0xD) : remaining.removeFirst()
            }
            let result = window(a)
            return (result, PacketStubProtocol.requests.count)
        }
        let short = PacketStubProtocol.Reply.body(status: 200, type: "application/octet-stream", Data([1, 2]))

        for transient in [URLError.Code.timedOut, .networkConnectionLost] {
            let (recovered, attempts) = run([.failure(transient)])
            XCTAssertEqual(try recovered?.get(), Data(repeating: 0xD, count: 4))
            XCTAssertEqual(attempts, 2, "\(transient) is retried once")
            let (failed, twice) = run([.failure(transient), .failure(transient)])
            XCTAssertThrowsError(try failed?.get()) { XCTAssertEqual(($0 as? URLError)?.code, transient) }
            XCTAssertEqual(twice, 2, "\(transient) is not retried a second time")
        }
        let (refilled, shortAttempts) = run([short])
        XCTAssertEqual(try refilled?.get(), Data(repeating: 0xD, count: 4))
        XCTAssertEqual(shortAttempts, 2)
        let (truncated, truncatedAttempts) = run([short, short])
        XCTAssertThrowsError(try truncated?.get())
        XCTAssertEqual(truncatedAttempts, 2)

        for refusal in [PacketStubProtocol.Reply.body(status: 409, type: "text/plain", Data()), .failure(.notConnectedToInternet)] {
            let (refused, attempts) = run([refusal])
            XCTAssertThrowsError(try refused?.get())
            XCTAssertEqual(attempts, 1, "a refused or unreachable window falls back without a retry")
        }

        // The bootstrap is not retried, so an endpoint that stops answering still
        // falls back as soon as it did before.
        PacketStubProtocol.serve { _ in .failure(.timedOut) }
        let done = expectation(description: "bootstrap failed")
        a.queue.sync { _ = a.fetch("bootstrap") { _ in done.fulfill() } }
        wait(for: [done], timeout: 10)
        XCTAssertEqual(PacketStubProtocol.requests.count, 1)

        // Cancelling while the retry is in flight delivers nothing.
        var cancelledDelivery = false
        var calls = 0
        PacketStubProtocol.serve { _ in calls += 1; return calls == 1 ? .failure(.networkConnectionLost) : .held }
        var transfer: PacketAudioTransport.Transfer?
        a.queue.sync { transfer = a.fetch("range", offset: 0, count: 4) { _ in cancelledDelivery = true } }
        waitFor("retry is in flight") { PacketStubProtocol.heldCount == 1 }
        transport.cancel(try XCTUnwrap(transfer))
        XCTAssertEqual(transport.activeTransferCount, 0)
        PacketStubProtocol.releaseHeld()
        PacketStubProtocol.serve { Self.window($0, fill: 0xE) }
        XCTAssertNoThrow(try window(asset("after", transport))?.get())
        a.queue.sync {}
        XCTAssertFalse(cancelledDelivery)
    }

    /// How far ahead of the playhead the asset downloads when the network is
    /// instant. AVPlayer asks for the whole file and keeps every window, so
    /// without pacing the full track arrives in the first seconds; with it,
    /// downloads stay within the budget, playback never waits on the bound, and
    /// seeks either way and a pause still play without failing the asset.
    func testReadAheadStaysWithinItsBudgetOfThePlayhead() throws {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".m4a")
        defer { try? FileManager.default.removeItem(at: file) }
        try autoreleasepool {
            let output = try AVAudioFile(forWriting: file, settings: [
                AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 44100,
                AVNumberOfChannelsKey: 1, AVEncoderBitRateKey: 64000,
            ], commonFormat: .pcmFormatFloat32, interleaved: false)
            let second = try XCTUnwrap(AVAudioPCMBuffer(pcmFormat: output.processingFormat, frameCapacity: 44100))
            second.frameLength = 44100
            var seed: UInt32 = 1
            for frame in 0..<44100 {
                seed = seed &* 1_664_525 &+ 1_013_904_223
                second.floatChannelData![0][frame] = Float(Int32(bitPattern: seed)) / Float(Int32.max) * 0.1
            }
            for _ in 0..<600 { try output.write(from: second) }
        }
        let bytes = try Data(contentsOf: file)
        let bootstrap = try JSONSerialization.data(withJSONObject: [
            "length": bytes.count, "revision": "r1", "data": bytes.prefix(65536).base64EncodedString(),
        ])
        // This encoder writes its index after the audio, and AVPlayer reads it
        // before playing, so the index is allowed for on top of the budget.
        var media = 0..<0
        var box = 0
        while box + 8 <= bytes.count {
            let size = bytes[box..<box + 4].reduce(0) { $0 << 8 | Int($1) }
            if String(decoding: bytes[box + 4..<box + 8], as: UTF8.self) == "mdat" { media = box + 8..<box + size }
            guard size >= 8 else { break }
            box += size
        }
        XCTAssertFalse(media.isEmpty)
        let lock = NSLock()
        var served = 0
        PacketStubProtocol.serve { request in
            let url = request.url!
            if Self.query(url, "op") == "bootstrap" {
                return .body(status: 200, type: "application/json", bootstrap)
            }
            let offset = Int(Self.query(url, "offset") ?? "") ?? 0
            let count = Int(Self.query(url, "count") ?? "") ?? 0
            lock.lock(); served += count; lock.unlock()
            return .body(status: 200, type: "application/octet-stream", bytes.subdata(in: offset..<min(bytes.count, offset + count)))
        }
        var failures = 0
        var afterSeeks = 0
        var openAfterSeeks = 0
        func play(readAhead: Int64, until seconds: [Double], seeking: Bool = false) -> [(playhead: Int, served: Int)] {
            lock.lock(); served = 0; lock.unlock()
            let packet = PacketAudioAsset(source: URL(string: "https://server.test/api/books/b/tracks/t/packet-stream?token=s")!,
                                          transport: makeTransport(), readAheadBytes: readAhead, onFailure: { failures += 1 })
            let item = AVPlayerItem(asset: packet.asset)
            let player = AVPlayer(playerItem: item)
            player.volume = 0
            var waits = 0
            // The production player reports the playhead from its periodic observer.
            let observer = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.25, preferredTimescale: 600), queue: .main) { time in
                let duration = item.duration.seconds
                if duration.isFinite, duration > 0 { packet.observePlayhead(fraction: time.seconds / duration) }
                if time.seconds > 0.5, player.timeControlStatus != .playing { waits += 1 }
            }
            defer { player.removeTimeObserver(observer); player.pause(); packet.cancel() }
            waitFor("item ready", timeout: 30) { item.status == .readyToPlay }
            player.playImmediately(atRate: 1)
            var samples: [(Int, Int)] = []
            for target in seconds {
                waitFor("clock reaches \(target) s", timeout: 30) { player.currentTime().seconds >= target }
                lock.lock(); let total = served; lock.unlock()
                samples.append((media.lowerBound + Int(Double(media.count) * player.currentTime().seconds / item.duration.seconds), total))
            }
            XCTAssertEqual(waits, 0, "playback never waited for data")
            if seeking {
                for target in [300.0, 120.0, 450.0, 60.0, 520.0, 200.0] {
                    player.seek(to: CMTime(seconds: target, preferredTimescale: 600))
                    waitFor("playing on from \(target) s", timeout: 10) { player.currentTime().seconds >= target + 1.5 }
                }
                player.pause()
                RunLoop.main.run(until: Date().addingTimeInterval(1))
                let paused = player.currentTime().seconds
                player.playImmediately(atRate: 1)
                waitFor("resumed after a pause", timeout: 10) { player.currentTime().seconds >= paused + 1.5 }
                lock.lock(); afterSeeks = served; lock.unlock()
                // A held request still counts towards the asset's limit of eight,
                // so requests left behind by seeks must not pile up.
                openAfterSeeks = packet.openRequestCount
            }
            return samples
        }
        let unpaced = play(readAhead: 1 << 40, until: [2])
        let budget = 256 * 1024
        let paced = play(readAhead: Int64(budget), until: [2, 6, 10], seeking: true)
        print("PACKET_READAHEAD file=\(bytes.count) unpaced=\(unpaced) paced(budget=\(budget))=\(paced) afterSeeks=\(afterSeeks) open=\(openAfterSeeks)")
        XCTAssertGreaterThan(unpaced[0].served, bytes.count / 2, "without pacing AVPlayer takes most of the file at once")
        for sample in paced {
            // The trailing index is read once and also counts towards the
            // asset's byte estimate of the playhead; windows overlap by one.
            let index = bytes.count - media.upperBound
            XCTAssertLessThanOrEqual(sample.served, sample.playhead + budget + 2 * index + 4 * 65536, "\(sample)")
        }
        XCTAssertGreaterThan(paced.last!.served, paced.first!.served, "downloads continue as the playhead moves")
        XCTAssertEqual(failures, 0, "pacing never fails the asset over to direct streaming")
        XCTAssertLessThanOrEqual(openAfterSeeks, 2, "AVPlayer cancels the requests seeks leave behind")
        // Each seek target gets at most its own budget, not the rest of the file.
        XCTAssertLessThan(afterSeeks, paced.last!.served + 6 * (budget + 3 * 65536), "served \(afterSeeks) after seeks")
    }
}
