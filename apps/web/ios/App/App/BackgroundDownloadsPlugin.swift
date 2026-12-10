import Foundation
import Capacitor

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
