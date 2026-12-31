import AppKit
import Network
import WebKit

final class BundledWebServer {
    /// Read only on `queue`, where requests are answered.
    private var root: URL
    private let queue = DispatchQueue(label: "com.operalibre.web-server")
    private var listener: NWListener?

    init(root: URL) {
        self.root = root.standardizedFileURL
    }

    func start(onReady: @escaping (Result<URL, Error>) -> Void) {
        do {
            let parameters = NWParameters.tcp
            parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: 49201)
            let listener = try NWListener(using: parameters)
            self.listener = listener
            listener.newConnectionHandler = { [weak self] connection in
                self?.handle(connection)
            }
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready:
                    DispatchQueue.main.async {
                        onReady(.success(URL(string: "http://127.0.0.1:49201/index.html")!))
                    }
                case .failed(let error):
                    DispatchQueue.main.async { onReady(.failure(error)) }
                default:
                    break
                }
            }
            listener.start(queue: queue)
        } catch {
            onReady(.failure(error))
        }
    }

    /// Serves a different web root from the next request on, for a rollback.
    func setRoot(_ root: URL) {
        queue.sync { self.root = root.standardizedFileURL }
    }

    func stop() {
        listener?.cancel()
        listener = nil
    }

    private func handle(_ connection: NWConnection) {
        connection.start(queue: queue)
        connection.receive(minimumIncompleteLength: 1, maximumLength: 65_536) { [weak self] data, _, _, error in
            guard let self, error == nil, let data, let request = String(data: data, encoding: .utf8) else {
                connection.cancel()
                return
            }
            let requestTarget = request.split(separator: " ", maxSplits: 2).dropFirst().first.map(String.init) ?? "/"
            let path = requestTarget.split(separator: "?", maxSplits: 1).first.map(String.init) ?? "/"
            self.respond(to: connection, path: path)
        }
    }

    private func respond(to connection: NWConnection, path: String) {
        let relativePath = path.removingPercentEncoding?
            .trimmingCharacters(in: CharacterSet(charactersIn: "/")) ?? ""
        let fileURL = root.appendingPathComponent(relativePath.isEmpty ? "index.html" : relativePath)
            .standardizedFileURL
        guard fileURL.path.hasPrefix(root.path + "/") else {
            send(connection, status: "403 Forbidden", mimeType: "text/plain", data: Data("Forbidden".utf8))
            return
        }

        do {
            let data = try Data(contentsOf: fileURL)
            let mimeType: String
            switch fileURL.pathExtension.lowercased() {
            case "html": mimeType = "text/html"
            case "css": mimeType = "text/css"
            case "js": mimeType = "text/javascript"
            case "json", "webmanifest": mimeType = "application/json"
            case "png": mimeType = "image/png"
            case "jpg", "jpeg": mimeType = "image/jpeg"
            case "webp": mimeType = "image/webp"
            case "svg": mimeType = "image/svg+xml"
            case "woff2": mimeType = "font/woff2"
            case "wasm": mimeType = "application/wasm"
            default: mimeType = "application/octet-stream"
            }
            send(connection, status: "200 OK", mimeType: mimeType, data: data)
        } catch {
            send(connection, status: "404 Not Found", mimeType: "text/plain", data: Data("Not found".utf8))
        }
    }

    private func send(_ connection: NWConnection, status: String, mimeType: String, data: Data) {
        var response = Data(
            "HTTP/1.1 \(status)\r\nContent-Type: \(mimeType)\r\nContent-Length: \(data.count)\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n".utf8
        )
        response.append(data)
        connection.send(content: response, completion: .contentProcessed { _ in connection.cancel() })
    }
}

/// How long a page that finished loading has to show the app before it counts as failed.
private let frontendStartTimeout: TimeInterval = 15

enum PageResponseAction: Equatable {
    case show
    case save
    case refuse(String)
}

/// What to do with an answer the web view is about to show. A refused download answers with an
/// error, and showing that would replace the running app and stop the book.
func pageResponseAction(status: Int, disposition: String?, canShow: Bool, replacesApp: Bool) -> PageResponseAction {
    if replacesApp && status >= 400 {
        switch status {
        case 413: return .refuse("This book is larger than the server's download limit.")
        case 429: return .refuse("The server is busy with another download. Try again when it is done.")
        case 507: return .refuse("The server does not have enough free disk space for this download.")
        default: return .refuse("The server answered with error \(status).")
        }
    }
    let isFile = disposition?.lowercased().hasPrefix("attachment") ?? false
    return isFile || !canShow ? .save : .show
}

