import Foundation
import Capacitor

private enum DownloadError: LocalizedError {
    case invalidFiles
    case invalidDestination
    case jobNotFound

    var errorDescription: String? {
        switch self {
        case .invalidFiles: return "At least one file is required."
        case .invalidDestination: return "A download destination is invalid."
        case .jobNotFound: return "The background download was not found."
        }
    }
}

fileprivate struct BackgroundDownloadFile {
    let source: URL
    let destination: URL
    let label: String
    let required: Bool
}

private struct StoredBackgroundTask: Codable {
    let jobId: String
    var attemptId: String? = nil
    let source: String?
    let allowedOrigin: String?
    let allowedBasePath: String?
    let destination: String
    let label: String
    let required: Bool

    var allowlist: BackgroundDownloadAllowlist? {
        guard let allowedOrigin else { return nil }
        return BackgroundDownloadAllowlist(origin: allowedOrigin, basePath: allowedBasePath ?? "")
    }
}

private struct StoredBackgroundJob: Codable {
    var title: String
    var attemptId: String? = nil
    var byteBudget: BackgroundBookByteBudget? = nil
    var byteBudgetExceeded: Bool? = nil
    var state: String
    var total: Int
    var requiredTotal: Int
    var completed: Int
    var completedRequired: Int
    var handledTaskIds: [Int]
    var errors: [String]
    var enqueuedAt: Double?
    var files: [StoredBackgroundTask]?
    var precountedDestinations: [String]?
}

final class BackgroundDownloadManager: NSObject, URLSessionDownloadDelegate {
    static let shared = BackgroundDownloadManager()
    static let sessionIdentifier = "com.operalibre.mobile.offline-downloads"

    private let jobsKey = "operalibre.background-download-jobs"
    private let lock = NSLock()
    private let delegateQueue: OperationQueue = {
        let queue = OperationQueue()
        queue.name = "OperaLibre background downloads"
        queue.maxConcurrentOperationCount = 1
        return queue
    }()
    private var completionHandler: (() -> Void)?
    private lazy var session: URLSession = {
        let configuration = URLSessionConfiguration.background(withIdentifier: Self.sessionIdentifier)
        configuration.sessionSendsLaunchEvents = true
        configuration.isDiscretionary = false
        configuration.waitsForConnectivity = true
        configuration.allowsCellularAccess = true
        configuration.timeoutIntervalForRequest = 600
        configuration.timeoutIntervalForResource = 7 * 24 * 60 * 60
        configuration.httpMaximumConnectionsPerHost = 2
        return URLSession(configuration: configuration, delegate: self, delegateQueue: delegateQueue)
    }()

    private var resumeDataDirectory: URL? {
        guard let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first else {
            return nil
        }
        let dir = caches.appendingPathComponent("BackgroundDownloadResume", isDirectory: true)
        if !FileManager.default.fileExists(atPath: dir.path) {
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        }
        return dir
    }

    private func resumeDataURL(for destination: String, source: String) -> URL? {
        guard let dir = resumeDataDirectory else { return nil }
        let key = "\(destination)\n\(source)"
        let hash = key.unicodeScalars.reduce(UInt64(14695981039346656037)) { hash, scalar in
            (hash ^ UInt64(scalar.value)) &* 1099511628211
        }
        return dir.appendingPathComponent("\(String(hash, radix: 16)).resume")
    }

    private func clearResumeData(for info: StoredBackgroundTask) {
        guard let source = info.source, let url = resumeDataURL(for: info.destination, source: source) else {
            return
        }
        try? FileManager.default.removeItem(at: url)
    }

    private func makeDownloadTask(source: URL, destination: String) -> URLSessionDownloadTask {
        if let resumeURL = resumeDataURL(for: destination, source: source.absoluteString),
           let resumeData = try? Data(contentsOf: resumeURL),
           !resumeData.isEmpty
        {
            try? FileManager.default.removeItem(at: resumeURL)
            return session.downloadTask(withResumeData: resumeData)
        }
        return session.downloadTask(with: source)
    }

    func prepare() {
        _ = session
        recoverAndStartNextJob()
    }

