import XCTest
import AVFoundation
import Capacitor
import MediaPlayer
import UIKit

/// Compiled alongside the actual plugin sources in an isolated simulator test bundle.
/// These tests never install over the user's OperaLibre app or touch its sandbox.
final class PerformanceTests: XCTestCase {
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

    private func call(_ method: (CAPPluginCall) -> Void, name: String, options: [String: Any] = [:]) {
        let done = expectation(description: name)
        let call = CAPPluginCall(callbackId: "performance", methodName: name, options: options,
            success: { _, _ in done.fulfill() }, error: { error in
                XCTFail("\(name): \(String(describing: error))")
                done.fulfill()
            })!
        method(call)
        wait(for: [done], timeout: 10)
    }

    @MainActor
    private func waitForArtwork(title: String, expectedWidth: CGFloat? = nil) {
        func ready() -> Bool {
            let info = MPNowPlayingInfoCenter.default().nowPlayingInfo
            let artwork = info?[MPMediaItemPropertyArtwork] as? MPMediaItemArtwork
            return info?[MPMediaItemPropertyTitle] as? String == title && artwork != nil
                && (expectedWidth == nil || artwork?.bounds.width == expectedWidth)
        }
        if ready() { return }
        let done = expectation(description: "artwork available")
        // Predicate expectations poll once per second, swamping this measurement.
        // A 5 ms readiness poll includes completion with a documented timing floor.
        let timer = Timer.scheduledTimer(withTimeInterval: 0.005, repeats: true) { timer in
            MainActor.assumeIsolated {
                if ready() { timer.invalidate(); done.fulfill() }
            }
        }
        defer { timer.invalidate() }
        wait(for: [done], timeout: 10)
    }

    @MainActor
    func testChapterMetadataAndArtworkPerformance() throws {
        let plugin = NativeAudioPlugin()
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let audio = directory.appendingPathComponent("fixture.wav")
        // Valid 10-second mono PCM. AVPlayer, not a fake clock, loads it.
        var wav = Data()
        func u16(_ value: UInt16) { var v = value.littleEndian; withUnsafeBytes(of: &v) { wav.append(contentsOf: $0) } }
        func u32(_ value: UInt32) { var v = value.littleEndian; withUnsafeBytes(of: &v) { wav.append(contentsOf: $0) } }
        wav.append(Data("RIFF".utf8)); u32(160_036); wav.append(Data("WAVEfmt ".utf8)); u32(16)
        u16(1); u16(1); u32(8000); u32(16000); u16(2); u16(16)
        wav.append(Data("data".utf8)); u32(160_000); wav.append(Data(repeating: 0, count: 160_000))
        try wav.write(to: audio)
        let cover = directory.appendingPathComponent("cover.png")
        let image = UIGraphicsImageRenderer(size: CGSize(width: 1024, height: 1024)).image { context in
            UIColor.blue.setFill(); context.fill(CGRect(x: 0, y: 0, width: 1024, height: 1024))
        }
        try XCTUnwrap(image.pngData()).write(to: cover)
        call(plugin.load, name: "load", options: ["url": audio.absoluteString, "positionSeconds": 0.0, "autoplay": false,
            "recoveryScopeKey": "performance", "recoveryTrackId": "fixture"])
        defer { call(plugin.stop, name: "stop") }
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
        // Reusing a cover across chapter updates must not hide a changed source.
        let replacement = directory.appendingPathComponent("replacement.png")
        let format = UIGraphicsImageRendererFormat(); format.scale = 1
        let newImage = UIGraphicsImageRenderer(size: CGSize(width: 128, height: 128), format: format).image { context in
            UIColor.red.setFill(); context.fill(CGRect(x: 0, y: 0, width: 128, height: 128))
        }
        try XCTUnwrap(newImage.pngData()).write(to: replacement)
        var changed = options
        changed["title"] = "Changed cover"; changed["artworkUrl"] = replacement.absoluteString
        call(plugin.setNowPlaying, name: "setNowPlaying", options: changed)
        waitForArtwork(title: "Changed cover", expectedWidth: 128)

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
        let observer = StartupStateObserver()
        engine.observer = observer
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".wav")
        var wav = Data()
        func u16(_ value: UInt16) { var v = value.littleEndian; withUnsafeBytes(of: &v) { wav.append(contentsOf: $0) } }
        func u32(_ value: UInt32) { var v = value.littleEndian; withUnsafeBytes(of: &v) { wav.append(contentsOf: $0) } }
        wav.append(Data("RIFF".utf8)); u32(160_036); wav.append(Data("WAVEfmt ".utf8)); u32(16)
        u16(1); u16(1); u32(8000); u32(16000); u16(2); u16(16)
        wav.append(Data("data".utf8)); u32(160_000); wav.append(Data(repeating: 0, count: 160_000))
        try wav.write(to: url)
        defer {
            engine.stopOnMainThread(releaseSession: true)
            try? FileManager.default.removeItem(at: url)
            try? FileManager.default.removeItem(at: checkpointDirectory)
        }

