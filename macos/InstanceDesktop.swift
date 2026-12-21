import AppKit
import ApplicationServices
import Carbon

struct DesktopClients: Decodable, Equatable {
    struct Client: Decodable, Hashable {
        let pid: Int32
        let started: UInt64
    }
    let desktop: Client?
    let skydive: [Client]
    var idle: Bool { desktop == nil && skydive.isEmpty }

    func matches(_ item: Instance) -> Bool {
        desktop?.pid == item.pid && desktop?.started == item.started
    }

    // The application may have exited while the confirmation was on screen.
    // Never extend consent to a newly launched process, even if its PID was reused.
    func includes(_ other: Self) -> Bool {
        (other.desktop == nil || desktop == other.desktop) && Set(other.skydive).isSubset(of: Set(skydive))
    }

    static func inspect(_ id: String, binding: Data? = nil) async throws -> Self {
        try await Task.detached(priority: .userInitiated) {
            let bytes = try Runtime.call([binding == nil ? "desktop-clients" : "switch-plan", id], input: binding)
            return try JSONDecoder().decode(Self.self, from: bytes)
        }.value
    }

    @MainActor
    static func resolve(_ process: Client, bundle: String, companion: Bool) throws -> NSRunningApplication {
        guard process.pid > 1, process.started > 0,
              let app = NSRunningApplication(processIdentifier: process.pid), !app.isTerminated,
              let path = app.bundleURL?.resolvingSymlinksInPath().path,
              companion ? (path.hasPrefix(bundle + "/Contents/") && path.hasSuffix("/Skydive.app")) :
                  (path == bundle && app.bundleIdentifier == "com.openai.codex") else {
            throw LaunchError(message: "实例进程已变化或无法核实，已停止操作。请刷新后重试。")
        }
        return app
    }

    @MainActor
    @discardableResult
    func close(_ id: String, bundle: String, force: Bool, nativeQuit: Data? = nil) async throws -> Bool {
        let latest = try await Self.inspect(id)
        guard includes(latest), nativeQuit == nil || (latest.desktop != nil && !force) else {
            throw LaunchError(message: "实例在确认后重新启动或退出，请重新选择。")
        }
        let companions = try latest.skydive.map { try Self.resolve($0, bundle: bundle, companion: true) }
        let main = try nativeQuit == nil ? latest.desktop.map { try Self.resolve($0, bundle: bundle, companion: false) } : nil
        guard latest.includes(try await Self.inspect(id)) else {
            throw LaunchError(message: "实例进程已变化，未退出新进程。")
        }
        try Task.checkCancellation()
        // Resolve *all* handles first. Ask Skydive to save its state while its
        // parent settings channel still exists, then close the selected desktop.
        if !companions.isEmpty {
            Journal.shared.add("skydive-close", "start", profile: id)
            try await Self.stop(companions, id: id, force: force)
            Journal.shared.add("skydive-close", profile: id)
        }
        var recorded = false
        if let nativeQuit {
            // The helper checks the exact PID and start time, then uses the
            // desktop's own idle check and quit. Never signal it from here.
            let data = try await Task.detached {
                try Runtime.call(["quit-idle", id], input: nativeQuit, control: JobControl())
            }.value
            struct CloseResult: Decodable { let closed: Bool; let recorded: Bool? }
            let result = try JSONDecoder().decode(CloseResult.self, from: data)
            guard result.closed else { throw DesktopTimeout() }
            recorded = result.recorded == true
        } else if let main, !main.isTerminated {
            try await Self.stop([main], id: id, force: force)
        }
        guard try await Self.inspect(id).idle else {
            throw LaunchError(message: "实例出现新的桌面或 Skydive 进程，已停止操作。")
        }
        return recorded
    }

    @MainActor
    static func stop(_ apps: [NSRunningApplication], id: String, force: Bool) async throws {
        try Task.checkCancellation()
        for app in apps where !app.isTerminated { _ = app.terminate() }
        for _ in 0..<25 where apps.contains(where: { !$0.isTerminated }) {
            try await Task.sleep(for: .milliseconds(200))
        }
        let pending = apps.filter { !$0.isTerminated }
        if pending.isEmpty { return }
        guard force else { throw DesktopTimeout() }
        for app in pending where !app.isTerminated {
            guard NSRunningApplication(processIdentifier: app.processIdentifier) == app,
                  !app.isTerminated, app.forceTerminate() else {
                throw LaunchError(message: "无法安全结束原进程，请在对应窗口确认退出。")
            }
            Journal.shared.add("desktop-force-quit", profile: id)
        }
        for _ in 0..<20 where pending.contains(where: { !$0.isTerminated }) {
            try await Task.sleep(for: .milliseconds(150))
        }
        guard pending.allSatisfy(\.isTerminated) else { throw DesktopTimeout() }
    }
}

