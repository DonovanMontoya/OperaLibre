import CoreFoundation
import Foundation
import AVFoundation

/// The one URLSession every packet asset fetches through, so a seek reload,
/// retry or track change reuses the connection and TLS session the previous
/// asset's windows just used instead of opening new ones before the bootstrap.
///
/// Session callbacks arrive on one serial queue and touch only the transfer
/// they belong to, under `lock`. Each transfer's result reaches its asset by a
/// single hop to that asset's own queue, so an asset's state is still only
/// read and written on its queue, and results for one asset stay in order.
final class PacketAudioTransport: NSObject, URLSessionDataDelegate {
    static let shared = PacketAudioTransport()

    /// Ephemeral, with the per-load limits the asset sessions used to have. The
    /// session now outlives any one load, so it keeps no cache, cookies or
    /// credentials either; the server marks windows no-store and sets no cookies.
    static func configuration() -> URLSessionConfiguration {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 10
        configuration.httpMaximumConnectionsPerHost = 2
        configuration.urlCache = nil
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        return configuration
    }

    final class Transfer {
        fileprivate let url: URL
        fileprivate let owner: UUID
        fileprivate let maximum: Int
        fileprivate let type: String
        fileprivate let expectedLength: Int?
        fileprivate let queue: DispatchQueue
        fileprivate let completion: (Result<Data, Error>) -> Void
        // Guarded by the transport's lock.
        fileprivate var retries: Int
        fileprivate var task: URLSessionDataTask?
        fileprivate var data = Data()
        fileprivate var failure: Error?

        fileprivate init(url: URL, owner: UUID, maximum: Int, type: String, expectedLength: Int?, retries: Int,
                         queue: DispatchQueue, completion: @escaping (Result<Data, Error>) -> Void) {
            self.url = url; self.owner = owner; self.maximum = maximum; self.type = type
            self.expectedLength = expectedLength; self.retries = retries
            self.queue = queue; self.completion = completion
        }
    }

    private var session: URLSession!
    private let lock = NSLock()
    private var transfers: [Int: Transfer] = [:]

    init(configuration: URLSessionConfiguration = PacketAudioTransport.configuration()) {
        super.init()
        let operations = OperationQueue()
        operations.name = "OperaLibre packet audio"
        operations.maxConcurrentOperationCount = 1
        session = URLSession(configuration: configuration, delegate: self, delegateQueue: operations)
    }

    /// Transfers still waiting on the network, for tests.
    var activeTransferCount: Int {
        lock.lock(); defer { lock.unlock() }
        return transfers.count
    }

    /// Starts a GET whose result is delivered once, on `queue`, unless it is
    /// cancelled first. A cancelled transfer delivers nothing.
    func fetch(_ url: URL, owner: UUID, maximum: Int, type: String, expectedLength: Int? = nil, retries: Int = 0,
               queue: DispatchQueue, completion: @escaping (Result<Data, Error>) -> Void) -> Transfer {
        let transfer = Transfer(url: url, owner: owner, maximum: maximum, type: type, expectedLength: expectedLength,
                                retries: retries, queue: queue, completion: completion)
        lock.lock()
        let task = start(transfer)
        lock.unlock()
        task.resume()
        return transfer
    }

    /// Requires `lock`. The task is registered before it can call back.
    private func start(_ transfer: Transfer) -> URLSessionDataTask {
        let task = session.dataTask(with: transfer.url)
        transfer.task = task
        transfer.data = Data()
        transfer.failure = nil
        transfers[task.taskIdentifier] = transfer
        return task
    }

    func cancel(_ transfer: Transfer) {
        lock.lock()
        let task = transfer.task
        if let task, transfers[task.taskIdentifier] === transfer { transfers.removeValue(forKey: task.taskIdentifier) }
        transfer.retries = 0
        lock.unlock()
        task?.cancel()
    }

    /// Cancels only this owner's transfers. Other assets keep the session and
    /// their connections.
    func cancelAll(owner: UUID) {
        lock.lock()
        let owned = transfers.filter { $0.value.owner == owner }
        for (identifier, transfer) in owned {
            transfers.removeValue(forKey: identifier)
            transfer.retries = 0
        }
        lock.unlock()
        for transfer in owned.values { transfer.task?.cancel() }
    }