        func until(_ name: String, _ predicate: @escaping () -> Bool) {
            let done = expectation(description: name)
            let timer = Timer.scheduledTimer(withTimeInterval: 0.01, repeats: true) { timer in
                MainActor.assumeIsolated {
                    if predicate() { timer.invalidate(); done.fulfill() }
                }
            }
            defer { timer.invalidate() }
            wait(for: [done], timeout: 10)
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
        let observer = StartupStateObserver()
        engine.observer = observer
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".wav")
        var wav = Data()
        func u16(_ value: UInt16) { var v = value.littleEndian; withUnsafeBytes(of: &v) { wav.append(contentsOf: $0) } }
        func u32(_ value: UInt32) { var v = value.littleEndian; withUnsafeBytes(of: &v) { wav.append(contentsOf: $0) } }
        wav.append(Data("RIFF".utf8)); u32(160_036); wav.append(Data("WAVEfmt ".utf8)); u32(16)
        u16(1); u16(1); u32(8000); u32(16000); u16(2); u16(16)
        wav.append(Data("data".utf8)); u32(160_000); wav.append(Data(repeating: 0, count: 160_000))
        try wav.write(to: url)
        defer { engine.stop(releaseSession: true); try? FileManager.default.removeItem(at: url) }

        func until(_ name: String, _ predicate: @escaping () -> Bool) {
            let done = expectation(description: name)
            let timer = Timer.scheduledTimer(withTimeInterval: 0.01, repeats: true) { timer in
                MainActor.assumeIsolated {
                    if predicate() { timer.invalidate(); done.fulfill() }
                }
            }
            defer { timer.invalidate() }
            wait(for: [done], timeout: 10)
        }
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
        engine.pause()
        until("next item paused") { !engine.status.isPlaying }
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
        let observer = StartupStateObserver()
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
        let observer = StartupStateObserver()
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
        let checkpoint = try XCTUnwrap(engine.recoveryState(forScope: "midstream-failure"))
        XCTAssertEqual(checkpoint.bookPositionSeconds, 10 + position, accuracy: 0.1)
    }

    @MainActor
    func testInitialItemRetryKeepsItsPositionAfterQueueAdvances() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".wav")
        var wav = Data()
        func u16(_ value: UInt16) { var v = value.littleEndian; withUnsafeBytes(of: &v) { wav.append(contentsOf: $0) } }
        func u32(_ value: UInt32) { var v = value.littleEndian; withUnsafeBytes(of: &v) { wav.append(contentsOf: $0) } }
        wav.append(Data("RIFF".utf8)); u32(160_036); wav.append(Data("WAVEfmt ".utf8)); u32(16)
        u16(1); u16(1); u32(8000); u32(16000); u16(2); u16(16)
        wav.append(Data("data".utf8)); u32(160_000); wav.append(Data(repeating: 0, count: 160_000))
        try wav.write(to: url)
        let nextURL = url.deletingPathExtension().appendingPathExtension("next.wav")
        var next = wav
        next.append(Data(repeating: 0, count: 160_000))
        func bytes(_ value: UInt32) -> [UInt8] { withUnsafeBytes(of: value.littleEndian) { Array($0) } }
        next.replaceSubrange(4..<8, with: bytes(320_036))
        next.replaceSubrange(40..<44, with: bytes(320_000))
        try next.write(to: nextURL)
        defer {
            try? FileManager.default.removeItem(at: url)
            try? FileManager.default.removeItem(at: nextURL)
        }

        func until(_ name: String, _ predicate: @escaping () -> Bool) {
            if predicate() { return }
            let done = expectation(description: name)
            let timer = Timer.scheduledTimer(withTimeInterval: 0.01, repeats: true) { timer in
                MainActor.assumeIsolated {
                    if predicate() { timer.invalidate(); done.fulfill() }
                }
            }
            defer { timer.invalidate() }
            wait(for: [done], timeout: 10)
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
        let observer = StartupStateObserver()
        engine.observer = observer
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".wav")
        var wav = Data()
        func u16(_ value: UInt16) { var v = value.littleEndian; withUnsafeBytes(of: &v) { wav.append(contentsOf: $0) } }
        func u32(_ value: UInt32) { var v = value.littleEndian; withUnsafeBytes(of: &v) { wav.append(contentsOf: $0) } }
        wav.append(Data("RIFF".utf8)); u32(160_036); wav.append(Data("WAVEfmt ".utf8)); u32(16)
        u16(1); u16(1); u32(8000); u32(16000); u16(2); u16(16)
        wav.append(Data("data".utf8)); u32(160_000); wav.append(Data(repeating: 0, count: 160_000))
        try wav.write(to: url)
        defer { engine.stop(releaseSession: true); try? FileManager.default.removeItem(at: url) }

        func until(_ name: String, _ predicate: @escaping () -> Bool) {
            let done = expectation(description: name)
            let timer = Timer.scheduledTimer(withTimeInterval: 0.01, repeats: true) { timer in
                MainActor.assumeIsolated {
                    if predicate() { timer.invalidate(); done.fulfill() }
                }
            }
            defer { timer.invalidate() }
            wait(for: [done], timeout: 10)
        }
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
        let observer = StartupStateObserver()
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

    private func carTestAudio() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".wav")
        var wav = Data()
        func u16(_ value: UInt16) { var v = value.littleEndian; withUnsafeBytes(of: &v) { wav.append(contentsOf: $0) } }
        func u32(_ value: UInt32) { var v = value.littleEndian; withUnsafeBytes(of: &v) { wav.append(contentsOf: $0) } }
        wav.append(Data("RIFF".utf8)); u32(96_036); wav.append(Data("WAVEfmt ".utf8)); u32(16)
        u16(1); u16(1); u32(8000); u32(16000); u16(2); u16(16)
        wav.append(Data("data".utf8)); u32(96_000); wav.append(Data(repeating: 0, count: 96_000))
        try wav.write(to: url)
        return url
    }

    @MainActor
    private func until(_ name: String, _ predicate: @escaping () -> Bool) {
        let done = expectation(description: name)
        let timer = Timer.scheduledTimer(withTimeInterval: 0.01, repeats: true) { timer in
            MainActor.assumeIsolated {
                if predicate() { timer.invalidate(); done.fulfill() }
            }
        }
        defer { timer.invalidate() }
        wait(for: [done], timeout: 15)
    }

    @MainActor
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

    @MainActor
    func testCarGapStopSavesTheRetriedEndOfTrack() throws {
        try exerciseCarGapStop(retrySucceeds: true)
    }

    @MainActor
    func testCarGapStopKeepsTheLastSavedPositionWhenEveryWriteFails() throws {
        try exerciseCarGapStop(retrySucceeds: false)
    }

    /// CarPlay reaches the end of the last playable track before a missing
    /// one while the checkpoint folder refuses writes. The session handed to
    /// the app must hold the newest position on disk, never a reset or a
    /// finished book.
    @MainActor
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

