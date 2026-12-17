import Foundation
import UIKit

/// What a cover request came back with. `unreachable` means the server could
/// not be reached at all, so the rest of the library would fail the same way.
enum ArtworkFetch {
    case loaded(Data)
    case unavailable
    case unreachable
}

final class CarLibraryStore {
    static let shared = CarLibraryStore()

    private let queue = DispatchQueue(label: "com.operalibre.car-library", qos: .userInitiated)
    private let snapshotQueue = DispatchQueue(label: "com.operalibre.car-library.snapshot", qos: .userInitiated)
    private let sessionsKey = "operalibre.car-playback-sessions.v1"
    private let artworkSourcesKey = "operalibre.car-artwork-sources.v1"
    private var cachedSnapshot: CarLibrarySnapshot?
    private let invalidatedKey = "operalibre.car-library-invalidated"
    private var artworkMemoryCache: [String: UIImage] = [:]
    var onArtworkChange: (() -> Void)?
    private var artworkEpoch = 0
    private var placeholderCache: [String: UIImage] = [:]
    // Covers for the whole library are only fetched while a car is connected;
    // otherwise only the resume widget's book is kept, since nothing else shows
    // them. Both are set on the main queue, like the snapshot.
    private var carConnected = false
    private var widgetBookId: String?

    private var directory: URL? {
        guard
            let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
        else { return nil }
        let directory = base.appendingPathComponent("CarLibrary", isDirectory: true)
        if !FileManager.default.fileExists(atPath: directory.path) {
            try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        }
        return directory
    }

    private var snapshotURL: URL? {
        directory?.appendingPathComponent("library.json")
    }

    private var artworkDirectory: URL? {
        guard let directory else { return nil }
        let artwork = directory.appendingPathComponent("artwork", isDirectory: true)
        if !FileManager.default.fileExists(atPath: artwork.path) {
            try? FileManager.default.createDirectory(at: artwork, withIntermediateDirectories: true)
        }
        return artwork
    }

    // MARK: - Snapshot

    func snapshot() -> CarLibrarySnapshot {
        if let cachedSnapshot { return cachedSnapshot }
        guard !UserDefaults.standard.bool(forKey: invalidatedKey) else { return .empty }
        guard
            let snapshotURL,
            let data = try? Data(contentsOf: snapshotURL),
            let snapshot = try? JSONDecoder().decode(CarLibrarySnapshot.self, from: data)
        else { return .empty }
        cachedSnapshot = snapshot
        return snapshot
    }

    func save(_ snapshot: CarLibrarySnapshot) {
        cachedSnapshot = snapshot
        guard let snapshotURL, let data = try? JSONEncoder().encode(snapshot) else { return }
        snapshotQueue.async {
            do {
                try data.write(to: snapshotURL, options: .atomic)
                UserDefaults.standard.set(false, forKey: self.invalidatedKey)
            } catch { }
        }
        cacheArtwork(for: snapshot)
    }

    func clear() {
        cachedSnapshot = .empty
        snapshotQueue.sync {
            UserDefaults.standard.set(true, forKey: invalidatedKey)
            if let snapshotURL { try? FileManager.default.removeItem(at: snapshotURL) }
        }
        persistSessions(StoredRecordList())
        artworkMemoryCache.removeAll()
        artworkEpoch += 1
        queue.async { [weak self] in
            guard let self else { return }
            if let artworkDirectory = self.artworkDirectory {
                try? FileManager.default.removeItem(at: artworkDirectory)
            }
            UserDefaults.standard.removeObject(forKey: self.artworkSourcesKey)
        }
    }

    // MARK: - Sessions

    func pendingSessions() -> [CarPlaybackSession] {
        storedSessions().records
    }

    private func storedSessions() -> StoredRecordList<CarPlaybackSession> {
        StoredRecordList(decoding: UserDefaults.standard.data(forKey: sessionsKey))
    }

    @discardableResult
    func recordSession(_ checkpoint: CarPlaybackSession) -> Double {
        var sessions = storedSessions()
        var session = checkpoint
        // The high-water mark survives acknowledgement, relaunch and wall-clock rollback.
        let clockKey = "operalibre.car-playback-session-clock"
        let last = max(UserDefaults.standard.double(forKey: clockKey),
                       sessions.records.map(\.updatedAt).max() ?? 0)
        session.order(after: last)
        UserDefaults.standard.set(session.updatedAt, forKey: clockKey)
        sessions.records.removeAll { $0.bookId == session.bookId }
        sessions.records.append(session)
        persistSessions(sessions)
        return session.updatedAt
    }

    func acknowledgeSessions(_ acknowledged: [String: Double], clearRegressionForBookId: String? = nil) {
        var sessions = storedSessions()
        sessions.records = CarPlaybackSession.remainingAfterAcknowledgement(
            sessions.records, acknowledged: acknowledged,
            clearRegressionForBookId: clearRegressionForBookId
        )
        persistSessions(sessions)
    }