    /// A dropped connection or a request that went quiet may succeed on a fresh
    /// attempt; responses the transfer refused arrive as cancellations and do not.
    static func isTransient(_ error: Error) -> Bool {
        guard let error = error as? URLError else { return false }
        return error.code == .timedOut || error.code == .networkConnectionLost
    }

    private func transfer(for task: URLSessionTask) -> Transfer? {
        lock.lock(); defer { lock.unlock() }
        return transfers[task.taskIdentifier]
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
                    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void) {
        guard let transfer = transfer(for: dataTask),
              let response = response as? HTTPURLResponse,
              response.statusCode == 200,
              response.value(forHTTPHeaderField: "Content-Type")?.hasPrefix(transfer.type) == true,
              response.expectedContentLength <= transfer.maximum + 1024 else {
            completionHandler(.cancel); return
        }
        completionHandler(.allow)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        lock.lock()
        guard let transfer = transfers[dataTask.taskIdentifier] else { lock.unlock(); return }
        guard transfer.data.count + data.count <= transfer.maximum else {
            transfer.failure = PacketAudioAsset.error("Oversized audio response")
            lock.unlock()
            dataTask.cancel(); return
        }
        transfer.data.append(data)
        lock.unlock()
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        lock.lock()
        guard let transfer = transfers.removeValue(forKey: task.taskIdentifier) else { lock.unlock(); return }
        let refused = transfer.failure
        let truncated = refused == nil && error == nil
            && transfer.expectedLength.map { transfer.data.count != $0 } == true
        let failure = refused ?? error ?? (truncated ? PacketAudioAsset.error("Truncated audio range") : nil)
        if let failure, refused == nil, transfer.retries > 0, truncated || Self.isTransient(failure) {
            // The window starts over: nothing from the failed attempt reached the asset.
            transfer.retries -= 1
            let retry = start(transfer)
            lock.unlock()
            retry.resume()
            return
        }
        let result: Result<Data, Error> = failure.map { .failure($0) } ?? .success(transfer.data)
        lock.unlock()
        transfer.queue.async { transfer.completion(result) }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                    completionHandler: @escaping (URLRequest?) -> Void) {
        guard let original = transfer(for: task)?.url, let target = request.url,
              original.scheme == target.scheme, original.host == target.host,
              original.port == target.port else { completionHandler(nil); return }
        completionHandler(request)
    }
}

/// Feeds AVPlayer a small-index MP4 while URLSession fetches bounded, compressed
/// windows from OperaLibre. The canonical track URL remains in AudiobookPlayer.
final class PacketAudioAsset: NSObject, AVAssetResourceLoaderDelegate {
    let source: URL
    let asset: AVURLAsset
    let queue = DispatchQueue(label: "com.operalibre.packet-audio")
    private let transport: PacketAudioTransport
    private let owner = UUID()
    private var requests: [ObjectIdentifier: AVAssetResourceLoadingRequest] = [:]
    private var pending: [ObjectIdentifier: PacketAudioTransport.Transfer] = [:]
    private var prefix = Data()
    private var fileLength: Int64?
    private var version: String?
    private var loadingBootstrap = false
    private let readAheadBytes: Int64
    private var playheadFraction: Double?
    private var paced: Set<ObjectIdentifier> = []
    private var stopped = false
    private var failed = false
    private let onFailure: () -> Void

    /// One extra attempt for a window that hit a dropped connection, a timeout or
    /// a short read. AudiobookPlayer's stall watchdog watches the player, not this
    /// asset, so a retry cannot hold off its fallback once playback has stalled.
    static let windowRetries = 1

    /// AVPlayer asks for everything to the end of the file and keeps every
    /// window it is given, so on a fast link a whole book would download in the
    /// first seconds. Reads stop this far past the playhead. Four MiB is several
    /// minutes of a typical audiobook track.
    static let defaultReadAheadBytes: Int64 = 4 << 20