private final class StartupStateObserver: AudiobookPlayerObserver {
    var ready = false
    var positionReady = false
    var intentionalSeekCount = 0
    var errors: [String] = []
    func audiobookPlayer(_ player: AudiobookPlayer, didEmit event: String, data: [String: Any]) {
        if event == "error" { errors.append(data["message"] as? String ?? "") }
        if event == "state" {
            ready = data["readyToPlay"] as? Bool ?? false
            positionReady = data["positionReady"] as? Bool ?? false
        }
        if event == "intentionalSeek" { intentionalSeekCount += 1 }
    }
}

private final class SeekControlledQueuePlayer: AVQueuePlayer {
    var holdNextSeek = false
    var reportedTime: CMTime?
    override func currentTime() -> CMTime { reportedTime ?? super.currentTime() }
    var cancelNextSeekByAdvancing = false
    var heldSeek: (() -> Void)?
    var cancelledSeekCount = 0
    /// Interrupt this many seeks in place, as AVFoundation may without a newer seek.
    var interruptSeeksInPlace = 0

    override func seek(to time: CMTime, toleranceBefore: CMTime, toleranceAfter: CMTime,
                       completionHandler: @escaping (Bool) -> Void) {
        if holdNextSeek {
            holdNextSeek = false
            heldSeek = { [weak self] in
                self?.seek(to: time, toleranceBefore: toleranceBefore, toleranceAfter: toleranceAfter,
                           completionHandler: completionHandler)
            }
        } else if interruptSeeksInPlace > 0 {
            interruptSeeksInPlace -= 1
            cancelledSeekCount += 1
            DispatchQueue.main.async { completionHandler(false) }
        } else if cancelNextSeekByAdvancing {
            cancelNextSeekByAdvancing = false
            advanceToNextItem()
            cancelledSeekCount += 1
            completionHandler(false)
        } else {
            super.seek(to: time, toleranceBefore: toleranceBefore, toleranceAfter: toleranceAfter,
                       completionHandler: completionHandler)
        }
    }

    func releaseHeldSeek() {
        let seek = heldSeek
        heldSeek = nil
        seek?()
    }
}