    private func persistSessions(_ sessions: StoredRecordList<CarPlaybackSession>) {
        guard let data = sessions.encoded() else { return }
        UserDefaults.standard.set(data, forKey: sessionsKey)
    }

    // MARK: - Artwork

    func carDidConnect() {
        carConnected = true
        cacheArtwork(for: snapshot())
    }

    func carDidDisconnect() {
        carConnected = false
    }

    /// Keeps the resume widget's cover cached while no car is connected.
    func keepArtwork(forBookId bookId: String) {
        guard bookId != widgetBookId else { return }
        widgetBookId = bookId
        cacheArtwork(for: snapshot())
    }

    /// Waits for queued artwork work, for tests.
    func waitForArtworkWork() {
        queue.sync {}
    }

    /// Normalized cache identity for an artwork URL: strips rotating media
    /// tokens and HTTP(S) origins so re-authentication or switching between a
    /// LAN/WAN alias does not re-download identical covers, while preserving
    /// local file URLs verbatim.
    static func artworkCacheIdentity(for source: String) -> String {
        guard
            var components = URLComponents(string: source),
            let scheme = components.scheme?.lowercased(),
            scheme == "http" || scheme == "https"
        else { return source }
        if let items = components.queryItems {
            let filtered = items.filter { $0.name != "token" }
            components.queryItems = filtered.isEmpty ? nil : filtered
        }
        components.scheme = nil
        components.host = nil
        components.port = nil
        components.user = nil
        components.password = nil
        return components.string ?? source
    }

    private func artworkFileURLs(for bookId: String) -> (jpg: URL, png: URL)? {
        guard let directory = artworkDirectory else { return nil }
        let base = artworkFileName(bookId)
        return (
            jpg: directory.appendingPathComponent("\(base).jpg"),
            png: directory.appendingPathComponent("\(base).png")
        )
    }

    func artwork(for book: CarLibraryBook) -> UIImage {
        if let source = book.artworkUrl, !source.isEmpty {
            if let image = artworkMemoryCache[book.id] { return image }
            if let files = artworkFileURLs(for: book.id) {
                for url in [files.jpg, files.png] {
                    if let data = try? Data(contentsOf: url), let image = UIImage(data: data) {
                        artworkMemoryCache[book.id] = image
                        return image
                    }
                }
            }
        }
        if let placeholder = placeholderCache[book.id] { return placeholder }
        let placeholder = spineArtwork()
        placeholderCache[book.id] = placeholder
        return placeholder
    }

    private func spineArtwork() -> UIImage {
        let size = CGSize(width: 108, height: 160)
        return UIGraphicsImageRenderer(size: size).image { context in
            let cgContext = context.cgContext
            let board = UIBezierPath(
                roundedRect: CGRect(origin: .zero, size: size),
                byRoundingCorners: [.topRight, .bottomRight],
                cornerRadii: CGSize(width: 4, height: 4)
            )
            cgContext.saveGState()
            board.addClip()
            let colors = [
                UIColor(red: 0.545, green: 0.180, blue: 0.122, alpha: 1).cgColor,
                UIColor(red: 0.369, green: 0.118, blue: 0.075, alpha: 1).cgColor,
                UIColor(red: 0.165, green: 0.059, blue: 0.031, alpha: 1).cgColor
            ] as CFArray
            if let gradient = CGGradient(
                colorsSpace: CGColorSpaceCreateDeviceRGB(),
                colors: colors,
                locations: [0, 0.6, 1]
            ) {
                cgContext.drawLinearGradient(
                    gradient,
                    start: .zero,
                    end: CGPoint(x: size.width, y: size.height),
                    options: []
                )
            }
            UIColor(white: 0, alpha: 0.3).setFill()
            cgContext.fill(CGRect(x: 0, y: 0, width: 6, height: size.height))
            UIColor(red: 0.722, green: 0.537, blue: 0.227, alpha: 0.4).setFill()
            cgContext.fill(CGRect(x: 6, y: 0, width: 2, height: size.height))
            UIColor(white: 0, alpha: 0.3).setFill()
            cgContext.fill(CGRect(x: 8, y: 0, width: 2, height: size.height))
            cgContext.restoreGState()

            UIColor(red: 0.851, green: 0.710, blue: 0.455, alpha: 0.4).setStroke()
            let rule = UIBezierPath(rect: CGRect(x: 16, y: 10, width: size.width - 24, height: size.height - 20))
            rule.lineWidth = 1
            rule.stroke()

            let glyphConfiguration = UIImage.SymbolConfiguration(pointSize: 34, weight: .light)
            if let glyph = UIImage(systemName: "book.closed", withConfiguration: glyphConfiguration)?
                .withTintColor(
                    UIColor(red: 0.851, green: 0.710, blue: 0.455, alpha: 1),
                    renderingMode: .alwaysOriginal
                )
            {
                glyph.draw(at: CGPoint(
                    x: (size.width - glyph.size.width) / 2 + 4,
                    y: (size.height - glyph.size.height) / 2
                ))
            }
        }
    }

