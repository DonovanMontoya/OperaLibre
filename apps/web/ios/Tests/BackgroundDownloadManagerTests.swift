import Foundation

// Runs the production BackgroundDownloadManager on macOS, compiled from the unmodified
// app sources with script/test_background_download_manager.py. The manager gets a
// disposable folder, defaults suite and ephemeral session, and a 12-byte book limit so
// the budget cases stay small. iOS background transport still needs a device or simulator.
@main
struct BackgroundDownloadManagerTests {
    static func main() throws {
        let scratch = FileManager.default.temporaryDirectory
            .appendingPathComponent("ol-manager-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
        let root = scratch.resolvingSymlinksInPath().standardizedFileURL
        let suite = "ol-manager-" + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: scratch)
        }
        let manager = BackgroundDownloadManager(
            sessionConfiguration: { .ephemeral },
            defaults: defaults,
            mediaRoot: { root },
            byteLimit: 12
        )
        var a = root.appendingPathComponent("a")
        var b = root.appendingPathComponent("b")
        let unrelated = root.appendingPathComponent("unrelated")
        try Data([9]).write(to: unrelated)
        func info(_ path: URL, attempt: String? = nil) -> StoredBackgroundTask {
            StoredBackgroundTask(jobId: "book", attemptId: attempt, source: "https://assets.libro.fm/\(path.lastPathComponent)", allowedOrigin: "libro-device", allowedBasePath: "", destination: path.absoluteString, label: path.lastPathComponent, required: true)
        }
        var files = [info(a), info(b)]
        func seed(_ sizes: [Int], budget: BackgroundBookByteBudget? = nil) throws {
            let attempt = UUID().uuidString
            a = root.appendingPathComponent("a-" + attempt)
            b = root.appendingPathComponent("b-" + attempt)
            var persisted = budget
            if budget != nil {
                persisted = BackgroundBookByteBudget()
                precondition(persisted!.reserve(destination: a.absoluteString, bytes: 7, retained: [a.absoluteString: 7, b.absoluteString: 0]))
            }
            files = [info(a, attempt: attempt), info(b, attempt: attempt)]
            for (path, size) in zip([a, b], sizes) {
                try? FileManager.default.removeItem(at: path)
                if size >= 0 { try Data(repeating: 1, count: size).write(to: path) }
            }
            manager.mutateJobs { jobs in
                jobs = ["book": StoredBackgroundJob(title: "fixture", attemptId: files[0].attemptId, byteBudget: persisted, state: "running", total: 2, requiredTotal: 2, completed: 0, completedRequired: 0, handledTaskIds: [], errors: [], files: files),
                        "control": StoredBackgroundJob(title: "unrelated", state: "completed", total: 0, requiredTotal: 0, completed: 0, completedRequired: 0, handledTaskIds: [], errors: [])]
            }
        }
        func status() -> String {
            let done = DispatchSemaphore(value: 0)
            var state = ""
            manager.status(jobId: "book") { result in
                state = try! result.get().0
                done.signal()
            }
            precondition(done.wait(timeout: .now() + 5) == .success)
            return state
        }
        func stored() -> StoredBackgroundJob { manager.mutateJobs { $0["book"]! } }
        for persisted in [false, true] {
            var budget = BackgroundBookByteBudget()
            precondition(budget.reserve(destination: a.absoluteString, bytes: 7, retained: [a.absoluteString: 7, b.absoluteString: 0]))
            try seed([7, 6], budget: persisted ? budget : nil)
            manager.prepare()
            precondition(status() == "failed")
            for _ in 0..<3 {
                manager.prepare()
                precondition(status() == "failed")
                let task = URLSession.shared.downloadTask(with: URL(string: files[0].source!)!)
                manager.record(task, info: files[0], succeeded: true)
                let incoming = root.appendingPathComponent("incoming")
                try Data([1]).write(to: incoming)
                do { try manager.publishLibroPart(files[0], location: incoming, bytes: 1); fatalError("late publication accepted") } catch {}
                precondition(stored().byteBudgetExceeded == true)
                precondition(!FileManager.default.fileExists(atPath: a.path))
                precondition(!FileManager.default.fileExists(atPath: b.path))
            }
            precondition(FileManager.default.fileExists(atPath: unrelated.path))
            precondition(manager.mutateJobs { $0["control"]!.state } == "completed")
            print("PASS \(persisted ? "persisted" : "legacy") oversized recovery, repeated status, delayed callbacks, isolated cleanup")
        }
        for size in [4, 5] {
            try seed([7, size])
            let observed = status()
            precondition(observed == "completed", "state=\(observed), job=\(stored())")
            precondition(stored().byteBudget != nil)
            print("PASS retained \(7 + size) bytes complete and persist reconstructed budget")
        }
        try seed([4, 4])
        precondition(status() == "completed")
        try FileManager.default.removeItem(at: b)
        precondition(status() == "failed")
        precondition(stored().completedRequired == 1 && stored().completed == 1)
        try FileManager.default.createDirectory(at: b, withIntermediateDirectories: false)
        precondition(status() == "failed")
        print("PASS a missing required file invalidates a completed download")
        try seed([7, -1])
        precondition(manager.reserveLibroBytes(files[1], bytes: 5))
        precondition(!manager.reserveLibroBytes(files[1], bytes: 6))
        precondition(status() == "failed")
        print("PASS missing part plus persisted in-flight high-water reservation stays bounded")
        // A retry gets a new attempt identity; callbacks from the failed attempt cannot
        // reserve or publish into it, and the new attempt can publish at the exact limit.
        try seed([-1, -1])
        manager.mutateJobs { jobs in
            jobs["book"]!.attemptId = "retry"
            jobs["book"]!.files = [info(a, attempt: "retry"), info(b, attempt: "retry")]
        }
        precondition(!manager.reserveLibroBytes(files[0], bytes: 12))
        for (file, size) in zip([info(a, attempt: "retry"), info(b, attempt: "retry")], [7, 5]) {
            let incoming = root.appendingPathComponent("incoming")
            try Data(repeating: 1, count: size).write(to: incoming)
            try manager.publishLibroPart(file, location: incoming, bytes: Int64(size))
        }
        precondition(status() == "completed")
        print("PASS new attempt publishes while stale attempt is rejected")
        // A job this build cannot decode is kept, and so are the readable jobs beside
        // it, instead of one bad record wiping every queued download.
        try seed([-1, -1])
        var raw = try JSONSerialization.jsonObject(with: defaults.data(forKey: "operalibre.background-download-jobs")!) as! [String: Any]
        raw["future"] = ["title": "from another version"]
        defaults.set(try JSONSerialization.data(withJSONObject: raw), forKey: "operalibre.background-download-jobs")
        precondition(manager.mutateJobs { jobs -> Bool in
            jobs["control"]!.state = "queued"
            return jobs["book"] != nil && jobs["future"] == nil
        })
        let kept = try JSONSerialization.jsonObject(with: defaults.data(forKey: "operalibre.background-download-jobs")!) as! [String: Any]
        precondition(kept["future"] as? [String: String] == ["title": "from another version"])
        precondition(manager.mutateJobs { $0["control"]!.state } == "queued")
        print("PASS unreadable job is preserved with the readable jobs")
        // A server file that finishes after its job was cancelled or replaced is not
        // moved into place, and its temporary file is removed.
        let track = root.appendingPathComponent("server-track")
        func serverInfo(attempt: String) -> StoredBackgroundTask {
            StoredBackgroundTask(jobId: "server", attemptId: attempt, source: "https://books.example/api/books/1/tracks/0/stream?token=t", allowedOrigin: "https://books.example:443", allowedBasePath: "", destination: track.absoluteString, label: "track", required: true)
        }
        func seedServer(attempt: String) {
            manager.mutateJobs { jobs in
                jobs["server"] = StoredBackgroundJob(title: "server fixture", attemptId: attempt, state: "running", total: 1, requiredTotal: 1, completed: 0, completedRequired: 0, handledTaskIds: [], errors: [], files: [serverInfo(attempt: attempt)])
            }
        }
        func finishServer(_ info: StoredBackgroundTask) -> (published: Bool, incoming: URL) {
            let incoming = root.appendingPathComponent("incoming-" + UUID().uuidString)
            try! Data([1, 2]).write(to: incoming)
            do { try manager.publishServerFile(info, location: incoming); return (true, incoming) } catch { return (false, incoming) }
        }
        seedServer(attempt: "live")
        precondition(finishServer(serverInfo(attempt: "live")).published)
        precondition(FileManager.default.fileExists(atPath: track.path))
        let cancelled = DispatchSemaphore(value: 0)
        manager.cancel(jobId: "server") { cancelled.signal() }
        precondition(cancelled.wait(timeout: .now() + 5) == .success)
        precondition(!FileManager.default.fileExists(atPath: track.path))
        let late = finishServer(serverInfo(attempt: "live"))
        precondition(!late.published && !FileManager.default.fileExists(atPath: track.path))
        precondition(!FileManager.default.fileExists(atPath: late.incoming.path))
        seedServer(attempt: "retry")
        let stale = finishServer(serverInfo(attempt: "live"))
        precondition(!stale.published && !FileManager.default.fileExists(atPath: track.path))
        precondition(!FileManager.default.fileExists(atPath: stale.incoming.path))
        precondition(finishServer(serverInfo(attempt: "retry")).published)
        print("PASS server file finishing after cancel or replacement is discarded")
        // A status read for a job that does not exist fails and leaves every stored job as it was.
        func storedJobs() throws -> NSDictionary {
            let data = defaults.data(forKey: "operalibre.background-download-jobs")!
            return try JSONSerialization.jsonObject(with: data) as! NSDictionary
        }
        let before = try storedJobs()
        let missing = DispatchSemaphore(value: 0)
        var missingResult: Result<(String, Double, String?), Error>?
        manager.status(jobId: "missing") { result in
            missingResult = result
            missing.signal()
        }
        precondition(missing.wait(timeout: .now() + 5) == .success)
        if case .success = missingResult! { preconditionFailure("an unknown job must not report a state") }
        let after = try storedJobs()
        precondition(after.isEqual(before))
        print("PASS an unknown job is not found and stored jobs are untouched")
        // A finished file forgets its media-token URL, a completed job forgets
        // every one, and a completed book download's record goes at the next
        // process start. Failed jobs, device-provider jobs and jobs without a
        // file list stay, and so does everything when the session merely wakes.
        let first = root.appendingPathComponent("tidy-1")
        let second = root.appendingPathComponent("tidy-2")
        func tidyInfo(_ path: URL) -> StoredBackgroundTask {
            StoredBackgroundTask(jobId: "tidy", attemptId: "tidy", source: "https://books.example/api/books/2/tracks/\(path.lastPathComponent)/stream?token=secret", allowedOrigin: "https://books.example:443", allowedBasePath: "", destination: path.absoluteString, label: path.lastPathComponent, required: true)
        }
        manager.mutateJobs { jobs in
            jobs["tidy"] = StoredBackgroundJob(title: "tidy", attemptId: "tidy", state: "running", total: 2, requiredTotal: 2, completed: 0, completedRequired: 0, handledTaskIds: [], errors: [], files: [tidyInfo(first), tidyInfo(second)])
        }
        func finish(_ info: StoredBackgroundTask) throws {
            let incoming = root.appendingPathComponent("incoming-" + UUID().uuidString)
            try Data([1]).write(to: incoming)
            try manager.publishServerFile(info, location: incoming)
            manager.record(URLSession.shared.downloadTask(with: URL(string: info.source!)!), info: info, succeeded: true)
        }
        func tidy() -> StoredBackgroundJob? { manager.mutateJobs { $0["tidy"] } }
        try finish(tidyInfo(first))
        precondition(tidy()!.files!.map(\.source) == [nil, tidyInfo(second).source])
        precondition(tidy()!.state == "running")

