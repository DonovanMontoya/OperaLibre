import Capacitor
import UIKit

private final class FoldProbeView: UIView {
    var onChange: (() -> Void)?

    override func layoutSubviews() {
        super.layoutSubviews()
        onChange?()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        onChange?()
    }
}

@objc(DeviceFoldPlugin)
public class DeviceFoldPlugin: CAPPlugin, CAPBridgedPlugin {
    public let identifier = "DeviceFoldPlugin"
    public let jsName = "DeviceFold"
    public let pluginMethods: [CAPPluginMethod] = [CAPPluginMethod(name: "getState", returnType: CAPPluginReturnPromise)]
    private var probe: FoldProbeView?
    private var posture = "unknown"
    private var angle: Double?
    private var state: [String: Any] = ["posture": "unknown"]

    override public func load() {
        DispatchQueue.main.async { [weak self] in self?.attach() }
    }

    @objc func getState(_ call: CAPPluginCall) {
        DispatchQueue.main.async { [weak self] in
            self?.attach()
            self?.refresh(notify: false)
            call.resolve(self?.state ?? [:])
        }
    }

    private func attach() {
        guard probe == nil, let webView = bridge?.webView else { return }
        let probe = FoldProbeView(frame: webView.bounds)
        probe.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        probe.isUserInteractionEnabled = false
        probe.backgroundColor = .clear
        probe.onChange = { [weak self] in self?.refresh(notify: true) }
        webView.addSubview(probe)
        self.probe = probe
        #if compiler(>=6.4)
        if #available(iOS 27.1, *) {
            probe.addInteraction(UIHingeInteraction { [weak self] _, update in
                guard let self else { return }
                if let hinge = update.hinge {
                    self.posture = Self.posture(hinge.status)
                    self.angle = Double(hinge.angle) * 180 / .pi
                } else {
                    self.posture = "unknown"
                    self.angle = nil
                }
                self.refresh(notify: true)
            })
        }
        #endif
    }

    private func refresh(notify: Bool) {
        var next: [String: Any] = ["posture": posture]
        if let angle { next["angle"] = angle.rounded() }
        #if compiler(>=6.4)
        if #available(iOS 27.1, *), let probe,
           let fold = probe.reservedRegions(kind: .division, options: .includeInactive)
            .first(where: { Self.dividesViewport($0.frame, bounds: probe.bounds) }) {
            let frame = fold.frame
            next["fold"] = [
                "x": frame.minX, "y": frame.minY, "width": frame.width, "height": frame.height,
                "axis": frame.height >= frame.width ? "vertical" : "horizontal",
                "active": fold.isActive
            ] as [String: Any]
        }
        if #available(iOS 27.1, *), let probe,
           let width = Self.statusClusterWidth(probe.reservedRegions(kind: .occlusion).map(\.frame), bounds: probe.bounds) {
            next["statusClusterWidth"] = width
        }
        #endif
        guard !NSDictionary(dictionary: next).isEqual(to: state) else { return }
        state = next
        if notify { notifyListeners("change", data: next, retainUntilConsumed: true) }
    }

    /// How far the clock, Wi-Fi mark and any Live Activity reach in from the
    /// top trailing corner. A Live Activity widens the region while it runs.
    static func statusClusterWidth(_ occlusions: [CGRect], bounds: CGRect) -> CGFloat? {
        occlusions
            .filter { $0.width > 0 && $0.minY <= bounds.minY + 1 && $0.maxX >= bounds.maxX - 1 }
            .map { (bounds.maxX - $0.minX).rounded(.up) }
            .max()
    }

    static func dividesViewport(_ frame: CGRect, bounds: CGRect) -> Bool {
        guard !frame.isNull, !frame.isInfinite, !bounds.isEmpty,
              frame.width > 0 || frame.height > 0,
              frame.minX.isFinite, frame.minY.isFinite,
              frame.maxX.isFinite, frame.maxY.isFinite else { return false }
        if frame.height >= frame.width {
            return frame.minX > bounds.minX && frame.maxX < bounds.maxX
                && frame.maxY > bounds.minY && frame.minY < bounds.maxY
        }
        return frame.minY > bounds.minY && frame.maxY < bounds.maxY
            && frame.maxX > bounds.minX && frame.minX < bounds.maxX
    }

    #if compiler(>=6.4)
    @available(iOS 27.1, *)
    private static func posture(_ status: UIHinge.Status) -> String {
        switch status {
        case .closed: return "closed"
        case .partiallyOpen: return "half-open"
        case .fullyOpen: return "flat"
        default: return "unknown"
        }
    }
    #endif
}