    private func cacheArtwork(for snapshot: CarLibrarySnapshot) {
        let wanted = snapshot.books.reduce(into: [String: String]()) { result, book in
            if let artworkUrl = book.artworkUrl, !artworkUrl.isEmpty {
                result[book.id] = artworkUrl
            }
        }
        artworkMemoryCache = artworkMemoryCache.filter { wanted[$0.key] != nil }
        let epoch = artworkEpoch
        let fetching: Set<String>? = carConnected ? nil : Set([widgetBookId].compactMap { $0 })
        queue.async { [weak self] in
            guard let self else { return }
            var sources = UserDefaults.standard.dictionary(forKey: self.artworkSourcesKey)
                as? [String: String] ?? [:]
            for bookId in Set(sources.keys).union(snapshot.books.map(\.id)) where wanted[bookId] == nil {
                if let files = self.artworkFileURLs(for: bookId) {
                    try? FileManager.default.removeItem(at: files.jpg)
                    try? FileManager.default.removeItem(at: files.png)
                }
                sources.removeValue(forKey: bookId)
            }
            covers: for (bookId, source) in wanted {
                let identity = Self.artworkCacheIdentity(for: source)
                let files = self.artworkFileURLs(for: bookId)
                let hasCachedFile = files.map {
                    FileManager.default.fileExists(atPath: $0.jpg.path)
                        || FileManager.default.fileExists(atPath: $0.png.path)
                } ?? false
                if let stored = sources[bookId],
                   (stored == identity || Self.artworkCacheIdentity(for: stored) == identity),
                   hasCachedFile
                {
                    if stored != identity { sources[bookId] = identity }
                    continue
                }
                guard fetching?.contains(bookId) != false else {
                    // A changed cover is fetched when a car next connects; until
                    // then the placeholder shows rather than the old cover.
                    if sources.removeValue(forKey: bookId) != nil, let files {
                        try? FileManager.default.removeItem(at: files.jpg)
                        try? FileManager.default.removeItem(at: files.png)
                        DispatchQueue.main.async {
                            guard epoch == self.artworkEpoch else { return }
                            self.artworkMemoryCache.removeValue(forKey: bookId)
                        }
                    }
                    continue
                }
                guard let url = resolveNativeAudioSourceURL(source) else { continue }
                let data: Data
                switch fetchArtwork(from: url) {
                case .loaded(let loaded): data = loaded
                case .unavailable: continue
                // The next save or car connection tries again, rather than
                // waiting out a timeout for every remaining book now.
                case .unreachable: break covers
                }
                guard
                    let image = UIImage(data: data),
                    let scaled = self.scaled(image),
                    let encoded = scaled.jpegData(compressionQuality: 0.82) ?? scaled.pngData(),
                    let files
                else { continue }
                do {
                    try encoded.write(to: files.jpg, options: .atomic)
                    try? FileManager.default.removeItem(at: files.png)
                }
                catch { continue }
                sources[bookId] = identity
                DispatchQueue.main.async {
                    guard epoch == self.artworkEpoch,
                          let currentSource = self.cachedSnapshot?.book(withId: bookId)?.artworkUrl,
                          Self.artworkCacheIdentity(for: currentSource) == identity else { return }
                    self.artworkMemoryCache[bookId] = scaled
                    self.onArtworkChange?()
                }
            }
            UserDefaults.standard.set(sources, forKey: self.artworkSourcesKey)
        }
    }

    private func scaled(_ image: UIImage) -> UIImage? {
        let side: CGFloat = 160
        guard image.size.width > side || image.size.height > side else { return image }
        let scale = min(side / image.size.width, side / image.size.height)
        let size = CGSize(width: image.size.width * scale, height: image.size.height * scale)
        let renderer = UIGraphicsImageRenderer(size: size)
        return renderer.image { _ in
            image.draw(in: CGRect(origin: .zero, size: size))
        }
    }

    private func artworkFileName(_ bookId: String) -> String {
        let sanitized = bookId.unicodeScalars.prefix(48).reduce(into: "") { name, scalar in
            name.append(CharacterSet.alphanumerics.contains(scalar) ? Character(scalar) : "-")
        }
        let hash = bookId.unicodeScalars.reduce(UInt64(5381)) { hash, scalar in
            hash &* 33 &+ UInt64(scalar.value)
        }
        return "\(sanitized)-\(String(hash, radix: 36))"
    }
}
