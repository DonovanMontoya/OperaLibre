import Foundation
import XCTest
@testable import OperaLibre

// Checks the manifest fixture script/release_signing.test.mjs writes from test-only keys, so
// the Node signer and this verifier must agree byte for byte.

/// A response body of `count` bytes that records how many of them were actually read.
private final class CountedBytes: AsyncSequence, AsyncIteratorProtocol {
    typealias Element = UInt8
    let count: Int
    private(set) var read = 0

    init(count: Int) {
        self.count = count
    }

    func makeAsyncIterator() -> CountedBytes { self }

    func next() async -> UInt8? {
        guard read < count else { return nil }
        read += 1
        return 0x20
    }
}

final class ReleaseSignatureTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    func testManifestVerificationRotationAndBodyLimit() async throws {
        let repository = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
        let fixtureData = try Data(contentsOf: repository.appendingPathComponent("script/fixtures/update-manifest.json"))
        let fixture = try JSONSerialization.jsonObject(with: fixtureData) as! [String: Any]
        let root = try XCTUnwrap(TrustedRoot(version: 1, threshold: 1, publicKeys: fixture["rootKeys"] as! [String]))
        let untrusted = try XCTUnwrap(TrustedRoot(version: 1, threshold: 1, publicKeys: [fixture["otherKey"] as! String]))
        func envelope(_ value: Any) throws -> Data {
            try JSONSerialization.data(withJSONObject: value)
        }
        func verifies(_ value: Any, _ root: TrustedRoot) -> UpdateManifest? {
            var root = root
            return try? verifyUpdateManifest(envelope(value), root: &root)
        }

        // A manifest signed by a root key, with fields and components this build ignores.
        let direct = fixture["direct"] as! [String: Any]
        let manifest = verifies(direct, root)
        XCTAssertEqual(manifest?.version, "1.2.3")
        XCTAssertEqual(manifest?.package("frontend")?.root, "operalibre-1.2.3-frontend")
        XCTAssertNil(manifest?.package("server"), "platform packages are not frontend packages")
        XCTAssertNil(verifies(direct, untrusted))

        var tampered = direct
        tampered["payload"] = (direct["payload"] as! String).replacingOccurrences(of: "1.2.3", with: "9.9.9")
        XCTAssertNil(verifies(tampered, root))

        // A rotated key is trusted only through a rotation both keys signed.
        let rotated = fixture["rotated"] as! [String: Any]
        XCTAssertEqual(verifies(rotated, root)?.version, "1.2.4")
        var withoutRotation = rotated
        withoutRotation["roots"] = []
        XCTAssertNil(verifies(withoutRotation, root))
        var rotations = rotated["roots"] as! [[String: Any]]
        let signatures = rotations[0]["signatures"] as! [Any]
        rotations[0]["signatures"] = [signatures[1]]
        var forgedRotation = rotated
        forgedRotation["roots"] = rotations
        XCTAssertNil(verifies(forgedRotation, root))

        // An accepted rotation retires the keys it replaced, and is saved so it still does
        // after a restart. A manifest that was refused leaves the root where it was.
        var advanced = root
        XCTAssertNotNil((try? verifyUpdateManifest(envelope(rotated), root: &advanced)))
        XCTAssertEqual(advanced.version, 2)
        XCTAssertNil(verifies(direct, advanced), "the old key cannot sign past the rotation")
        XCTAssertEqual(verifies(rotated, advanced)?.version, "1.2.4")
        var refused = root
        var tamperedRotated = rotated
        tamperedRotated["payload"] = "{}"
        XCTAssertNil((try? verifyUpdateManifest(envelope(tamperedRotated), root: &refused)))
        XCTAssertEqual(refused.version, 1)

        let saved = FileManager.default.temporaryDirectory
            .appendingPathComponent("operalibre-roots-\(UUID().uuidString)")
            .appendingPathComponent(acceptedRootsFileName)
        defer { try? FileManager.default.removeItem(at: saved.deletingLastPathComponent()) }
        XCTAssertEqual(root.withSavedRotations(at: saved).version, 1, "nothing is saved yet")
        try advanced.saveRotations(to: saved)
        let restored = root.withSavedRotations(at: saved)
        XCTAssertEqual(restored.version, 2)
        XCTAssertNil(verifies(direct, restored))
        // A saved rotation the old root never signed moves nothing.
        var forged = try JSONSerialization.jsonObject(with: Data(contentsOf: saved)) as! [String: Any]
        var forgedRotations = forged["rotations"] as! [[String: Any]]
        forgedRotations[0]["signatures"] = Array((forgedRotations[0]["signatures"] as! [Any]).dropFirst())
        forged["rotations"] = forgedRotations
        try envelope(forged).write(to: saved)
        XCTAssertEqual(root.withSavedRotations(at: saved).version, 1)
        try Data("not json".utf8).write(to: saved)
        XCTAssertEqual(root.withSavedRotations(at: saved).version, 1)

        // A root's signature must not pass for a manifest's.
        XCTAssertNil(verifies((rotated["roots"] as! [Any])[0], root))

        // A manifest body is bounded while it is read, not after it has been buffered.
        func isTooLarge(_ bytes: CountedBytes, declaredLength: Int64) async -> Bool {
            do {
                _ = try await readUpdateManifestBody(bytes, declaredLength: declaredLength)
                return false
            } catch UpdateManifestError.tooLarge {
                return true
            } catch {
                return false
            }
        }
        let largest = CountedBytes(count: maxUpdateManifestBytes)
        let largestBody = try? await readUpdateManifestBody(largest, declaredLength: -1)
        XCTAssertEqual(largestBody?.count, maxUpdateManifestBytes)

        let oversized = CountedBytes(count: 8 * maxUpdateManifestBytes)
        let oversizedRejected = await isTooLarge(oversized, declaredLength: -1)
        XCTAssertTrue(oversizedRejected)
        XCTAssertEqual(oversized.read, maxUpdateManifestBytes + 1, "reading stops at the limit")

        // An oversized Content-Length is refused before any of the body is read.
        let declared = CountedBytes(count: 8 * maxUpdateManifestBytes)
        let declaredRejected = await isTooLarge(declared, declaredLength: Int64(maxUpdateManifestBytes) + 1)
        XCTAssertTrue(declaredRejected)
        XCTAssertEqual(declared.read, 0)

        // A small Content-Length does not excuse a body that keeps going.
        let understated = CountedBytes(count: 8 * maxUpdateManifestBytes)
        let understatedRejected = await isTooLarge(understated, declaredLength: 16)
        XCTAssertTrue(understatedRejected)
        XCTAssertEqual(understated.read, maxUpdateManifestBytes + 1)

        XCTAssertNotNil(TrustedRoot.builtIn, "releaseRootKeys must be valid Ed25519 keys")
    }
}
