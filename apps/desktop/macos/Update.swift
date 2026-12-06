import AppKit
import CryptoKit
import Darwin
import Foundation

private let component = "desktop"
private let bundleID = "com.operalibre.desktop"
private let files = FileManager.default

private struct UpdateError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

private struct Offer: Encodable {
    let version: String?
    let digest: String?
    let message: String
}

private final class HTTPSOnly: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _ session: URLSession, task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(request.url?.scheme == "https" ? request : nil)
    }
}

private let network = URLSession(configuration: .ephemeral, delegate: HTTPSOnly(), delegateQueue: nil)

private func version(_ value: String) -> [Int]? {
    let parts = value.split(separator: ".", omittingEmptySubsequences: false)
    let numbers = parts.compactMap { Int($0) }
    guard parts.count == 3, numbers.count == 3,
        zip(parts, numbers).allSatisfy({ $0.1 >= 0 && $0.0 == String($0.1) })
    else { return nil }
    return numbers
}

private func response(for url: URL) async throws -> (URLSession.AsyncBytes, URLResponse) {
    guard url.scheme == "https" else { throw UpdateError("Update downloads require HTTPS.") }
    let (bytes, response) = try await network.bytes(for: URLRequest(url: url, timeoutInterval: 30))
    guard let http = response as? HTTPURLResponse, http.statusCode == 200 else {
        throw UpdateError("The update server returned an unexpected response.")
    }
    return (bytes, response)
}

private func manifest(installed: [Int], roots: URL) async throws -> UpdateManifest {
    guard let builtIn = TrustedRoot.builtIn else { throw UpdateManifestError.untrusted }
    var root = builtIn.withSavedRotations(at: roots)
    var url = updateManifestURL
    for _ in 0..<8 {
        let (bytes, reply) = try await response(for: url)
        let body = try await readUpdateManifestBody(bytes, declaredLength: reply.expectedContentLength)
        let previous = root.version
        let manifest = try verifyUpdateManifest(body, root: &root)
        if root.version > previous { try root.saveRotations(to: roots) }

        let bridge = manifest.bridges?.first {
            ($0.component == nil || $0.component == component)
                && version($0.below).map { installed.lexicographicallyPrecedes($0) } == true
        }
        guard let next = manifest.redirect ?? bridge?.manifest else { return manifest }
        guard let nextURL = URL(string: next) else { throw UpdateManifestError.malformed }
        url = nextURL
    }
    throw UpdateError("The update manifest redirected too many times.")
}

private func desktopPackage(from manifest: UpdateManifest) -> UpdatePackage? {
    #if arch(arm64)
    let platform = "macos-arm64"
    #else
    let platform = "macos-x64"
    #endif
    return manifest.packages?.first { package in
        package.component == component && package.platform == platform && package.format == "zip"
            && version(package.version) != nil && URL(string: package.url)?.scheme == "https"
            && package.sha256.utf8.count == 64
            && package.sha256.utf8.allSatisfy { (48...57).contains($0) || (97...102).contains($0) }
            && (1...512 * 1024 * 1024).contains(package.size)
            && package.root == "OperaLibre Desktop.app"
    }
}

private func download(_ package: UpdatePackage, to archive: URL) async throws {
    guard let url = URL(string: package.url) else { throw UpdateManifestError.malformed }
    let (bytes, reply) = try await response(for: url)
    guard reply.expectedContentLength < 0 || reply.expectedContentLength == package.size else {
        throw UpdateError("The download size does not match the signed manifest.")
    }
    files.createFile(atPath: archive.path, contents: nil)
    let output = try FileHandle(forWritingTo: archive)
    defer { try? output.close() }
    var digest = SHA256()
    var count = 0
    var buffer = Data()
    for try await byte in bytes {
        guard count < package.size else {
            throw UpdateError("The download size does not match the signed manifest.")
        }
        count += 1
        buffer.append(byte)
        if buffer.count == 64 * 1024 {
            digest.update(data: buffer)
            try output.write(contentsOf: buffer)
            buffer.removeAll(keepingCapacity: true)
        }
    }
    digest.update(data: buffer)
    try output.write(contentsOf: buffer)
    let hex = digest.finalize().map { String(format: "%02x", $0) }.joined()
    guard count == package.size, hex == package.sha256 else {
        throw UpdateError("The download did not match the signed manifest.")
    }
}

