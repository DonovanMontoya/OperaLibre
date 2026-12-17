import XCTest
import UIKit

// The store is real; network I/O is replaced with local image fixtures.
private enum ArtworkFixture {
    static var beforeRead: ((URL) -> Void)?
    /// Hosts that behave like a server that cannot be reached.
    static var unreachableHosts: Set<String> = []
}
func resolveNativeAudioSourceURL(_ source: String) -> URL? { URL(string: source) }
func fetchArtwork(from url: URL) -> ArtworkFetch {
    ArtworkFixture.beforeRead?(url)
    if let host = url.host, ArtworkFixture.unreachableHosts.contains(host) { return .unreachable }
    guard url.isFileURL else { return .unavailable }
    return (try? Data(contentsOf: url)).map { .loaded($0) } ?? .unavailable
}

final class CarArtworkTests: XCTestCase {
    private var sourcesKey: String { "operalibre.car-artwork-sources.v1" }
    private var directory: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("CarLibrary")
    }
    private func snapshot(_ source: String?) -> CarLibrarySnapshot {
        let book = CarLibraryBook(id: "cover-book", title: "Book", author: nil, artworkUrl: source,
            durationSeconds: 600, positionSeconds: 0, status: "notStarted", downloaded: true,
            volumeGain: nil, tracks: [], chapters: [])
        return CarLibrarySnapshot(scopePrefix: "server:owner", playbackRate: 1, updatedAt: 1, books: [book])
    }
    private func image(_ color: UIColor) throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let data = UIGraphicsImageRenderer(size: CGSize(width: 20, height: 20), format: format).image { context in
            color.setFill(); context.fill(CGRect(x: 0, y: 0, width: 20, height: 20))
        }.pngData()!
        try data.write(to: url)
        addTeardownBlock { try? FileManager.default.removeItem(at: url) }
        return url
    }
    @MainActor
    private func waitUntil(_ description: String, _ ready: @escaping () -> Bool) async {
        let check = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in ready() }, object: nil)
        check.expectationDescription = description
        await fulfillment(of: [check], timeout: 5)
    }
    @MainActor
    func testReplacementAndRemovalPersistWithoutRevivingCachedArtwork() async throws {
        let store = CarLibraryStore()
        store.carDidConnect()
        let first = try image(.red)
        let second = try image(.blue)
        let initial = snapshot(first.absoluteString)
        let cached = expectation(description: "initial cover cached")
        store.onArtworkChange = { cached.fulfill() }
        store.save(initial)
        // Artwork callbacks use the main queue, so waiting must yield the main actor.
        await fulfillment(of: [cached], timeout: 5)
        let red = store.artwork(for: initial.books[0]).pngData()
        XCTAssertEqual(store.artwork(for: initial.books[0]).size.width, 20)

        let replaced = snapshot(second.absoluteString)
        let refreshed = expectation(description: "replacement redraws the car list")
        store.onArtworkChange = { refreshed.fulfill() }
        store.save(replaced)
        await fulfillment(of: [refreshed], timeout: 5)
        XCTAssertNotEqual(store.artwork(for: replaced.books[0]).pngData(), red)

        for source in [nil, ""] as [String?] {
            let removed = snapshot(source)
            store.save(removed)
            XCTAssertEqual(store.artwork(for: removed.books[0]).size.width, 108, "removal immediately displays the placeholder")
            await waitUntil("removed image and source mapping are evicted") {
                let sources = UserDefaults.standard.dictionary(forKey: self.sourcesKey) ?? [:]
                let images = (try? FileManager.default.contentsOfDirectory(atPath: self.directory.appendingPathComponent("artwork").path)) ?? []
                return sources["cover-book"] == nil && images.isEmpty
            }
            await waitUntil("removed artwork survives a fresh store") {
                let reopened = CarLibraryStore()
                guard let book = reopened.snapshot().books.first, book.artworkUrl == source else { return false }
                return reopened.artwork(for: book).size.width == 108
            }
        }
        store.clear()
    }

    @MainActor
    func testRemovalDuringAnArtworkReadCannotRepopulateItsCache() async throws {
        let store = CarLibraryStore()
        store.carDidConnect()
        let source = try image(.green)
        let started = expectation(description: "read started")
        let release = DispatchSemaphore(value: 0)
        ArtworkFixture.beforeRead = { url in
            guard url == source else { return }
            started.fulfill()
            _ = release.wait(timeout: .now() + 5)
        }
        defer { ArtworkFixture.beforeRead = nil; release.signal() }
        store.save(snapshot(source.absoluteString))
        await fulfillment(of: [started], timeout: 5)
        let removed = snapshot(nil)
        store.save(removed)
        release.signal()
        await waitUntil("late read is removed from disk") {
            let sources = UserDefaults.standard.dictionary(forKey: self.sourcesKey) ?? [:]
            let images = (try? FileManager.default.contentsOfDirectory(atPath: self.directory.appendingPathComponent("artwork").path)) ?? []
            return sources["cover-book"] == nil && images.isEmpty
        }
        var missing = snapshot("file:///unavailable-cover.png")
        var marker = snapshot(source.absoluteString).books[0]
        marker.id = "marker"
        missing.books.append(marker)
        let drained = expectation(description: "subsequent cache job finishes")
        ArtworkFixture.beforeRead = nil
        store.onArtworkChange = { drained.fulfill() }
        store.save(missing)
        await fulfillment(of: [drained], timeout: 5)
        XCTAssertNil(UserDefaults.standard.dictionary(forKey: sourcesKey)?["cover-book"])
        XCTAssertEqual(store.artwork(for: missing.books[0]).size.width, 108, "the late old image cannot remain in memory")
        store.clear()
    }

    private func books(_ sources: [String: String]) -> CarLibrarySnapshot {
        var library = snapshot(nil)
        library.books = sources.sorted { $0.key < $1.key }.map { id, source in
            var book = library.books[0]
            book.id = id
            book.artworkUrl = source
            return book
        }
        return library
    }

    @MainActor
    func testLibraryArtworkWaitsForACarExceptTheWidgetBook() throws {
        let store = CarLibraryStore()
        store.clear()
        var reads: [URL] = []
        ArtworkFixture.beforeRead = { reads.append($0) }
        defer { ArtworkFixture.beforeRead = nil; store.clear() }
        let widget = try image(.red)
        let other = try image(.blue)
        let library = books(["widget": widget.absoluteString, "other": other.absoluteString])
        store.save(library)
        store.waitForArtworkWork()
        XCTAssertEqual(reads, [], "no covers are downloaded without a car or a widget book")

        store.keepArtwork(forBookId: "widget")
        store.waitForArtworkWork()
        XCTAssertEqual(reads, [widget])
        store.save(library)
        store.waitForArtworkWork()
        XCTAssertEqual(reads, [widget], "a cached cover is used, not downloaded again")

        store.carDidConnect()
        store.waitForArtworkWork()
        XCTAssertEqual(reads, [widget, other])
        let reopened = CarLibraryStore()
        XCTAssertEqual(reopened.artwork(for: library.books.first { $0.id == "other" }!).size.width, 20)

        // After the car leaves, a changed cover is not fetched, and the old one
        // is not shown in its place.
        store.carDidDisconnect()
        let replacement = try image(.green)
        let changed = books(["widget": widget.absoluteString, "other": replacement.absoluteString])
        store.save(changed)
        store.waitForArtworkWork()
        XCTAssertEqual(reads, [widget, other])
        XCTAssertEqual(CarLibraryStore().artwork(for: changed.books.first { $0.id == "other" }!).size.width, 108)
    }

    @MainActor
    func testArtworkPassStopsAtTheFirstUnreachableCoverAndResumesLater() throws {
        let store = CarLibraryStore()
        store.clear()
        var reads: [URL] = []
        ArtworkFixture.beforeRead = { reads.append($0) }
        ArtworkFixture.unreachableHosts = ["offline.test"]
        defer { ArtworkFixture.beforeRead = nil; ArtworkFixture.unreachableHosts = []; store.clear() }
        let library = books(Dictionary(uniqueKeysWithValues: (1...5).map { ("book-\($0)", "https://offline.test/cover/\($0)") }))
        store.carDidConnect()
        store.save(library)
        store.waitForArtworkWork()
        XCTAssertEqual(reads.count, 1, "one unreachable cover ends the pass")

        // The next trigger starts again; a cover that is merely missing does not
        // stop the books after it.
        reads = []
        ArtworkFixture.unreachableHosts = []
        let cover = try image(.red)
        var mixed = books(["missing": "file:///unavailable-cover.png", "present": cover.absoluteString])
        mixed.books += library.books
        store.save(mixed)
        store.waitForArtworkWork()
        XCTAssertEqual(reads.count, 7)
        XCTAssertEqual(store.artwork(for: mixed.books.first { $0.id == "present" }!).size.width, 20)
    }

    func testArtworkCacheIdentityIgnoresTokenAndHostRotationForHttpUrls() {
        let lan = "http://mac.local:4920/api/books/b1/cover?v=rev1&size=thumb&token=first"
        let wan = "https://books.example.com/api/books/b1/cover?v=rev1&size=thumb&token=second"
        let next = "https://books.example.com/api/books/b1/cover?v=rev2&size=thumb&token=second"
        XCTAssertEqual(
            CarLibraryStore.artworkCacheIdentity(for: lan),
            CarLibraryStore.artworkCacheIdentity(for: wan)
        )
        XCTAssertNotEqual(
            CarLibraryStore.artworkCacheIdentity(for: wan),
            CarLibraryStore.artworkCacheIdentity(for: next)
        )
        XCTAssertEqual(
            CarLibraryStore.artworkCacheIdentity(for: "file:///tmp/a.png"),
            "file:///tmp/a.png"
        )
    }
}