struct DesktopTimeout: LocalizedError {
    var errorDescription: String? { "尚未确认退出，请检查桌面版和 Skydive 的保存提示后重试。" }
}

@MainActor
enum InstanceWindow {
    static func visible(_ pid: pid_t) -> Bool {
        visibleProcesses().contains(pid)
    }

    static func visibleProcesses() -> Set<pid_t> {
        let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
        let windows = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []
        return Set(windows.compactMap { row -> pid_t? in
            guard let pid = (row[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value,
                  row[kCGWindowLayer as String] as? Int == 0,
                  let rect = row[kCGWindowBounds as String] as? [String: Double],
                  (rect["Width"] ?? 0) >= 120, (rect["Height"] ?? 0) >= 80 else { return nil }
            return pid
        })
    }

    // Accessibility is optional. Never use System Events or request a process
    // by name: multiple workspaces have the same bundle identifier.
    private static func restore(_ pid: pid_t) -> Bool {
        guard AXIsProcessTrusted() else { return false }
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.6)
        _ = AXUIElementSetAttributeValue(app, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(app, kAXWindowsAttribute as CFString, &value) == .success,
              let windows = value as? [AXUIElement] else { return false }
        for window in windows {
            AXUIElementSetMessagingTimeout(window, 0.6)
            var minimized: CFTypeRef?
            if AXUIElementCopyAttributeValue(window, kAXMinimizedAttribute as CFString, &minimized) == .success,
               (minimized as? Bool) == true {
                guard AXUIElementSetAttributeValue(window, kAXMinimizedAttribute as CFString, kCFBooleanFalse) == .success else { continue }
            }
            _ = AXUIElementSetAttributeValue(window, kAXMainAttribute as CFString, kCFBooleanTrue)
            if AXUIElementPerformAction(window, kAXRaiseAction as CFString) == .success { return true }
        }
        return false
    }

    static func locate(_ app: NSRunningApplication) async throws {
        let pid = app.processIdentifier
        guard !app.isTerminated, pid > 1 else { throw LaunchError(message: "实例已退出，请重新启动。") }
        NSApp.yieldActivation(to: app)
        if app.isHidden { _ = app.unhide() }
        _ = app.activate(options: [.activateAllWindows])
        try await Task.sleep(for: .milliseconds(180))
        guard !app.isTerminated else { throw LaunchError(message: "原窗口已经退出。") }
        if app.isActive && visible(pid) { return }
        if restore(pid) {
            // Raising a window can succeed before the Dock animation completes.
            // Verify visibility even on AX success and retry via reopen if needed.
            for _ in 0..<6 {
                try await Task.sleep(for: .milliseconds(100))
                if app.isTerminated { throw LaunchError(message: "原窗口已经退出。") }
                if app.isActive && visible(pid) { return }
            }
        }
        if !visible(pid) && !app.isTerminated {
            // Equivalent to a Dock reopen, but addressed to this one process.
            let event = NSAppleEventDescriptor(eventClass: AEEventClass(kCoreEventClass),
                eventID: AEEventID(kAEReopenApplication),
                targetDescriptor: NSAppleEventDescriptor(processIdentifier: pid),
                returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
            _ = try? event.sendEvent(options: [.noReply], timeout: 1)
        }
        _ = app.activate(options: [.activateAllWindows])
        for tick in 0..<20 {
            try await Task.sleep(for: .milliseconds(120))
            if app.isTerminated { break }
            if app.isActive && visible(pid) { return }
            if tick == 6 {
                _ = restore(pid)
                _ = app.activate(options: [.activateAllWindows])
            }
        }
        if visible(pid) {
            throw LaunchError(message: "已找到此实例的窗口，但未能将它切到前台。请回到工作台再点一次定位窗口。")
        }
        throw LaunchError(message: AXIsProcessTrusted()
            ? "没有找到此实例的可见窗口，请检查桌面版是否仍在启动，或重启此实例。"
            : "未能显示此实例的窗口。若已最小化，可在“系统设置 → 隐私与安全性 → 辅助功能”允许 CodexDock 恢复窗口。")
    }
}