private func run(_ executable: String, _ arguments: [String]) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = arguments
    process.standardOutput = FileHandle.nullDevice
    process.standardError = FileHandle.nullDevice
    try process.run()
    process.waitUntilExit()
    guard process.terminationStatus == 0 else {
        throw UpdateError("macOS could not prepare the update.")
    }
}

private func bundleVersion(_ location: URL) -> String? {
    guard let bundle = Bundle(url: location), bundle.bundleIdentifier == bundleID else { return nil }
    return bundle.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
}

private func install(_ package: UpdatePackage, over app: URL) async throws {
    let staging = try files.url(for: .itemReplacementDirectory, in: .userDomainMask,
        appropriateFor: app, create: true)
    defer { try? files.removeItem(at: staging) }
    let archive = staging.appendingPathComponent("update.zip")
    try await download(package, to: archive)
    try run("/usr/bin/ditto", ["-x", "-k", archive.path, staging.path])
    let candidate = staging.appendingPathComponent(package.root)
    guard try candidate.resourceValues(forKeys: [.isSymbolicLinkKey]).isSymbolicLink == false,
        bundleVersion(candidate) == package.version
    else { throw UpdateError("The download does not contain the expected OperaLibre Desktop app.") }
    try run("/usr/bin/codesign", ["--verify", "--deep", "--strict", candidate.path])
    guard renameatx_np(AT_FDCWD, candidate.path, AT_FDCWD, app.path, UInt32(RENAME_SWAP)) == 0 else {
        throw UpdateError("Could not replace the app. Move OperaLibre Desktop to a writable Applications folder and try again.")
    }
}

@main
private struct DesktopUpdater {
    static func main() async {
        do {
            let args = Array(CommandLine.arguments.dropFirst())
            guard args.count >= 2 else { throw UpdateManifestError.malformed }
            let app = URL(fileURLWithPath: args[1], isDirectory: true).resolvingSymlinksInPath()
            if args[0] == "relaunch", args.count == 3, let pid = Int32(args[2]), pid > 0 {
                let previous = NSRunningApplication(processIdentifier: pid)
                for _ in 0..<200 where previous?.isTerminated == false {
                    try await Task.sleep(for: .milliseconds(100))
                }
                guard previous?.isTerminated != false else {
                    throw UpdateError("OperaLibre Desktop is still running.")
                }
                let configuration = NSWorkspace.OpenConfiguration()
                configuration.createsNewApplicationInstance = true
                _ = try await NSWorkspace.shared.openApplication(at: app, configuration: configuration)
                return
            }
            let support = try files.url(for: .applicationSupportDirectory, in: .userDomainMask,
                appropriateFor: nil, create: true)
                .appendingPathComponent("OperaLibreDesktop")
            try files.createDirectory(at: support, withIntermediateDirectories: true)
            let lock = open(support.appendingPathComponent("updater.lock").path, O_CREAT | O_RDWR, 0o600)
            guard lock >= 0 else { throw UpdateError("Could not open the update lock.") }
            defer { close(lock) }
            guard flock(lock, LOCK_EX | LOCK_NB) == 0 else {
                throw UpdateError("Another update check or install is in progress.")
            }

            guard let installed = bundleVersion(app).flatMap(version) else {
                throw UpdateError("Run the installed OperaLibre Desktop app to check for updates.")
            }
            let manifest = try await manifest(installed: installed,
                roots: support.appendingPathComponent(acceptedRootsFileName))
            let offer = desktopPackage(from: manifest)
            let candidate = offer.flatMap { package in
                version(package.version).map { installed.lexicographicallyPrecedes($0) } == true ? package : nil
            }
            switch args[0] {
            case "check" where args.count == 2:
                let status = Offer(version: candidate?.version, digest: candidate?.sha256,
                    message: offer == nil
                        ? manifest.notice?.message ?? "No desktop update is published for this Mac yet."
                        : "You’re up to date.")
                print(String(decoding: try JSONEncoder().encode(status), as: UTF8.self))
            case "install" where args.count == 4:
                guard let candidate, candidate.version == args[2], candidate.sha256 == args[3] else {
                    throw UpdateError("The available update changed. Check for updates again.")
                }
                try await install(candidate, over: app)
            default:
                throw UpdateManifestError.malformed
            }
        } catch {
            FileHandle.standardError.write(Data(error.localizedDescription.utf8))
            exit(1)
        }
    }
}