        // Enqueueing the same book again, with a fresh token, neither restores the
        // finished file's URL nor counts as a changed file list.
        var renewed = tidyInfo(first)
        renewed.source = renewed.source!.replacingOccurrences(of: "secret", with: "renewed")
        try manager.enqueue(jobId: "tidy", title: "tidy", allowlist: BackgroundDownloadAllowlist(origin: "https://books.example:443", basePath: ""),
            files: [renewed, tidyInfo(second)].map { BackgroundDownloadFile(source: URL(string: $0.source!)!, destination: URL(string: $0.destination)!, label: $0.label, required: true) })
        precondition(tidy()!.files!.map(\.source) == [nil, tidyInfo(second).source])
        precondition(tidy()!.completed == 1 && tidy()!.precountedDestinations == nil)

        try finish(tidyInfo(second))
        precondition(tidy()!.state == "completed" && tidy()!.files!.allSatisfy { $0.source == nil })
        try Data([1]).write(to: URL(string: files[0].destination)!)
        manager.mutateJobs { jobs in
            jobs["failed"] = StoredBackgroundJob(title: "failed", state: "failed", total: 1, requiredTotal: 1, completed: 1, completedRequired: 0, handledTaskIds: [], errors: ["Could not download a."], files: [tidyInfo(root.appendingPathComponent("never-arrived"))])
            jobs["device"] = StoredBackgroundJob(title: "device", attemptId: files[0].attemptId, state: "completed", total: 1, requiredTotal: 1, completed: 1, completedRequired: 1, handledTaskIds: [], errors: [], files: [files[0]])
        }
        manager.prepare()
        precondition(tidy() != nil, "waking for session events keeps completed jobs")
        func tidyStatus() -> String? {
            let done = DispatchSemaphore(value: 0)
            var state: String?
            manager.status(jobId: "tidy") { state = try? $0.get().0; done.signal() }
            precondition(done.wait(timeout: .now() + 5) == .success)
            return state
        }
        precondition(tidyStatus() == "completed")
        precondition(tidyStatus() == "completed", "repeated reads in the same run still find the job")
        manager.prepareAfterLaunch()
        precondition(tidy() == nil)
        precondition(manager.mutateJobs { $0["failed"]?.state } == "failed")
        precondition(manager.mutateJobs { $0["device"]?.state } == "completed", "the web layer still has to import a device download")
        precondition(manager.mutateJobs { $0["control"] } != nil)
        print("PASS finished files drop their URLs and completed book downloads are pruned at launch")

