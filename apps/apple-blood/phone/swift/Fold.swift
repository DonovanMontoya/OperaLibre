import UIKit

// The folding iPhone's functions of iOS 27.1. Their Swift names are known from the app before, their Objective-C names are not, so
// they are asked for here and nowhere else. Measured only: what follows from it is decided in phone/tabs. Once `--roll-call` has
// been taught the Objective-C names on a Mac, this file can go.

/// Where the system would put a bar that stands upright: 0 right, 1 left, -1 nowhere.
@MainActor @_cdecl("opera_bar_edge")
func operaBarEdge(_ root: UnsafeMutableRawPointer?) -> Int32 {
    #if compiler(>=6.4)
    if #available(iOS 27.1, *), let root {
        let controller = Unmanaged<UIViewController>.fromOpaque(root).takeUnretainedValue()
        let edge = controller.traitCollection.verticalBarEdge
        guard edge == .leading || edge == .trailing else { return -1 }
        return (edge == .leading) == (controller.view.effectiveUserInterfaceLayoutDirection == .leftToRight) ? 1 : 0
    }
    #endif
    return -1
}

/// The parts of a view that belong to the camera (kind 0) or to the fold (kind 1, also while it is flat), five numbers each:
/// x, y, width, height and whether it is active. Answers how many.
@MainActor @_cdecl("opera_regions")
func operaRegions(_ view: UnsafeMutableRawPointer?, _ kind: Int32, _ out: UnsafeMutablePointer<Double>, _ most: Int32) -> Int32 {
    #if compiler(>=6.4)
    if #available(iOS 27.1, *), let view {
        let view = Unmanaged<UIView>.fromOpaque(view).takeUnretainedValue()
        let regions = kind == 0 ? view.reservedRegions(kind: .occlusion) : view.reservedRegions(kind: .division, options: .includeInactive)
        var count = 0
        for region in regions.prefix(Int(most)) {
            let frame = region.frame, to = out + count * 5
            to[0] = frame.minX; to[1] = frame.minY; to[2] = frame.width; to[3] = frame.height; to[4] = region.isActive ? 1 : 0
            count += 1
        }
        return Int32(count)
    }
    #endif
    return 0
}

/// Tells the library about the hinge, and lays the screen out again when the upright bar changes sides.
@MainActor @_cdecl("opera_watch_fold")
func operaWatchFold(_ root: UnsafeMutableRawPointer?, _ probe: UnsafeMutableRawPointer?) {
    #if compiler(>=6.4)
    if #available(iOS 27.1, *), let root, let probe {
        let controller = Unmanaged<UIViewController>.fromOpaque(root).takeUnretainedValue()
        controller.registerForTraitChanges(UITraitCollection.systemTraitsAffectingVerticalBarEdge) { (changed: UIViewController, _) in
            changed.view.setNeedsLayout()
        }
        Unmanaged<UIView>.fromOpaque(probe).takeUnretainedValue().addInteraction(UIHingeInteraction { _, update in
            guard let hinge = update.hinge else { opera_hinge(-1, 0); return }
            let how: Int32
            switch hinge.status {
            case .closed: how = 0
            case .partiallyOpen: how = 1
            case .fullyOpen: how = 2
            default: how = -1
            }
            opera_hinge(how, Double(hinge.angle) * 180 / .pi)
        })
    }
    #endif
}