    fileprivate func enqueue(
        jobId: String,
        title: String,
        allowlist: BackgroundDownloadAllowlist,
        files: [BackgroundDownloadFile]
    ) throws {
        guard !files.isEmpty else { throw DownloadError.invalidFiles }
        for file in files {
            _ = try validatedBackgroundMediaSource(file.source, allowedBy: allowlist)
            _ = try validatedBackgroundMediaDestination(file.destination)
        }
        var descriptions = files.map { file in
            StoredBackgroundTask(
                jobId: jobId,
                source: file.source.absoluteString,
                allowedOrigin: allowlist.origin,
                allowedBasePath: allowlist.basePath,
                destination: file.destination.absoluteString,
                label: file.label,
                required: file.required
            )
        }
        let existingDestinations = Set(descriptions.filter(retainedFileExists).map(\.destination))
        if allowlist.origin == "libro-device" {
            var budget = BackgroundBookByteBudget()
            let retained = retainedLibroBytes(descriptions)
            guard budget.reserve(destination: "", bytes: 0, retained: retained) else { throw DownloadError.invalidFiles }
        }
        let requiredTotal = descriptions.filter(\.required).count
        let diskProgress = completedBackgroundDownloadCounts(
            files: descriptions.map { (destination: $0.destination, required: $0.required) },
            existingDestinations: existingDestinations
        )
        var alreadyScheduled = Set<String>()
        var replacedFiles = false
        let enqueueResult = mutateJobs { jobs -> (createTasks: Bool, shouldStart: Bool, shouldRecover: Bool) in
            if var existing = jobs[jobId], existing.state == "running" || existing.state == "queued" {
                descriptions = descriptions.map { var info = $0; info.attemptId = existing.attemptId; return info }
                let previousFiles = existing.files ?? []
                alreadyScheduled = Set(previousFiles.map(\.destination))
                let fileListChanged = previousFiles.count != descriptions.count
                    || zip(previousFiles, descriptions).contains { pair in
                        pair.0.destination != pair.1.destination
                            || pair.0.source != pair.1.source
                            || pair.0.required != pair.1.required
                    }
                replacedFiles = fileListChanged
                let added = descriptions.filter {
                    !alreadyScheduled.contains($0.destination) && !existingDestinations.contains($0.destination)
                }
                existing.files = descriptions
                existing.total = descriptions.count
                existing.requiredTotal = requiredTotal
                if fileListChanged {
                    existing.completed = diskProgress.completed
                    existing.completedRequired = diskProgress.completedRequired
                    existing.errors = []
                    existing.precountedDestinations = Array(existingDestinations)
                }
                existing.enqueuedAt = existing.enqueuedAt ?? Date().timeIntervalSince1970
                reconcileFiles(in: &existing)
                jobs[jobId] = existing
                let completed = existing.state == "completed"
                return (!added.isEmpty && (existing.state == "running" || existing.state == "queued"), existing.state == "running", completed || existing.byteBudgetExceeded == true)
            }
            let attemptId = UUID().uuidString
            descriptions = descriptions.map { var info = $0; info.attemptId = attemptId; return info }
            let shouldStart = !jobs.values.contains { $0.state == "running" }
            let alreadyComplete = existingDestinations.count == descriptions.count
            jobs[jobId] = StoredBackgroundJob(
                title: title,
                attemptId: attemptId,
                state: alreadyComplete ? "completed" : shouldStart ? "running" : "queued",
                total: files.count,
                requiredTotal: requiredTotal,
                completed: diskProgress.completed,
                completedRequired: diskProgress.completedRequired,
                handledTaskIds: [],
                errors: [],
                enqueuedAt: Date().timeIntervalSince1970,
                files: descriptions,
                precountedDestinations: nil
            )
            return (!alreadyComplete, shouldStart, alreadyComplete)
        }
        if !enqueueResult.createTasks {
            if enqueueResult.shouldRecover || replacedFiles { recoverAndStartNextJob() }
            return
        }

        for (file, description) in zip(files, descriptions) {
            if existingDestinations.contains(description.destination)
                || alreadyScheduled.contains(description.destination) { continue }
            let destination = try validatedBackgroundMediaDestination(file.destination)
            try FileManager.default.createDirectory(
                at: destination.deletingLastPathComponent(),
                withIntermediateDirectories: true
            )
            let task = makeDownloadTask(source: file.source, destination: description.destination)
            task.taskDescription = String(data: try JSONEncoder().encode(description), encoding: .utf8)
            task.priority = file.required ? URLSessionTask.highPriority : URLSessionTask.lowPriority
            if enqueueResult.shouldStart {
                task.resume()
            }
        }
        recoverAndStartNextJob()
    }

