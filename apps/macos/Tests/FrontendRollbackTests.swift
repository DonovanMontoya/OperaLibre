import Foundation
import XCTest
@testable import OperaLibre

// Drives FrontendUpdater's on-disk rollback against a temporary Application Support folder.
// No network: releases are staged by hand and promoted the way install() does after its checks.

private let files = FileManager.default

private func makeWebRoot(at url: URL, version: String) throws {
    try files.createDirectory(at: url, withIntermediateDirectories: true)
    try "<!doctype html><title>\(version)</title>".write(
        to: url.appendingPathComponent("index.html"), atomically: true, encoding: .utf8)
    try version.write(to: url.appendingPathComponent("VERSION.txt"), atomically: true, encoding: .utf8)
}

/// The release key for the package digest every staged release here uses.
private func key(_ version: String) -> String {
    frontendReleaseKey(version: version, sha256: "a1")
}

private func servedVersion(at root: URL) -> String? {
    try? String(contentsOf: root.appendingPathComponent("VERSION.txt"), encoding: .utf8)
}

private extension FrontendUpdater {
    /// What a page that loaded the release being served now reports.
    func confirmLoadedRoot() {
        confirmServingRoot(loadedRelease: servingReleaseKey)
    }

    func rollBackLoadedRoot(timedOut: Bool = false) -> FrontendRollback? {
        rollBackUnconfirmedRoot(timedOut: timedOut, loadedRelease: servingReleaseKey)
    }
}

