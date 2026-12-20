// Private LaunchServices target for the layout host. No login or helper.
import AppKit

final class WindowDelegate: NSObject, NSApplicationDelegate {
    let window = NSWindow(contentRect: NSRect(x: 120, y: 120, width: 320, height: 200),
                          styleMask: [.titled, .miniaturizable, .closable], backing: .buffered, defer: false)
    func applicationDidFinishLaunching(_ notification: Notification) {
        window.title = "CodexDock window test"
        window.makeKeyAndOrderFront(nil)
        if CommandLine.arguments.contains("--minimize") { window.miniaturize(nil) }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if window.isMiniaturized { window.deminiaturize(nil) }
        window.makeKeyAndOrderFront(nil)
        return false
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        CommandLine.arguments.contains("--refuse-quit") ? .terminateCancel : .terminateNow
    }
}

let app = NSApplication.shared
let delegate = WindowDelegate()
_ = app.setActivationPolicy(.regular)
app.delegate = delegate
DispatchQueue.main.asyncAfter(deadline: .now() + 35) { exit(0) }
app.run()