    func activeJobIds() -> [String] {
        lock.lock()
        defer { lock.unlock() }
        let jobs = StoredRecordMap<StoredBackgroundJob>(decoding: UserDefaults.standard.data(forKey: jobsKey))
        return jobs.records.compactMap { id, job in
            job.state == "queued" || job.state == "running" ? id : nil
        }
    }

    func status(jobId: String, completion: @escaping (Result<(String, Double, String?), Error>) -> Void) {
        session.getAllTasks { tasks in
            var shouldRecover = false
            let jobTasks = tasks.filter { self.taskInfo($0)?.jobId == jobId }
            guard let job = self.mutateJobs({ jobs -> StoredBackgroundJob? in
                guard var job = jobs[jobId] else { return nil }
                if job.files?.isEmpty != false {
                    let recoveredFiles = jobTasks.compactMap(self.taskInfo)
                    if !recoveredFiles.isEmpty { job.files = recoveredFiles }
                }
                self.reconcileFiles(in: &job)
                if job.state == "running" && jobTasks.isEmpty {
                    if job.files?.isEmpty == false {
                        job.state = "queued"
                        job.errors = []
                    } else {
                        job.state = "failed"
                        job.errors = ["This download was interrupted. Tap Download to retry."]
                    }
                    shouldRecover = true
                }
                jobs[jobId] = job
                return job
            }) else {
                completion(.failure(DownloadError.jobNotFound))
                return
            }
            if job.state == "completed" || job.byteBudgetExceeded == true {
                for task in jobTasks { task.cancel() }
                if job.byteBudgetExceeded == true { shouldRecover = true }
            }
            if shouldRecover {
                self.recoverAndStartNextJob()
            }
            let handled = Set(job.handledTaskIds)
            let activeRequiredProgress = jobTasks.reduce(0.0) { partial, task in
                guard
                    !handled.contains(task.taskIdentifier),
                    let info = self.taskInfo(task),
                    info.required,
                    task.countOfBytesExpectedToReceive > 0
                else { return partial }
                return partial + min(1, Double(task.countOfBytesReceived) / Double(task.countOfBytesExpectedToReceive))
            }
            let fraction = job.requiredTotal == 0
                ? 1
                : min(1, (Double(job.completedRequired) + activeRequiredProgress) / Double(job.requiredTotal))
            completion(.success((job.state, fraction, job.errors.first)))
        }
    }

    func cancel(jobId: String, completion: @escaping () -> Void) {
        session.getAllTasks { tasks in
            let jobTasks = tasks.filter { self.taskInfo($0)?.jobId == jobId }
            let files = self.mutateJobs { jobs -> [StoredBackgroundTask] in
                let files = jobs[jobId]?.files ?? jobTasks.compactMap(self.taskInfo)
                jobs.removeValue(forKey: jobId)
                return files
            }
            for task in jobTasks { task.cancel() }
            for file in files {
                self.clearResumeData(for: file)
                guard
                    let value = URL(string: file.destination),
                    let destination = try? validatedBackgroundMediaDestination(value)
                else { continue }
                try? FileManager.default.removeItem(at: destination)
            }
            self.recoverAndStartNextJob()
            completion()
        }
    }

    func handleEvents(identifier: String, completionHandler: @escaping () -> Void) {
        guard identifier == Self.sessionIdentifier else {
            completionHandler()
            return
        }
        self.completionHandler = completionHandler
        prepare()
    }

