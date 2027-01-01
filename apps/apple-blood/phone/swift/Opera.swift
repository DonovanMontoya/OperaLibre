import CarPlay
import UIKit
import WidgetKit

// The app is the Blood library behind opera.h. What stands here is what iOS starts by the name of a Swift class. The three names
// are those of the app before it: iOS keeps them with every window and every car it has seen, also across an update.

private func address(_ object: AnyObject) -> UInt64 {
    UInt64(UInt(bitPattern: Unmanaged.passUnretained(object).toOpaque()))
}

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication,
                     didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        if CommandLine.arguments.contains("--roll-call") {
            let wrong = opera_roll_call()
            let ours = opera_waits_are_ours() == 1
            NSLog("Roll call: %llu wrong. Blood's timed waits %@.", wrong, ours ? "are ours" : "find the system's function, not ours")
            exit(wrong == 0 && ours ? 0 : 1)
        }
        // Before any window: a car, a shortcut or a finished download can start the app without one.
        _ = opera_start()
        return true
    }

    func application(_ application: UIApplication, handleEventsForBackgroundURLSession identifier: String,
                     completionHandler: @escaping () -> Void) {
        // The library makes its own copy of the block during the call.
        let done: @convention(block) () -> Void = completionHandler
        let object = done as AnyObject
        withExtendedLifetime(object) { opera_tell(5, address(object)) }
    }
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        // Main.storyboard has made the window. The library puts its own screen into it.
        if let window { opera_tell(0, address(window)) }
        open(options.urlContexts)
    }

    func sceneDidBecomeActive(_ scene: UIScene) { opera_tell(2, 0) }

    func scene(_ scene: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) { open(contexts) }

    private func open(_ contexts: Set<UIOpenURLContext>) {
        for context in contexts {
            let text = context.url.absoluteString as NSString
            withExtendedLifetime(text) { opera_tell(1, address(text)) }
        }
    }
}

final class CarPlaySceneDelegate: UIResponder, CPTemplateApplicationSceneDelegate {
    func templateApplicationScene(_ scene: CPTemplateApplicationScene, didConnect interfaceController: CPInterfaceController) {
        opera_tell(3, address(interfaceController))
    }

    func templateApplicationScene(_ scene: CPTemplateApplicationScene,
                                  didDisconnectInterfaceController interfaceController: CPInterfaceController) {
        opera_tell(4, 0)
    }
}

/// WidgetKit has no Objective-C side. Called by phone/app/keep.blood.
@_cdecl("opera_redraw_widgets")
func operaRedrawWidgets(_ kind: UnsafePointer<CChar>) {
    WidgetCenter.shared.reloadTimelines(ofKind: String(cString: kind))
}