final class AppDelegate: NSObject, NSApplicationDelegate, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler, WKDownloadDelegate {
    private var window: NSWindow?
    private var webView: WKWebView?
    private var webServer: BundledWebServer?
    private var frontendUpdater: FrontendUpdater?
    private var isCheckingForUpdates = false
    /// The local server's page, so startup is judged only for the app and not for any other
    /// page the web view shows.
    private var frontendURL: URL?
    /// Set once the app has rendered on the current page. Until then the frontend may still
    /// fail to start; afterwards an error is one failed action in a running app, and closing
    /// the app over it loses the session.
    private var frontendStarted = false
    /// False from the start of a navigation until it commits, so messages and timers from the
    /// page being replaced (including one that just failed) are ignored.
    private var pageCommitted = false
    private var pageGeneration = 0
    /// The unconfirmed release being served when this page's navigation started, before any of
    /// its files were served. Only that release can be confirmed or rolled back by this page:
    /// an update installed while the page is still starting is reloaded into a page of its own.
    private var pageRelease: String?
    /// The last uncaught error on this page, shown if the app then fails to start.
    private var lastFrontendError: String?

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        installMainMenu()

        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .default()
        configuration.mediaTypesRequiringUserActionForPlayback = []
        configuration.userContentController.add(self, name: "frontendError")
        configuration.userContentController.add(self, name: "frontendStarted")
        configuration.userContentController.add(self, name: "frontendStartFailed")
        configuration.userContentController.addUserScript(WKUserScript(
            // The web app has no other way to tell it's inside this shell rather than a
            // same-origin browser tab; without this it deletes the persisted auth token
            // and expects a cross-origin cookie that WebKit will not carry between origins.
            source: "window.__OPERALIBRE_NATIVE_SHELL__ = true;",
            injectionTime: .atDocumentStart,
            forMainFrameOnly: true
        ))
        configuration.userContentController.addUserScript(WKUserScript(
            source: """
            window.addEventListener('error', event => {
              window.webkit.messageHandlers.frontendError.postMessage(
                event.error?.stack || `${event.message || 'Unknown frontend error'} at ${event.filename}:${event.lineno}:${event.colno}`
              );
            });
            window.addEventListener('unhandledrejection', event => {
              window.webkit.messageHandlers.frontendError.postMessage(
                event.reason?.stack || String(event.reason || 'Unhandled promise rejection')
              );
            });
            // A module script that cannot load (a missing entry chunk) is an error event on
            // the script element, which does not bubble, so it is caught while capturing.
            window.addEventListener('error', event => {
              const script = event.target;
              if (script instanceof HTMLScriptElement && script.type === 'module') {
                window.webkit.messageHandlers.frontendStartFailed.postMessage(
                  `Could not load ${script.src}`
                );
              }
            }, true);
            // Every bundle, old or new, renders into #root, so content there means React
            // mounted. A fatal first render leaves it empty.
            document.addEventListener('DOMContentLoaded', () => {
              const root = document.getElementById('root');
              if (!root) return;
              const check = () => {
                if (!root.firstElementChild) return;
                observer.disconnect();
                window.webkit.messageHandlers.frontendStarted.postMessage(true);
              };
              const observer = new MutationObserver(check);
              observer.observe(root, { childList: true });
              check();
            });
            """,
            injectionTime: .atDocumentStart,
            forMainFrameOnly: true
        ))