    func urlSession(
        _ session: URLSession,
        downloadTask: URLSessionDownloadTask,
        didFinishDownloadingTo location: URL
    ) {
        guard let info = taskInfo(downloadTask) else { return }
        clearResumeData(for: info)
        guard let response = downloadTask.response as? HTTPURLResponse, (200..<300).contains(response.statusCode) else {
            record(downloadTask, info: info, succeeded: false)
            return
        }
        do {
            if info.allowedOrigin == "libro-device" {
                let size = (try FileManager.default.attributesOfItem(atPath: location.path)[.size] as? NSNumber)?.int64Value ?? 0
                guard let finalURL = response.url, isLibroDownloadURL(finalURL),
                      size > 0, size <= maximumBackgroundDownloadBytes,
                      response.expectedContentLength < 0 || size == response.expectedContentLength else { throw DownloadError.invalidFiles }
                try publishLibroPart(info, location: location, bytes: size)
                record(downloadTask, info: info, succeeded: true)
                return
            }
            try publishServerFile(info, location: location)
            record(downloadTask, info: info, succeeded: true)
        } catch {
            record(downloadTask, info: info, succeeded: false)
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        guard let info = taskInfo(task), let error else { return }
        let nsError = error as NSError
        // A user cancel drops the resume data; a task the system cancelled in
        // the background (app quit, low storage) reports the same code with a
        // reason key and should resume later.
        let systemCancelled = nsError.userInfo[NSURLErrorBackgroundTaskCancelledReasonKey] != nil
        if nsError.code != NSURLErrorCancelled || systemCancelled,
           let resumeData = nsError.userInfo[NSURLSessionDownloadTaskResumeData] as? Data,
           !resumeData.isEmpty,
           let source = info.source,
           let resumeURL = resumeDataURL(for: info.destination, source: source)
        {
            try? resumeData.write(to: resumeURL, options: .atomic)
        }
        record(task, info: info, succeeded: false)
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        guard
            let info = taskInfo(task),
            let originalValue = info.source,
            let original = URL(string: originalValue),
            let redirected = request.url,
            let allowlist = info.allowlist,
            (try? validatedBackgroundMediaSource(original, allowedBy: allowlist)) != nil,
            (try? validatedBackgroundMediaSource(redirected, allowedBy: allowlist)) != nil
        else {
            completionHandler(nil)
            return
        }
        completionHandler(request)
    }

    func urlSession(
        _ session: URLSession,
        downloadTask: URLSessionDownloadTask,
        didWriteData bytesWritten: Int64,
        totalBytesWritten: Int64,
        totalBytesExpectedToWrite: Int64
    ) {
        if totalBytesWritten > maximumBackgroundDownloadBytes {
            downloadTask.cancel()
        }
        if let info = taskInfo(downloadTask), info.allowedOrigin == "libro-device",
           !reserveLibroBytes(info, bytes: max(totalBytesWritten, totalBytesExpectedToWrite)) {
            downloadTask.cancel()
            stopOversizedLibroJob(info)
        }
        if taskInfo(downloadTask)?.allowedOrigin == "libro-device",
           let root = try? backgroundOfflineMediaRoot(),
           let free = (try? FileManager.default.attributesOfFileSystem(forPath: root.path)[.systemFreeSize]) as? NSNumber,
           free.int64Value < 256 * 1024 * 1024 {
            downloadTask.cancel()
        }
    }

    func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
        guard let handler = completionHandler else { return }
        completionHandler = nil
        DispatchQueue.main.async(execute: handler)
    }

    private func taskInfo(_ task: URLSessionTask) -> StoredBackgroundTask? {
        guard let description = task.taskDescription, let data = description.data(using: .utf8) else { return nil }
        return try? JSONDecoder().decode(StoredBackgroundTask.self, from: data)
    }