        // A completed job stored by an earlier build, with its URLs and without
        // the reported flag, still decodes and is tidied on its first read.
        let legacy: [String: Any] = ["title": "legacy", "attemptId": "old", "state": "completed", "total": 1, "requiredTotal": 1,
            "completed": 1, "completedRequired": 1, "handledTaskIds": [7], "errors": [String](), "enqueuedAt": 1.0,
            "files": [["jobId": "tidy", "attemptId": "old", "source": tidyInfo(first).source!, "allowedOrigin": "https://books.example:443",
                       "allowedBasePath": "", "destination": first.absoluteString, "label": "tidy-1", "required": true]]]
        // Recovery passes from the launches above run on the session's queue; a
        // status read queues behind them, so none can tidy the record early.
        let drained = DispatchSemaphore(value: 0)
        manager.status(jobId: "control") { _ in drained.signal() }
        precondition(drained.wait(timeout: .now() + 5) == .success)
        var stored = try JSONSerialization.jsonObject(with: defaults.data(forKey: "operalibre.background-download-jobs")!) as! [String: Any]
        stored["tidy"] = legacy
        defaults.set(try JSONSerialization.data(withJSONObject: stored), forKey: "operalibre.background-download-jobs")
        let decoded = StoredRecordMap<StoredBackgroundJob>(decoding: defaults.data(forKey: "operalibre.background-download-jobs")).records["tidy"]
        precondition(decoded?.files?.first?.source == tidyInfo(first).source)
        precondition(tidyStatus() == "completed")
        precondition(tidy()!.files!.allSatisfy { $0.source == nil })
        print("PASS a completed job from an earlier build decodes and is tidied")
    }
}
