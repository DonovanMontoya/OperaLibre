import AVFoundation
import Capacitor
import MediaPlayer
import UIKit
import XCTest

/// Writes a silent 8 kHz, 16-bit mono PCM WAV file that AVPlayer loads for real.
func writeSilentWAV(to url: URL, seconds: Int) throws {
    let dataBytes = UInt32(seconds * 16_000)
    var wav = Data()
    func u16(_ value: UInt16) { withUnsafeBytes(of: value.littleEndian) { wav.append(contentsOf: $0) } }
    func u32(_ value: UInt32) { withUnsafeBytes(of: value.littleEndian) { wav.append(contentsOf: $0) } }
    wav.append(Data("RIFF".utf8)); u32(36 + dataBytes); wav.append(Data("WAVEfmt ".utf8)); u32(16)
    u16(1); u16(1); u32(8000); u32(16000); u16(2); u16(16)
    wav.append(Data("data".utf8)); u32(dataBytes); wav.append(Data(repeating: 0, count: Int(dataBytes)))
    try wav.write(to: url)
}

/// Makes this process's first lock screen update and waits for it. For that first
/// update, MediaPlayer asks SpringBoard whether the process is a system app, and
/// every `nowPlayingInfo` read on the main thread waits behind the answer. A launched
/// app pays this at launch; a hostless test process pays it at its first update, and
/// on CI's iOS 18.5 simulator a test's read stayed blocked there past its 120 s
/// allowance. Call it from a class `setUp`, which is not charged to a test's allowance.
func finishFirstNowPlayingUpdate() {
    let center = MPNowPlayingInfoCenter.default()
    center.nowPlayingInfo = [MPMediaItemPropertyTitle: "Warm-up"]
    _ = center.nowPlayingInfo
    center.nowPlayingInfo = nil
}

extension XCTestCase {
    /// Polls `predicate` on the main run loop every 10 ms until it holds.
    /// Each poll lets queued main-queue work run first, which some tests rely on;
    /// `returnIfAlreadyTrue` skips that turn when the condition already holds.
    @MainActor
    func until(_ name: String, timeout: TimeInterval = 10, returnIfAlreadyTrue: Bool = false,
               _ predicate: @escaping () -> Bool) {
        if returnIfAlreadyTrue && predicate() { return }
        let done = expectation(description: name)
        let timer = Timer.scheduledTimer(withTimeInterval: 0.01, repeats: true) { timer in
            MainActor.assumeIsolated {
                if predicate() { timer.invalidate(); done.fulfill() }
            }
        }
        defer { timer.invalidate() }
        wait(for: [done], timeout: timeout)
    }

    /// Calls a Capacitor plugin method and waits for it to resolve; a rejection fails the test.
    func call(_ method: (CAPPluginCall) -> Void, name: String, options: [String: Any] = [:]) {
        let done = expectation(description: name)
        let call = CAPPluginCall(callbackId: "test", methodName: name, options: options,
            success: { _, _ in done.fulfill() }, error: { error in
                XCTFail("\(name): \(String(describing: error))")
                done.fulfill()
            })!
        method(call)
        wait(for: [done], timeout: 10)
    }

    /// A NativeAudioPlugin with a paused 10-second track loaded from `directory`.
    @MainActor
    func loadNowPlayingFixture(in directory: URL) throws -> NativeAudioPlugin {
        let plugin = NativeAudioPlugin()
        let audio = directory.appendingPathComponent("fixture.wav")
        try writeSilentWAV(to: audio, seconds: 10)
        call(plugin.load, name: "load", options: ["url": audio.absoluteString, "positionSeconds": 0.0, "autoplay": false,
            "recoveryScopeKey": "now-playing-fixture", "recoveryTrackId": "fixture"])
        return plugin
    }

    /// Writes a square PNG cover; `scale` nil keeps the renderer's default format.
    func writeCover(in directory: URL, name: String, size: CGFloat, color: UIColor, scale: CGFloat?) throws -> URL {
        let format = UIGraphicsImageRendererFormat.default()
        if let scale { format.scale = scale }
        let image = UIGraphicsImageRenderer(size: CGSize(width: size, height: size), format: format).image { context in
            color.setFill(); context.fill(CGRect(x: 0, y: 0, width: size, height: size))
        }
        let url = directory.appendingPathComponent(name)
        try XCTUnwrap(image.pngData()).write(to: url)
        return url
    }

    /// Waits until the lock screen shows `title` with artwork, optionally of a given width.
    @MainActor
    func waitForArtwork(title: String, expectedWidth: CGFloat? = nil) {
        func ready() -> Bool {
            let info = MPNowPlayingInfoCenter.default().nowPlayingInfo
            let artwork = info?[MPMediaItemPropertyArtwork] as? MPMediaItemArtwork
            return info?[MPMediaItemPropertyTitle] as? String == title && artwork != nil
                && (expectedWidth == nil || artwork?.bounds.width == expectedWidth)
        }
        if ready() { return }
        let done = expectation(description: "artwork available")
        // Predicate expectations poll once per second, which would swamp the chapter
        // benchmark; a 5 ms poll keeps the timing floor small and documented.
        let timer = Timer.scheduledTimer(withTimeInterval: 0.005, repeats: true) { timer in
            MainActor.assumeIsolated {
                if ready() { timer.invalidate(); done.fulfill() }
            }
        }
        defer { timer.invalidate() }
        wait(for: [done], timeout: 10)
    }
}

/// Records the events AudiobookPlayer emits to the web layer.
final class PlayerEventObserver: AudiobookPlayerObserver {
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

/// Notes when AudiobookPlayer saves a checkpoint while the player's clock is stopped.
final class StoppedClockCheckpointMonitor: AudiobookPlayerMonitor {
    let player: AVPlayer
    var savedWhileStopped = false
    init(player: AVPlayer) { self.player = player }
    func audiobookPlayer(_ engine: AudiobookPlayer, didPersist checkpoint: NativeAudioCheckpoint) {
        if let timebase = player.currentItem?.timebase, CMTimebaseGetRate(timebase) == 0 {
            savedWhileStopped = true
        }
    }
}

/// An AVQueuePlayer whose seeks a test can hold, cancel or interrupt.
final class SeekControlledQueuePlayer: AVQueuePlayer {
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