    init(source: URL, transport: PacketAudioTransport = .shared,
         readAheadBytes: Int64 = PacketAudioAsset.defaultReadAheadBytes, onFailure: @escaping () -> Void) {
        self.onFailure = onFailure
        self.source = source
        self.transport = transport
        self.readAheadBytes = readAheadBytes
        var url = URLComponents(url: source, resolvingAgainstBaseURL: false)!
        url.scheme = "packet-" + (source.scheme ?? "http")
        self.asset = AVURLAsset(url: url.url!)
        super.init()
        asset.resourceLoader.setDelegate(self, queue: queue)
    }
    deinit { transport.cancelAll(owner: owner) }
    func cancel() {
        // Cancelled at once rather than on the queue, so the next load's
        // bootstrap does not wait behind these windows for a connection.
        transport.cancelAll(owner: owner)
        queue.async { [weak self] in
            guard let self else { return }
            self.stopped = true
            self.transport.cancelAll(owner: self.owner)
            for request in self.requests.values { request.finishLoading(with: Self.error("Audio load cancelled")) }
            self.requests.removeAll(); self.pending.removeAll(); self.paced.removeAll()
        }
    }
    /// Where the item is playing, as a fraction of its duration. Windows held
    /// back for read-ahead continue once the playhead has moved on.
    func observePlayhead(fraction: Double) {
        guard fraction.isFinite else { return }
        queue.async { [weak self] in
            guard let self, !self.stopped else { return }
            self.playheadFraction = min(1, max(0, fraction))
            let waiting = self.paced
            self.paced.removeAll()
            for id in waiting { if let request = self.requests[id] { self.pump(request) } }
        }
    }
    /// A request may always read the budget from where it started, so a seek or
    /// a new request is never held back by a playhead report that has not caught
    /// up. Past that it follows the playhead: it stops a budget ahead of it, and
    /// a request a seek left behind is not run on to the new position.
    /// The packet index sits in the prefix and the windows after it are
    /// constant-size packets, so a time fraction maps linearly onto the bytes.
    private func mayRead(at offset: Int64, startedAt start: Int64, fileLength: Int64) -> Bool {
        if offset - start < readAheadBytes { return true }
        let media = Double(max(0, fileLength - Int64(prefix.count)))
        let playhead = playheadFraction.map { Int64(Double(prefix.count) + $0 * media) } ?? 0
        return abs(offset - playhead) < readAheadBytes
    }
    /// Loading requests AVPlayer has open, for tests.
    var openRequestCount: Int { queue.sync { requests.count } }
    static func error(_ message: String) -> NSError {
        NSError(domain: "PacketAudio", code: 1, userInfo: [NSLocalizedDescriptionKey: message])
    }
    private func error(_ message: String) -> NSError { Self.error(message) }
    /// Runs on `queue`. The completion also runs there, and never after cancellation.
    func fetch(_ operation: String, offset: Int64 = 0, count: Int = 0,
               completion: @escaping (Result<Data, Error>) -> Void) -> PacketAudioTransport.Transfer {
        var url = URLComponents(url: source, resolvingAgainstBaseURL: false)!
        var query = (url.queryItems ?? []).filter { !["op", "offset", "count", "revision"].contains($0.name) }
        query += [URLQueryItem(name: "op", value: operation), URLQueryItem(name: "offset", value: String(offset)),
                  URLQueryItem(name: "count", value: String(count))]
        if let version { query.append(URLQueryItem(name: "revision", value: version)) }
        url.queryItems = query
        let bootstrap = operation == "bootstrap"
        // A bootstrap is not retried: an endpoint that does not answer it should
        // fall back to direct streaming as soon as it does today.
        return transport.fetch(url.url!, owner: owner, maximum: bootstrap ? 262144 : count,
                               type: bootstrap ? "application/json" : "application/octet-stream",
                               expectedLength: bootstrap ? nil : count, retries: bootstrap ? 0 : Self.windowRetries,
                               queue: queue, completion: completion)
    }
    func resourceLoader(_ resourceLoader: AVAssetResourceLoader,
                        shouldWaitForLoadingOfRequestedResource request: AVAssetResourceLoadingRequest) -> Bool {
        guard !stopped, !failed, requests.count < 8 else { return false }
        requests[ObjectIdentifier(request)] = request
        if fileLength != nil { pump(request) }
        else if !loadingBootstrap {
            loadingBootstrap = true
            _ = fetch("bootstrap") { [weak self] result in
                guard let self, !self.stopped else { return }
                self.loadingBootstrap = false
                do {
                    let data = try result.get()
                    guard let object = try JSONSerialization.jsonObject(with: data) as? [String: Any],
                          let length = object["length"] as? NSNumber,
                          let revision = object["revision"] as? String, !revision.isEmpty, revision.count <= 128,
                          let encoded = object["data"] as? String,
                          let prefix = Data(base64Encoded: encoded), !prefix.isEmpty,
                          CFGetTypeID(length) != CFBooleanGetTypeID(), length.doubleValue.isFinite, length.doubleValue.rounded() == length.doubleValue,
                          length.doubleValue > 0, length.doubleValue < 9_007_199_254_740_992, prefix.count <= 65536,
                          prefix.count <= length.int64Value else { throw self.error("Invalid audio bootstrap") }
                    self.fileLength = length.int64Value; self.version = revision; self.prefix = prefix
                    for loading in Array(self.requests.values) { self.pump(loading) }
                } catch {
                    for loading in Array(self.requests.values) { self.fail(loading, error) }
                }
            }
        }
        return true
    }
    func resourceLoader(_ resourceLoader: AVAssetResourceLoader, didCancel request: AVAssetResourceLoadingRequest) {
        let id = ObjectIdentifier(request)
        requests.removeValue(forKey: id)
        paced.remove(id)
        if let transfer = pending.removeValue(forKey: id) { transport.cancel(transfer) }
    }
    private func fail(_ request: AVAssetResourceLoadingRequest, _ error: Error) {
        let id = ObjectIdentifier(request)
        guard requests.removeValue(forKey: id) != nil else { return }
        paced.remove(id)
        if let transfer = pending.removeValue(forKey: id) { transport.cancel(transfer) }
        request.finishLoading(with: error)
        if !failed && !stopped {
            failed = true
            DispatchQueue.main.async(execute: onFailure)
        }
    }
    private func pump(_ request: AVAssetResourceLoadingRequest) {
        let id = ObjectIdentifier(request)
        guard !stopped, requests[id] != nil, pending[id] == nil, let fileLength else { return }
        if let info = request.contentInformationRequest {
            info.contentType = AVFileType.m4a.rawValue
            info.contentLength = fileLength
            info.isByteRangeAccessSupported = true
        }
        guard let data = request.dataRequest else { requests.removeValue(forKey: id); request.finishLoading(); return }
        guard data.requestedOffset >= 0, data.requestedLength >= 0 else { fail(request, error("Invalid audio range")); return }
        let offset = max(data.currentOffset, data.requestedOffset)
        let (end, overflow) = data.requestedOffset.addingReportingOverflow(Int64(data.requestedLength))
        guard !overflow else { fail(request, error("Invalid audio range")); return }
        let requestedEnd = data.requestsAllDataToEndOfResource ? fileLength : min(fileLength, end)
        if offset >= requestedEnd { requests.removeValue(forKey: id); request.finishLoading(); return }
        if offset < prefix.count {
            let end = Int(min(requestedEnd, Int64(prefix.count)))
            data.respond(with: prefix.subdata(in: Int(offset)..<end))
            queue.async { [weak self] in self?.pump(request) }
            return
        }
        if !mayRead(at: offset, startedAt: data.requestedOffset, fileLength: fileLength) {
            paced.insert(id)
            return
        }
        let count = Int(min(65536, requestedEnd - offset))
        pending[id] = fetch("range", offset: offset, count: count) { [weak self] result in
            guard let self, self.requests[id] != nil else { return }
            self.pending.removeValue(forKey: id)
            do {
                let bytes = try result.get()
                guard bytes.count == count else { throw self.error("Truncated audio range") }
                data.respond(with: bytes)
                self.pump(request)
            } catch { self.fail(request, error) }
        }
    }
}