    private func retainedFileExists(_ info: StoredBackgroundTask) -> Bool {
        guard let value = URL(string: info.destination),
              let file = try? validatedBackgroundMediaDestination(value) else { return false }
        return (try? file.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true
    }

    private func retainedLibroBytes(_ files: [StoredBackgroundTask]) -> [String: Int64] {
        var retained: [String: Int64] = [:]
        for info in files {
            guard let value = URL(string: info.destination),
                  let path = try? validatedBackgroundMediaDestination(value) else { continue }
            retained[info.destination] = (try? FileManager.default.attributesOfItem(atPath: path.path)[.size] as? NSNumber)?.int64Value ?? 0
        }
        return retained
    }

    private func publishLibroPart(_ info: StoredBackgroundTask, location: URL, bytes: Int64) throws {
        let result: Result<Void, Error> = mutateJobs { jobs in
            guard var job = jobs[info.jobId], job.attemptId == info.attemptId,
                  job.files?.contains(where: { $0.destination == info.destination && $0.source == info.source }) == true,
                  job.state == "running" || job.state == "queued" else { return .failure(DownloadError.jobNotFound) }
            var budget = job.byteBudget ?? BackgroundBookByteBudget()
            guard budget.reserve(destination: info.destination, bytes: bytes, retained: retainedLibroBytes(job.files ?? [])) else {
                job.byteBudgetExceeded = true
                job.state = "failed"
                job.errors = ["The book exceeds the 25 GiB download limit."]
                jobs[info.jobId] = job
                return .failure(DownloadError.invalidFiles)
            }
            do {
                guard let value = URL(string: info.destination) else { throw DownloadError.invalidDestination }
                let destination = try validatedBackgroundMediaDestination(value)
                try FileManager.default.createDirectory(at: destination.deletingLastPathComponent(), withIntermediateDirectories: true)
                if FileManager.default.fileExists(atPath: destination.path) { try FileManager.default.removeItem(at: destination) }
                try FileManager.default.moveItem(at: location, to: destination)
                job.byteBudget = budget
                jobs[info.jobId] = job
                return .success(())
            } catch { return .failure(error) }
        }
        do { try result.get() }
        catch { stopOversizedLibroJob(info); throw error }
    }

    private func publishServerFile(_ info: StoredBackgroundTask, location: URL) throws {
        let result: Result<Void, Error> = mutateJobs { jobs in
            guard let job = jobs[info.jobId], job.attemptId == info.attemptId,
                  job.files?.contains(where: { $0.destination == info.destination }) != false,
                  job.state == "running" || job.state == "queued" else { return .failure(DownloadError.jobNotFound) }
            do {
                guard let value = URL(string: info.destination) else { throw DownloadError.invalidDestination }
                let destination = try validatedBackgroundMediaDestination(value)
                try FileManager.default.createDirectory(at: destination.deletingLastPathComponent(), withIntermediateDirectories: true)
                if FileManager.default.fileExists(atPath: destination.path) { try FileManager.default.removeItem(at: destination) }
                try FileManager.default.moveItem(at: location, to: destination)
                return .success(())
            } catch { return .failure(error) }
        }
        if case .failure = result { try? FileManager.default.removeItem(at: location) }
        try result.get()
    }

    private func reserveLibroBytes(_ info: StoredBackgroundTask, bytes: Int64) -> Bool {
        mutateJobs { jobs in
            guard var job = jobs[info.jobId], job.attemptId == info.attemptId,
                  job.files?.contains(where: { $0.destination == info.destination && $0.source == info.source }) == true,
                  job.state == "running" || job.state == "queued" else { return false }
            var budget = job.byteBudget ?? BackgroundBookByteBudget()
            let accepted = budget.reserve(destination: info.destination, bytes: bytes, retained: retainedLibroBytes(job.files ?? []))
            job.byteBudget = budget
            if !accepted { job.byteBudgetExceeded = true; job.state = "failed"; job.errors = ["The book exceeds the 25 GiB download limit."] }
            jobs[info.jobId] = job
            return accepted
        }
    }

    private func stopOversizedLibroJob(_ info: StoredBackgroundTask) {
        session.getAllTasks { tasks in
            self.mutateJobs { jobs in
                guard var job = jobs[info.jobId], job.attemptId == info.attemptId, job.byteBudgetExceeded == true else { return }
                for task in tasks {
                    if let stored = self.taskInfo(task), stored.jobId == info.jobId, stored.attemptId == info.attemptId { task.cancel() }
                }
                self.failLibroBudget(in: &job)
                jobs[info.jobId] = job
            }
            self.recoverAndStartNextJob()
        }
    }

    private func record(_ task: URLSessionTask, info: StoredBackgroundTask, succeeded: Bool) {
        let finishedState = mutateJobs { jobs -> String? in
            guard
                var job = jobs[info.jobId],
                job.attemptId == info.attemptId,
                job.state != "completed",
                job.byteBudgetExceeded != true,
                !job.handledTaskIds.contains(task.taskIdentifier),
                job.files?.contains(where: { $0.destination == info.destination && (info.allowedOrigin != "libro-device" || $0.source == info.source) }) != false
            else { return nil }
            job.handledTaskIds.append(task.taskIdentifier)
            let wasPrecounted = job.precountedDestinations?.contains(info.destination) == true
            job.precountedDestinations?.removeAll { $0 == info.destination }
            if !wasPrecounted { job.completed += 1 }
            if info.required && !wasPrecounted {
                if succeeded {
                    job.completedRequired += 1
                } else {
                    job.errors.append("Could not download \(info.label).")
                }
            }
            if job.completed >= job.total {
                job.state = job.errors.isEmpty ? "completed" : "failed"
                reconcileFiles(in: &job)
            }
            jobs[info.jobId] = job
            return job.state
        }
        if finishedState == "completed" || finishedState == "failed" {
            recoverAndStartNextJob()
        }
    }

    private func failLibroBudget(in job: inout StoredBackgroundJob) {
        job.byteBudgetExceeded = true
        job.state = "failed"
        job.errors = ["The book exceeds the 25 GiB download limit."]
        for file in job.files ?? [] {
            clearResumeData(for: file)
            guard let value = URL(string: file.destination),
                  let path = try? validatedBackgroundMediaDestination(value) else { continue }
            try? FileManager.default.removeItem(at: path)
        }
    }

    private func reconcileFiles(in job: inout StoredBackgroundJob) {
        let files = job.files ?? []
        if files.contains(where: { $0.allowedOrigin == "libro-device" }) {
            var budget = job.byteBudget ?? BackgroundBookByteBudget()
            guard job.byteBudgetExceeded != true,
                  budget.reserve(destination: "", bytes: 0, retained: retainedLibroBytes(files)) else {
                failLibroBudget(in: &job)
                return
            }
            job.byteBudget = budget
        }
        let existing = files.filter(retainedFileExists)
        let requiredOnDisk = existing.filter(\.required).count
        if job.state == "completed" && requiredOnDisk < job.requiredTotal {
            job.completed = existing.count
            job.state = "failed"
            job.errors = ["A required download file is missing. Tap Download to retry."]
        } else if !files.isEmpty && existing.count == job.total && requiredOnDisk == job.requiredTotal {
            job.completed = existing.count
            job.state = "completed"
            job.errors = []
        }
        job.completedRequired = requiredOnDisk
    }

    private func recoverAndStartNextJob() {
        session.getAllTasks { tasks in
            var tasksByJob: [String: [URLSessionTask]] = [:]
            for task in tasks {
                guard
                    let info = self.taskInfo(task),
                    let sourceValue = info.source,
                    let source = URL(string: sourceValue),
                    let allowlist = info.allowlist,
                    (try? validatedBackgroundMediaSource(source, allowedBy: allowlist)) != nil,
                    let destination = URL(string: info.destination),
                    (try? validatedBackgroundMediaDestination(destination)) != nil
                else {
                    task.cancel()
                    continue
                }
                tasksByJob[info.jobId, default: []].append(task)
            }
            var tasksToCancel: [URLSessionTask] = []
            let tasksToResume = self.mutateJobs { jobs -> [URLSessionTask] in
                for jobId in Array(jobs.keys) {
                    guard var job = jobs[jobId] else { continue }
                    if job.files?.isEmpty != false {
                        let recoveredFiles = (tasksByJob[jobId] ?? []).compactMap(self.taskInfo)
                        if !recoveredFiles.isEmpty { job.files = recoveredFiles }
                    }
                    self.reconcileFiles(in: &job)
                    if job.state == "completed" || job.byteBudgetExceeded == true {
                        tasksToCancel.append(contentsOf: tasksByJob[jobId] ?? [])
                    }
                    if job.state == "running" && tasksByJob[jobId, default: []].isEmpty {
                        if job.files?.isEmpty == false {
                            job.state = "queued"
                            job.errors = []
                        } else {
                            job.state = "failed"
                            job.errors = ["This download was interrupted. Tap Download to retry."]
                        }
                    }
                    jobs[jobId] = job
                }

                let runningJobId = jobs.first { jobId, job in
                    job.state == "running" && !(tasksByJob[jobId] ?? []).isEmpty
                }?.key
                if let runningJobId {
                    return (tasksByJob[runningJobId] ?? []).filter { $0.state == .suspended }
                }

                guard let next = jobs
                    .filter({ $0.value.state == "queued" })
                    .min(by: {
                        ($0.value.enqueuedAt ?? 0, $0.key) < ($1.value.enqueuedAt ?? 0, $1.key)
                    })
                else { return [] }

                let jobId = next.key
                var job = next.value
                job.state = "running"
                job.errors = []
                var queuedTasks = tasksByJob[jobId] ?? []
                if queuedTasks.isEmpty, let files = job.files {
                    let existingFiles = files.filter(self.retainedFileExists)
                    job.completed = existingFiles.count
                    job.completedRequired = existingFiles.filter(\.required).count
                    job.handledTaskIds = []
                    job.precountedDestinations = nil
                    for info in files where !existingFiles.contains(where: { $0.destination == info.destination }) {
                        guard
                            let sourceValue = info.source,
                            let sourceValue = URL(string: sourceValue),
                            let allowlist = info.allowlist,
                            let source = try? validatedBackgroundMediaSource(
                                sourceValue,
                                allowedBy: allowlist
                            )
                        else {
                            if info.required { job.errors.append("Could not restart \(info.label).") }
                            continue
                        }
                        let task = self.makeDownloadTask(source: source, destination: info.destination)
                        task.taskDescription = String(data: (try? JSONEncoder().encode(info)) ?? Data(), encoding: .utf8)
                        task.priority = info.required ? URLSessionTask.highPriority : URLSessionTask.lowPriority
                        queuedTasks.append(task)
                    }
                }
                jobs[jobId] = job
                return queuedTasks
            }
            for task in tasksToCancel {
                task.cancel()
            }
            for task in tasksToResume {
                if !tasksToCancel.contains(where: { $0.taskIdentifier == task.taskIdentifier }) {
                    task.resume()
                }
            }
        }
    }

    private func mutateJobs<T>(_ mutation: (inout [String: StoredBackgroundJob]) -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        var jobs = StoredRecordMap<StoredBackgroundJob>(decoding: UserDefaults.standard.data(forKey: jobsKey))
        let result = mutation(&jobs.records)
        if let data = jobs.encoded() {
            UserDefaults.standard.set(data, forKey: jobsKey)
        }
        return result
    }

}

@objc(BackgroundDownloadsPlugin)
public class BackgroundDownloadsPlugin: CAPPlugin, CAPBridgedPlugin {
    public let identifier = "BackgroundDownloadsPlugin"
    public let jsName = "BackgroundDownloads"
    public let pluginMethods: [CAPPluginMethod] = [
        CAPPluginMethod(name: "enqueueBook", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "getStatus", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "getActiveJobIds", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "cancelBook", returnType: CAPPluginReturnPromise)
    ]