        let webView = WKWebView(frame: .zero, configuration: configuration)
        webView.navigationDelegate = self
        webView.uiDelegate = self
        webView.allowsMagnification = true
        if #available(macOS 13.3, *) {
            webView.isInspectable = true
        }

        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1280, height: 820),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.title = "OperaLibre"
        window.minSize = NSSize(width: 900, height: 620)
        window.contentView = webView
        // Setting the name also restores the saved frame, so centre first.
        window.center()
        window.setFrameAutosaveName("OperaLibreMainWindow")
        window.makeKeyAndOrderFront(nil)

        self.window = window
        self.webView = webView

        loadFrontend(in: webView)
        NSApp.activate(ignoringOtherApps: true)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    func applicationWillTerminate(_ notification: Notification) {
        webServer?.stop()
    }

    private func loadFrontend(in webView: WKWebView) {
        guard let resources = Bundle.main.resourceURL else {
            showStartupError("The application resources directory is missing.")
            return
        }

        let bundledWebRoot = resources.appendingPathComponent("Web", isDirectory: true)
        let bundledIndex = bundledWebRoot.appendingPathComponent("index.html")
        guard FileManager.default.fileExists(atPath: bundledIndex.path) else {
            showStartupError("The bundled web frontend is missing. Rebuild with script/build_and_run.sh.")
            return
        }

        let managedWebRoot = FileManager.default
            .homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/OperaLibre/Web", isDirectory: true)
        let updater = FrontendUpdater(bundledWebRoot: bundledWebRoot, managedWebRoot: managedWebRoot)
        frontendUpdater = updater
        let webRoot = updater.resolveServingRoot()

        let server = BundledWebServer(root: webRoot)
        webServer = server
        server.start { [weak self, weak webView] result in
            switch result {
            case .success(let url):
                self?.frontendURL = url
                webView?.load(URLRequest(url: url))
                self?.checkForUpdatesOnLaunchIfAppropriate()
            case .failure(let error):
                self?.showStartupError("The local frontend server could not start.\n\n\(error.localizedDescription)")
            }
        }
    }

    /// Only prompts automatically for a real, versioned build; local `script/build_and_run.sh`
    /// builds are always "dev" and are left alone unless the user explicitly checks for updates.
    private func checkForUpdatesOnLaunchIfAppropriate() {
        guard let updater = frontendUpdater, parseSemver(updater.currentVersion) != nil else { return }
        checkForUpdates(interactive: false)
    }

    @objc private func checkForUpdatesFromMenu() {
        checkForUpdates(interactive: true)
    }

    private func checkForUpdates(interactive: Bool) {
        // `isCheckingForUpdates` is main-thread-confined. The Task below runs on the global
        // executor, so it must hand the flag back through the main queue; clearing it inline
        // let a second caller read a stale `false` and start a concurrent install() racing
        // the first over managedWebRoot.
        guard Thread.isMainThread else {
            DispatchQueue.main.async { [weak self] in self?.checkForUpdates(interactive: interactive) }
            return
        }
        guard let updater = frontendUpdater, !isCheckingForUpdates else { return }
        isCheckingForUpdates = true

        Task { [weak self] in
            guard let self else { return }
            defer { DispatchQueue.main.async { self.isCheckingForUpdates = false } }

            do {
                let status = try await updater.checkForUpdate()
                guard status.updateAvailable else {
                    if interactive {
                        await self.presentInfoAlert(
                            title: "You're up to date",
                            message: status.heldBack
                                ? "OperaLibre \(status.latestVersion) could not start on this Mac and was rolled back, so the app stays on \(status.currentVersion) until a newer release."
                                : "OperaLibre is on the latest web frontend (\(status.currentVersion))."
                        )
                    }
                    return
                }

                let install = await self.presentConfirmAlert(
                    title: "Update available",
                    message: "OperaLibre \(status.latestVersion) is available (currently running \(status.currentVersion)). Install it now?"
                )
                guard install else { return }

                try await updater.install(status)
                let reloadPicksItUp = updater.isServingManagedRoot
                if reloadPicksItUp {
                    _ = await MainActor.run {
                        self.webView?.reload()
                    }
                }
                await self.presentInfoAlert(
                    title: "Update installed",
                    message: reloadPicksItUp
                        ? "OperaLibre was updated to \(status.latestVersion)."
                        : "OperaLibre was updated to \(status.latestVersion). Restart the app to load it."
                )
            } catch {
                if interactive {
                    await self.presentInfoAlert(
                        title: "Update check failed",
                        message: error.localizedDescription
                    )
                }
            }
        }
    }

    private func presentInfoAlert(title: String, message: String) async {
        await MainActor.run {
            let alert = NSAlert()
            alert.messageText = title
            alert.informativeText = message
            alert.addButton(withTitle: "OK")
            alert.runModal()
        }
    }

    private func presentConfirmAlert(title: String, message: String) async -> Bool {
        await MainActor.run {
            let alert = NSAlert()
            alert.messageText = title
            alert.informativeText = message
            alert.addButton(withTitle: "Install")
            alert.addButton(withTitle: "Not Now")
            return alert.runModal() == .alertFirstButtonReturn
        }
    }

    private func showStartupError(_ message: String) {
        let alert = NSAlert()
        alert.alertStyle = .critical
        alert.messageText = "OperaLibre could not start"
        alert.informativeText = message
        alert.runModal()
        NSApp.terminate(nil)
    }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        guard pageCommitted, isFrontendPage(message.frameInfo.request.url) else { return }
        switch message.name {
        case "frontendError":
            let detail = String(describing: message.body)
            NSLog("Frontend error: %@", detail)
            // Not a startup failure on its own: an app that renders anyway is working, and
            // one that does not is caught by the start timeout.
            lastFrontendError = detail
        case "frontendStarted":
            guard !frontendStarted else { return }
            frontendStarted = true
            frontendUpdater?.confirmServingRoot(loadedRelease: pageRelease)
        case "frontendStartFailed":
            frontendFailedToStart(String(describing: message.body), timedOut: false)
        default:
            break
        }
    }

    private func isFrontendPage(_ url: URL?) -> Bool {
        guard let url, let frontendURL else { return false }
        return url.host == frontendURL.host && url.port == frontendURL.port
    }

    private func frontendFailedToStart(_ detail: String, timedOut: Bool) {
        guard pageCommitted, !frontendStarted else { return }
        NSLog("Frontend failed to start: %@", detail)
        // An update that has never started is undone instead of closing the app over it.
        let failedVersion = frontendUpdater?.currentVersion
        if let rollback = frontendUpdater?.rollBackUnconfirmedRoot(timedOut: timedOut, loadedRelease: pageRelease) {
            NSLog("Frontend %@ failed to start; serving %@", failedVersion ?? "?", rollback.root.path)
            pageCommitted = false
            pageGeneration += 1
            webServer?.setRoot(rollback.root)
            webView?.reload()
            let restored = frontendUpdater?.currentVersion ?? "the previous version"
            let outcome = rollback.rejected
                ? "It will not offer that release again."
                : "A busy Mac can cause this, so the release will be offered again. If it fails the same way on a later launch, it won't be offered after that."
            DispatchQueue.main.async {
                let alert = NSAlert()
                alert.messageText = "Update rolled back"
                alert.informativeText = "OperaLibre \(failedVersion ?? "") could not start, so the app went back to \(restored). \(outcome)\n\n\(detail)"
                alert.addButton(withTitle: "OK")
                alert.runModal()
            }
            return
        }
        // A blank page on a root that has started before may still be slow rather than broken,
        // so it is left to finish instead of closing the app.
        guard !timedOut else { return }
        showStartupError("The bundled frontend failed to load.\n\n\(detail)")
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        pageCommitted = false
        pageGeneration += 1
        frontendStarted = false
        lastFrontendError = nil
        pageRelease = frontendUpdater?.servingReleaseKey
    }

    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        pageCommitted = true
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard isFrontendPage(webView.url) else { return }
        let generation = pageGeneration
        DispatchQueue.main.asyncAfter(deadline: .now() + frontendStartTimeout) { [weak self] in
            guard let self, self.pageGeneration == generation else { return }
            self.frontendFailedToStart(
                self.lastFrontendError ?? "The page loaded, but the app did not appear.",
                timedOut: true
            )
        }
    }

    // A link marked for download, such as a shared clip saved as a file, would
    // otherwise do nothing here: a web view has no downloads of its own.
    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        preferences: WKWebpagePreferences,
        decisionHandler: @escaping (WKNavigationActionPolicy, WKWebpagePreferences) -> Void
    ) {
        decisionHandler(navigationAction.shouldPerformDownload ? .download : .allow, preferences)
    }

    // The server marks a file it means to be saved, such as a book's ZIP, as an
    // attachment. The web view would otherwise try to show it and stop.
    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationResponse: WKNavigationResponse,
        decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void
    ) {
        let response = navigationResponse.response as? HTTPURLResponse
        let action = pageResponseAction(
            status: response?.statusCode ?? 200,
            disposition: response?.value(forHTTPHeaderField: "Content-Disposition"),
            canShow: navigationResponse.canShowMIMEType,
            replacesApp: navigationResponse.isForMainFrame && !isFrontendPage(navigationResponse.response.url)
        )
        switch action {
        case .show:
            decisionHandler(.allow)
        case .save:
            decisionHandler(.download)
        case .refuse(let message):
            decisionHandler(.cancel)
            showDownloadProblem(message)
        }
    }

    func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
        // Closing the save panel also ends up here, as a cancellation.
        guard (error as NSError).code != NSURLErrorCancelled else { return }
        showDownloadProblem(error.localizedDescription)
    }

    private func showDownloadProblem(_ message: String) {
        // Not from inside the web view's own callback: the alert blocks.
        DispatchQueue.main.async {
            let alert = NSAlert()
            alert.messageText = "The download did not finish"
            alert.informativeText = message
            alert.runModal()
        }
    }

    func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
        download.delegate = self
    }

    func webView(_ webView: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) {
        download.delegate = self
    }

    func download(
        _ download: WKDownload,
        decideDestinationUsing response: URLResponse,
        suggestedFilename: String,
        completionHandler: @escaping (URL?) -> Void
    ) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = suggestedFilename
        panel.canCreateDirectories = true
        let finish: (NSApplication.ModalResponse) -> Void = { result in
            guard result == .OK, let url = panel.url else {
                completionHandler(nil)
                return
            }
            // The panel already asked before replacing a file, and WebKit
            // refuses a destination that exists.
            try? FileManager.default.removeItem(at: url)
            completionHandler(url)
        }
        if let window {
            panel.beginSheetModal(for: window, completionHandler: finish)
        } else {
            finish(panel.runModal())
        }
    }

    private func installMainMenu() {
        let mainMenu = NSMenu()

        let applicationItem = NSMenuItem()
        let applicationMenu = NSMenu()
        applicationMenu.addItem(
            withTitle: "About OperaLibre",
            action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)),
            keyEquivalent: ""
        )
        applicationMenu.addItem(.separator())
        let checkForUpdatesItem = applicationMenu.addItem(
            withTitle: "Check for Updates…",
            action: #selector(checkForUpdatesFromMenu),
            keyEquivalent: ""
        )
        checkForUpdatesItem.target = self
        applicationMenu.addItem(.separator())
        applicationMenu.addItem(
            withTitle: "Quit OperaLibre",
            action: #selector(NSApplication.terminate(_:)),
            keyEquivalent: "q"
        )
        applicationItem.submenu = applicationMenu
        mainMenu.addItem(applicationItem)

        let editItem = NSMenuItem()
        let editMenu = NSMenu(title: "Edit")
        editMenu.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        editMenu.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
        editMenu.addItem(.separator())
        editMenu.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editItem.submenu = editMenu
        mainMenu.addItem(editItem)

        NSApp.mainMenu = mainMenu
    }

    func webView(
        _ webView: WKWebView,
        createWebViewWith configuration: WKWebViewConfiguration,
        for navigationAction: WKNavigationAction,
        windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        // Only web and mail links leave the app. NSWorkspace would otherwise
        // open a file: URL or launch whatever app claims a custom scheme.
        if navigationAction.targetFrame == nil,
           let url = navigationAction.request.url,
           let scheme = url.scheme?.lowercased(),
           ["http", "https", "mailto"].contains(scheme)
        {
            NSWorkspace.shared.open(url)
        }
        return nil
    }

    // Without this a web view ignores a click on a file field.
    func webView(
        _ webView: WKWebView,
        runOpenPanelWith parameters: WKOpenPanelParameters,
        initiatedByFrame frame: WKFrameInfo,
        completionHandler: @escaping ([URL]?) -> Void
    ) {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = parameters.allowsMultipleSelection
        panel.canChooseDirectories = parameters.allowsDirectories
        panel.canChooseFiles = true
        let finish: (NSApplication.ModalResponse) -> Void = { result in
            completionHandler(result == .OK ? panel.urls : nil)
        }
        if let window {
            panel.beginSheetModal(for: window, completionHandler: finish)
        } else {
            finish(panel.runModal())
        }
    }

    func webView(
        _ webView: WKWebView,
        runJavaScriptAlertPanelWithMessage message: String,
        initiatedByFrame frame: WKFrameInfo,
        completionHandler: @escaping () -> Void
    ) {
        let alert = NSAlert()
        alert.messageText = message
        alert.addButton(withTitle: "OK")
        alert.runModal()
        completionHandler()
    }

    func webView(
        _ webView: WKWebView,
        runJavaScriptConfirmPanelWithMessage message: String,
        initiatedByFrame frame: WKFrameInfo,
        completionHandler: @escaping (Bool) -> Void
    ) {
        let alert = NSAlert()
        alert.messageText = message
        alert.addButton(withTitle: "OK")
        alert.addButton(withTitle: "Cancel")
        completionHandler(alert.runModal() == .alertFirstButtonReturn)
    }

    func webView(
        _ webView: WKWebView,
        runJavaScriptTextInputPanelWithPrompt prompt: String,
        defaultText: String?,
        initiatedByFrame frame: WKFrameInfo,
        completionHandler: @escaping (String?) -> Void
    ) {
        let alert = NSAlert()
        alert.messageText = prompt
        alert.addButton(withTitle: "OK")
        alert.addButton(withTitle: "Cancel")

        let input = NSSecureTextField(frame: NSRect(x: 0, y: 0, width: 320, height: 24))
        input.stringValue = defaultText ?? ""
        alert.accessoryView = input

        let response = alert.runModal()
        completionHandler(response == .alertFirstButtonReturn ? input.stringValue : nil)
    }
}

let application = NSApplication.shared
let delegate = AppDelegate()
application.delegate = delegate
application.run()