final class FrontendRollbackTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    /// One cumulative scenario: each step starts from the state the previous one left.
    func testRollbackScenario() throws {
        let scratch = files.temporaryDirectory
            .appendingPathComponent("frontend-rollback-\(UUID().uuidString)", isDirectory: true)
        defer { try? files.removeItem(at: scratch) }
        let bundled = scratch.appendingPathComponent("Bundle/Web", isDirectory: true)
        let managed = scratch.appendingPathComponent("Support/Web", isDirectory: true)
        try makeWebRoot(at: bundled, version: "1.0.0")
        var staged = 0
        func stage(_ version: String) throws -> URL {
            staged += 1
            let url = scratch.appendingPathComponent("staged-\(staged)/web", isDirectory: true)
            try makeWebRoot(at: url, version: version)
            return url
        }
        func launch() -> FrontendUpdater {
            let updater = FrontendUpdater(bundledWebRoot: bundled, managedWebRoot: managed)
            _ = updater.resolveServingRoot()
            return updater
        }

        // A first launch copies the bundle in; it was never installed, so an error there is
        // a startup error as before, not a rollback.
        var updater = launch()
        XCTAssertTrue(updater.isServingManagedRoot)
        XCTAssertNil(updater.rollBackLoadedRoot())

        // 1.1.0 installs and loads, so it becomes the working release.
        try updater.promote(try stage("1.1.0"), version: "1.1.0", sha256: "a1")
        XCTAssertEqual(servedVersion(at: updater.previousWebRoot), "1.0.0", "the replaced root is kept")
        updater.confirmLoadedRoot()
        XCTAssertNil(updater.rollBackLoadedRoot(), "a root that loaded is not undone")

        // 1.2.0 installs but fails before it loads: the previous root comes back, only one
        // previous root is kept, and 1.2.0 is remembered as rejected.
        try updater.promote(try stage("1.2.0"), version: "1.2.0", sha256: "a1")
        XCTAssertEqual(servedVersion(at: updater.previousWebRoot), "1.1.0")
        XCTAssertEqual(updater.currentVersion, "1.2.0")
        XCTAssertEqual(updater.rollBackLoadedRoot()?.root.standardizedFileURL, managed.standardizedFileURL)
        XCTAssertEqual(servedVersion(at: managed), "1.1.0")
        XCTAssertEqual(updater.currentVersion, "1.1.0")
        XCTAssertFalse(files.fileExists(atPath: updater.previousWebRoot.path))
        XCTAssertTrue(updater.isRejected(key("1.2.0")))
        XCTAssertFalse(updater.isRejected(key("1.1.0")))

        // The restored root loads, and the next launch keeps it rather than the bundle.
        updater.confirmLoadedRoot()
        updater = launch()
        XCTAssertTrue(updater.isServingManagedRoot)
        XCTAssertEqual(updater.currentVersion, "1.1.0")
        XCTAssertTrue(updater.isRejected(key("1.2.0")), "the rejection survives a relaunch")

        // A release that never loaded is still unproven after a relaunch (the app quit or
        // crashed first). With no previous root left, the bundle is the fallback, and the
        // launch after that copies the bundle back in.
        try updater.promote(try stage("1.3.0"), version: "1.3.0", sha256: "a1")
        try files.removeItem(at: updater.previousWebRoot)
        updater = launch()
        XCTAssertEqual(updater.currentVersion, "1.3.0")
        XCTAssertEqual(updater.rollBackLoadedRoot()?.root.standardizedFileURL, bundled.standardizedFileURL)
        XCTAssertFalse(updater.isServingManagedRoot)
        XCTAssertEqual(updater.currentVersion, "1.0.0")
        XCTAssertTrue(updater.isRejected(key("1.3.0")))
        XCTAssertTrue(updater.isRejected(key("1.2.0")))
        XCTAssertNil(updater.rollBackLoadedRoot(), "the bundle is the last fallback")
        updater = launch()
        XCTAssertTrue(updater.isServingManagedRoot)
        XCTAssertEqual(servedVersion(at: managed), "1.0.0")

        // A restored previous root that also fails falls back to the bundle in turn.
        try updater.promote(try stage("1.4.0"), version: "1.4.0", sha256: "a1")
        updater.confirmLoadedRoot()
        try updater.promote(try stage("1.5.0"), version: "1.5.0", sha256: "a1")
        XCTAssertEqual(servedVersion(at: try XCTUnwrap(updater.rollBackLoadedRoot()).root), "1.4.0")
        XCTAssertEqual(updater.rollBackLoadedRoot()?.root.standardizedFileURL, bundled.standardizedFileURL)

        // A rebuilt bundle is authoritative: it drops the kept root so an older release
        // cannot come back over it.
        updater = launch()
        try updater.promote(try stage("1.6.0"), version: "1.6.0", sha256: "a1")
        XCTAssertTrue(files.fileExists(atPath: updater.previousWebRoot.path))
        try makeWebRoot(at: bundled, version: "2.0.0")
        updater = launch()
        XCTAssertEqual(servedVersion(at: managed), "2.0.0")
        XCTAssertFalse(files.fileExists(atPath: updater.previousWebRoot.path))
        XCTAssertNil(updater.rollBackLoadedRoot())

        let support = managed.deletingLastPathComponent()
        func setWritable(_ url: URL, _ writable: Bool) throws {
            try files.setAttributes(
                [.posixPermissions: writable ? 0o755 : 0o555], ofItemAtPath: url.path)
        }
        // What a rollback records before it swaps anything.
        func reject(_ version: String) throws {
            let url = support.appendingPathComponent(".rejected-frontend-releases")
            let existing = (try? String(contentsOf: url, encoding: .utf8)) ?? ""
            try (existing + key(version) + "\n").write(to: url, atomically: true, encoding: .utf8)
        }

        // An install whose root cannot be marked unproven does not go live.
        let unmarkable = try stage("2.1.0")
        try setWritable(unmarkable, false)
        do {
            try updater.promote(unmarkable, version: "2.1.0", sha256: "a1")
            XCTFail("an install without its mark must fail")
        } catch {}
        try setWritable(unmarkable, true)
        XCTAssertEqual(servedVersion(at: managed), "2.0.0")
        XCTAssertEqual(updater.currentVersion, "2.0.0")
        XCTAssertFalse(files.fileExists(atPath: updater.previousWebRoot.path))

        // A kept root that cannot be marked unproven is not restored; the bundle is used.
        try updater.promote(try stage("2.2.0"), version: "2.2.0", sha256: "a1")
        updater.confirmLoadedRoot()
        try updater.promote(try stage("2.3.0"), version: "2.3.0", sha256: "a1")
        try setWritable(updater.previousWebRoot, false)
        XCTAssertEqual(updater.rollBackLoadedRoot()?.root.standardizedFileURL, bundled.standardizedFileURL)
        try setWritable(updater.previousWebRoot, true)
        XCTAssertFalse(files.fileExists(atPath: managed.path), "the failed root is moved aside")
        updater = launch()
        XCTAssertEqual(servedVersion(at: managed), "2.0.0")

        // A rollback cut short after recording the rejection is finished at the next launch,
        // and the restored root is still unproven.
        try updater.promote(try stage("2.4.0"), version: "2.4.0", sha256: "a1")
        updater.confirmLoadedRoot()
        try updater.promote(try stage("2.5.0"), version: "2.5.0", sha256: "a1")
        try reject("2.5.0")
        updater = launch()
        XCTAssertTrue(updater.isServingManagedRoot)
        XCTAssertEqual(servedVersion(at: managed), "2.4.0")
        XCTAssertFalse(files.fileExists(atPath: updater.previousWebRoot.path))
        XCTAssertEqual(updater.rollBackLoadedRoot()?.root.standardizedFileURL, bundled.standardizedFileURL)
        updater = launch()

        // When the failed root cannot be moved (or the rejection saved), this session serves
        // the bundle and the failed root keeps its mark, so its next failure rolls it back.
        try updater.promote(try stage("2.6.0"), version: "2.6.0", sha256: "a1")
        updater.confirmLoadedRoot()
        try updater.promote(try stage("2.7.0"), version: "2.7.0", sha256: "a1")
        try setWritable(support, false)
        XCTAssertEqual(updater.rollBackLoadedRoot()?.root.standardizedFileURL, bundled.standardizedFileURL)
        try setWritable(support, true)
        XCTAssertFalse(updater.isRejected(key("2.7.0")))
        XCTAssertEqual(servedVersion(at: managed), "2.7.0")
        updater = launch()
        XCTAssertEqual(updater.currentVersion, "2.7.0")
        XCTAssertEqual(servedVersion(at: try XCTUnwrap(updater.rollBackLoadedRoot()).root), "2.6.0")
        XCTAssertTrue(updater.isRejected(key("2.7.0")))

        // The same failure after the rejection was saved is finished at the next launch.
        try updater.promote(try stage("2.8.0"), version: "2.8.0", sha256: "a1")
        try reject("2.8.0")
        try setWritable(support, false)
        XCTAssertEqual(updater.rollBackLoadedRoot()?.root.standardizedFileURL, bundled.standardizedFileURL)
        try setWritable(support, true)
        updater = launch()
        XCTAssertTrue(updater.isServingManagedRoot)
        XCTAssertEqual(servedVersion(at: managed), "2.6.0")
        updater.confirmLoadedRoot()

        // A script that cannot load rejects the release at once.
        try updater.promote(try stage("2.9.0"), version: "2.9.0", sha256: "a1")
        XCTAssertEqual(updater.rollBackLoadedRoot()?.rejected, true)
        XCTAssertTrue(updater.isRejected(key("2.9.0")))
        XCTAssertEqual(servedVersion(at: managed), "2.6.0")
        updater.confirmLoadedRoot()

        // A page that is still blank at the timeout may only be a busy Mac: the release is
        // rolled back but not rejected, and another try in the same launch does not count.
        for _ in 0..<2 {
            try updater.promote(try stage("3.0.0"), version: "3.0.0", sha256: "a1")
            let rollback = updater.rollBackLoadedRoot(timedOut: true)
            XCTAssertEqual(rollback?.rejected, false)
            XCTAssertEqual(servedVersion(at: try XCTUnwrap(rollback).root), "2.6.0")
            XCTAssertFalse(updater.isRejected(key("3.0.0")))
            updater.confirmLoadedRoot()
        }

        // Timing out again on a later launch rejects it, so it is tried at most twice.
        updater = launch()
        try updater.promote(try stage("3.0.0"), version: "3.0.0", sha256: "a1")
        XCTAssertEqual(updater.rollBackLoadedRoot(timedOut: true)?.rejected, true)
        XCTAssertTrue(updater.isRejected(key("3.0.0")))
        XCTAssertEqual(servedVersion(at: managed), "2.6.0")
        updater.confirmLoadedRoot()

        // A fixed package republished under a rejected version is a different release: it is
        // not held back, and a launch does not finish a rollback it never had.
        XCTAssertFalse(updater.isRejected(frontendReleaseKey(version: "3.0.0", sha256: "B2")))
        try updater.promote(try stage("3.0.0"), version: "3.0.0", sha256: "B2")
        updater = launch()
        XCTAssertTrue(updater.isServingManagedRoot)
        XCTAssertEqual(servedVersion(at: managed), "3.0.0")
        XCTAssertEqual(updater.rollBackLoadedRoot(timedOut: true)?.rejected, false)

        // An update installed while the first page is still starting belongs to the reload,
        // not to that page: the page neither confirms it nor rolls it back.
        updater = launch()
        updater.confirmLoadedRoot()
        let provenPage = updater.servingReleaseKey
        XCTAssertNil(provenPage)
        try updater.promote(try stage("3.1.0"), version: "3.1.0", sha256: "a1")
        updater.confirmServingRoot(loadedRelease: provenPage)
        XCTAssertEqual(updater.servingReleaseKey, key("3.1.0"), "the old page does not confirm it")
        XCTAssertNil(updater.rollBackUnconfirmedRoot(loadedRelease: provenPage))
        XCTAssertNil(updater.rollBackUnconfirmedRoot(timedOut: true, loadedRelease: provenPage))
        XCTAssertEqual(servedVersion(at: managed), "3.1.0")
        XCTAssertFalse(updater.isRejected(key("3.1.0")))
        // The reload that loads it can still roll it back, which is what the marker is for.
        XCTAssertEqual(updater.rollBackLoadedRoot()?.rejected, true)
        XCTAssertTrue(updater.isRejected(key("3.1.0")))
        XCTAssertEqual(servedVersion(at: managed), "2.6.0")

        // The same holds when the page itself was serving a release that had not started yet.
        let unprovenPage = updater.servingReleaseKey
        XCTAssertEqual(unprovenPage, "2.6.0", "the restored root is unproven")
        try updater.promote(try stage("3.2.0"), version: "3.2.0", sha256: "a1")
        updater.confirmServingRoot(loadedRelease: unprovenPage)
        XCTAssertEqual(updater.servingReleaseKey, key("3.2.0"))
        XCTAssertNil(updater.rollBackUnconfirmedRoot(loadedRelease: unprovenPage))
        // The page that loaded 3.2.0 confirms it, and it then stays.
        updater.confirmServingRoot(loadedRelease: key("3.2.0"))
        XCTAssertNil(updater.servingReleaseKey)
        XCTAssertNil(updater.rollBackLoadedRoot())
        XCTAssertEqual(servedVersion(at: managed), "3.2.0")

    }
}