    @objc func enqueueBook(_ call: CAPPluginCall) {
        guard
            let jobId = call.getString("jobId"),
            let title = call.getString("title"),
            let serverOriginValue = call.getString("serverOrigin"),
            let serverOriginUrl = URL(string: serverOriginValue),
            let serverAllowlist = BackgroundDownloadAllowlist(serverAddress: serverOriginUrl),
            let values = call.getArray("files", JSObject.self),
            !values.isEmpty
        else {
            call.reject("A job ID, title, and at least one file are required.")
            return
        }

        do {
            let allowlist = call.getString("provider") == "libro"
                ? BackgroundDownloadAllowlist(origin: "libro-device", basePath: "") : serverAllowlist
            let files = try values.map { value -> BackgroundDownloadFile in
                guard
                    let sourceValue = value["url"] as? String,
                    let sourceValue = URL(string: sourceValue),
                    let source = try? validatedBackgroundMediaSource(sourceValue, allowedBy: allowlist),
                    let destinationValue = value["path"] as? String,
                    let destinationValue = URL(string: destinationValue),
                    let destination = try? validatedBackgroundMediaDestination(destinationValue)
                else { throw PluginError.invalidFile }
                return BackgroundDownloadFile(
                    source: source,
                    destination: destination,
                    label: value["label"] as? String ?? "file",
                    required: value["required"] as? Bool ?? true
                )
            }
            try BackgroundDownloadManager.shared.enqueue(
                jobId: jobId,
                title: title,
                allowlist: allowlist,
                files: files
            )
            call.resolve()
        } catch {
            call.reject(error.localizedDescription)
        }
    }

    @objc func getStatus(_ call: CAPPluginCall) {
        guard let jobId = call.getString("jobId") else {
            call.reject("A job ID is required.")
            return
        }
        BackgroundDownloadManager.shared.status(jobId: jobId) { result in
            switch result {
            case .success(let status):
                var response: JSObject = ["state": status.0, "fraction": status.1]
                if let error = status.2 { response["error"] = error }
                call.resolve(response)
            case .failure(let error):
                call.reject(error.localizedDescription)
            }
        }
    }

    @objc func getActiveJobIds(_ call: CAPPluginCall) {
        call.resolve(["jobIds": BackgroundDownloadManager.shared.activeJobIds()])
    }

    @objc func cancelBook(_ call: CAPPluginCall) {
        guard let jobId = call.getString("jobId") else {
            call.reject("A job ID is required.")
            return
        }
        BackgroundDownloadManager.shared.cancel(jobId: jobId) {
            call.resolve()
        }
    }

    private enum PluginError: LocalizedError {
        case invalidFile

        var errorDescription: String? { "A background download file is invalid." }
    }
}
