// The layout host has its own bundle identifier and a disposable helper HOME.
import SwiftUI
import CryptoKit
import WebKit

// Get the real row bounds even when the List uses an AppKit cell host.
struct SidebarProbe: NSViewRepresentable {
    let key: String
    final class TransparentView: NSView {
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
    func makeNSView(context: Context) -> TransparentView { TransparentView(frame: .zero) }
    func updateNSView(_ view: TransparentView, context: Context) {
        if key == "activities" { LayoutTest.activitiesRow = view }
        if key == "recent-done" { LayoutTest.recentDone = view }
        if key == "settings-tabs" { LayoutTest.settingsTabs = view }
        if key == "wall-mode" { LayoutTest.wallMode = view }
        if key == "table-mode" { LayoutTest.tableMode = view }
        if key == "route-tabs" { LayoutTest.routeTabs = view }
        if key == "account-skydive" { LayoutTest.accountSkydive = view }
        if key == "toolbar-progress" { LayoutTest.toolbarProgress = view }
        if key == "archived-menu" { LayoutTest.archivedMenu = view }
        if key == "remove-cancel" { LayoutTest.removeCancel = view }
        if key == "remove-confirm" { LayoutTest.removeConfirm = view }
        if key.hasPrefix("tour-focus-") { LayoutTest.tourFocus = view }
        if key.hasPrefix("tour-next-") {LayoutTest.tourNext = view; LayoutTest.tourKey = key}
    }
}

struct LayoutProbe: View {
    let name: String
    var body: some View {
        GeometryReader { proxy in
            Color.clear.onChange(of: proxy.frame(in: .global), initial: true) { _, frame in
                LayoutTest.frames[name] = frame
            }
        }
    }
}

@MainActor
enum LayoutTest {
    nonisolated static func testHome() throws -> URL {
        let root = Bundle.main.bundleURL.deletingLastPathComponent().resolvingSymlinksInPath()
        let home = root.appendingPathComponent("test-home")
        guard root.lastPathComponent.hasPrefix("layout-host."),
              home.resolvingSymlinksInPath().path == home.path,
              FileManager.default.fileExists(atPath: home.path) else {
            throw LaunchError(message: "隔离测试目录不可用")
        }
        return home
    }
    static var frames = [String: CGRect]()
    static weak var activitiesRow: NSView?
    static weak var recentDone: NSView?
    static weak var settingsTabs: NSView?
    static weak var wallMode: NSView?
    static weak var tableMode: NSView?
    static weak var routeTabs: NSView?
    static weak var accountSkydive: NSView?
    static weak var toolbarProgress: NSView?
    static weak var archivedMenu: NSView?
    static weak var removeCancel: NSView?
    static weak var removeConfirm: NSView?
    static weak var tourFocus: NSView?
    static weak var tourNext: NSView?
    static var tourKey = ""

    static func verifyTour(_ workspace: Workspace, in window: NSWindow, view: NSView) async throws {
        let selection = workspace.selection
        let tab = workspace.detailTab
        let saved = UserDefaults.standard.bool(forKey: "showSidebar")
        NotificationCenter.default.post(name: .replayDockTour, object: nil)
        for step in 0..<6 {
            try await Task.sleep(for: .milliseconds(380))
            guard let button = tourNext, button.window === window, tourKey == "tour-next-\(step)" else {
                throw LaunchError(message: "新手教程第 \(step+1) 步没有出现，\(tourKey)")
            }
            let frame = button.convert(button.bounds, to: nil)
            guard frame.width > 40, frame.minY > 0, frame.maxY < window.frame.height else {
                throw LaunchError(message: "教程按钮越界 \(frame)")
            }
            try capture(view, page: "tour-\(step+1)")
            guard let focusView = tourFocus, focusView.window === window else { throw LaunchError(message: "缺少聚光灯") }
            let target = focusView.convert(focusView.bounds, to: nil)
            guard (step != 0 || (target.width > 290 && target.midX > 500)),
                  (step != 1 || (target.midX < 220 && target.height > 60)),
                  workspace.selection == selection else { throw LaunchError(message: "教程定位或真实页面状态异常") }
            if step == 5 {
                for i in 0..<2 {
                    guard let focusView = tourFocus else { throw LaunchError(message: "侧栏开关未显示") }
                    let area = focusView.convert(focusView.bounds, to: nil)
                    for kind in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                        guard let event = NSEvent.mouseEvent(with: kind, location: NSPoint(x: area.midX, y: area.midY),
                                modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                                context: nil, eventNumber: 90 + i, clickCount: 1, pressure: kind == .leftMouseDown ? 1 : 0)
                        else { throw LaunchError(message: "无法构造教程聚光灯点击事件") }
                        NSApp.postEvent(event, atStart: false)
                    }
                    try await Task.sleep(for: .milliseconds(380))
                    guard let divider = frames["divider"], (divider.minX < 100) == (i == 0) else {
                        throw LaunchError(message: "教程第六步收展侧栏失败")
                    }
                    if i == 0 { try capture(view, page: "tour-folded") }
                }
            }
            let point = step < 2 ? NSPoint(x: target.midX, y: target.midY) : NSPoint(x: frame.midX, y: frame.midY)
            for kind in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                guard
                    let event = NSEvent.mouseEvent(
                        with: kind, location: point, modifierFlags: [],
                        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                        context: nil, eventNumber: step * 2 + (kind == .leftMouseDown ? 1 : 2), clickCount: 1,
                        pressure: kind == .leftMouseDown ? 1 : 0)
                else { throw LaunchError(message: "无法构造教程点击事件") }
                NSApp.postEvent(event, atStart: false)
            }
        }
        try await Task.sleep(for: .milliseconds(350))
        guard workspace.selection == selection, workspace.detailTab == tab,
            tourNext?.window == nil, UserDefaults.standard.bool(forKey: "showSidebar") == saved
        else { throw LaunchError(message: "教程结束后没有恢复原来的页面") }
        print("PASS six native spotlight steps and restored selection")
    }

    static func clickActivities(_ workspace: Workspace, in window: NSWindow, instance: Instance) async throws {
        NSApp.activate()
        window.makeKeyAndOrderFront(nil)
        defer { workspace.jobs[instance.id] = nil }
        for (index, offset) in [9, 45, -35, -10].enumerated() {
            workspace.jobs[instance.id] = index == 3 ? "刷新额度" : nil
            workspace.selection = "sessions"
            try await Task.sleep(for: .milliseconds(250))
            frames["activities-title"] = nil
            guard let row = activitiesRow, row.window === window, row.bounds.width > 100,
                  row.bounds.height >= 24, workspace.selection == "sessions"
            else { throw LaunchError(message: "找不到任务记录的可点击区域") }
            let frame = row.convert(row.bounds, to: nil)
            let point = NSPoint(x: (offset < 0 ? frame.maxX : frame.minX) + CGFloat(offset), y: frame.midY)
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                guard let event = NSEvent.mouseEvent(with: type, location: point, modifierFlags: [],
                         timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                         context: nil, eventNumber: index * 2 + (type == .leftMouseDown ? 1 : 2),
                         clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)
                else { throw LaunchError(message: "无法构造窗口内的鼠标事件") }
                NSApp.postEvent(event, atStart: false)
            }
            for _ in 0..<30 {
                if workspace.selection == "activities", frames["activities-title"] != nil { break }
                try await Task.sleep(for: .milliseconds(50))
            }
            guard workspace.selection == "activities", frames["activities-title"] != nil else {
                throw LaunchError(message: "从会话总览点击任务记录失败，位置 \(offset)")
            }
        }
    }

    // Exercise the exact v1 formats with transient fixture data. The test
    // build has no access to Keychain and uses its own preferences domain.
    static func verifyLegacySettings(_ legacy: RecoveryPlan) throws {
        let secret = SymmetricKey(size: .bits256)
        let id = UUID().uuidString
        let key = "recovery.v1." + id
        let prefs = UserDefaults.standard
        let catalog = try testHome().appendingPathComponent("proxy-engine/nodes.json")
        let engine = ProxyEngine.shared
        guard try engine.status().nodes.isEmpty, !LocalSecrets.store.contains("proxy-nodes"),
              !FileManager.default.fileExists(atPath: catalog.path) else {
            throw LaunchError(message: "迁移测试需要空的节点库")
        }
        defer {
            try? RecoveryPlan.remove(id)
            try? LocalSecrets.store.put(nil, name: "proxy-nodes")
            try? FileManager.default.removeItem(at: catalog)
        }
        let rule = try AES.GCM.seal(JSONEncoder().encode(legacy), using: secret, authenticating: Data(id.utf8))
        let config = Data("fixture-local-only".utf8)
        let node = try AES.GCM.seal(config, using: secret, authenticating: Data(id.utf8))
        let original = try JSONEncoder().encode([ProxyNode(id: id, name: "示例", kind: "fixture", sealed: node.combined)])
        try original.write(to: catalog, options: .withoutOverwriting)
        prefs.set(rule.combined, forKey: key)
        guard (try? RecoveryPlan.load(id)) == nil, try engine.status().nodes.first?.configuration == nil,
              !LocalSecrets.store.contains(key) else { throw LaunchError(message: "旧资料被自动迁移") }
        try RecoveryVault.migrate(using: secret)
        try engine.migrate(using: secret)
        guard let plan = try RecoveryPlan.load(id), plan.options == legacy.options, plan.logins == legacy.logins,
              plan.targets.map(\.id) == legacy.targets.map(\.id), prefs.data(forKey: key) == rule.combined,
              try engine.status().nodes.first?.configuration == config, try Data(contentsOf: catalog) == original,
              (try? RecoveryVault.migrate(using: secret)) == nil, (try? engine.migrate(using: secret)) == nil
        else { throw LaunchError(message: "旧资料的迁移范围或防覆盖异常") }
        print("PASS isolated legacy rules and nodes, manual migration only, preserved originals")
    }

    static func verifyManagement(live: Instance, idle: Instance, state: Snapshot?) throws {
        let store = PrivateStore(directory: try testHome().appendingPathComponent("private-check"))
        let sample = Data("fixture-only-private-contents".utf8)
        try store.put(sample, name: "test")
        let file = store.directory.appendingPathComponent(store.path("test"))
        let attrs = try FileManager.default.attributesOfItem(atPath: file.path)
        guard try store.get("test") == sample, try Data(contentsOf: file) == sample,
              (attrs[.posixPermissions] as? NSNumber)?.intValue == 0o600,
              (try? store.put(sample, name: "test", replace: false)) == nil else {
            throw LaunchError(message: "本机资料权限或防覆盖异常")
        }
        try store.put(sample, name: "other")
        let otherFile = store.directory.appendingPathComponent(store.path("other"))
        try store.put(nil, name: "test")
        try FileManager.default.createSymbolicLink(at: file, withDestinationURL: otherFile)
        guard (try? store.get("test")) == nil, (try? store.put(sample, name: "test")) == nil else {
            throw LaunchError(message: "本机资料目录链接未拒绝")
        }
        let login = LoginFields(password: "synthetic-only", seed: "JBSWY3DPEHPK3PXP")
        try login.save("user@example.invalid")
        guard try LoginFields.load("USER@example.invalid")?.password == login.password else {
            throw LaunchError(message: "未从隔离目录读回本机资料")
        }
        try LoginFields().save("user@example.invalid")
        guard try LoginFields.load("user@example.invalid") == nil else { throw LaunchError(message: "未清除本机资料") }
        print("PASS isolated local file permissions, account roundtrip and link refusal")
        _ = try CredentialImport([ImportedCredential(email: "name@example.invalid", password: nil, seed: nil)]) { _ in
            throw LaunchError(message: "仅导入邮箱不应请求钥匙串")
        }
        let seed = "JBSWY3DPEHPK3PXP"
        let first = "First@example.invalid---- pass ! ----" + seed
        let rows = try ImportedCredential.parseList("\u{feff}" + first + "\r\n\n" + first + "\n" + "next@example.invalid----test----" + seed)
        guard rows.count == 2, rows[0].email == "first@example.invalid", rows[0].password == " pass ! ",
              rows[1].seed == seed else { throw LaunchError(message: "账号清单未正确解析") }
        for invalid in [first + "----extra", first + "\n" + first.replacingOccurrences(of: " pass ! ", with: "other"),
                        "mail@example.invalid----test----123456", "a@example.invalid----p", String(repeating: first + "\n", count: 501)] {
            guard (try? ImportedCredential.parseList(invalid)) == nil else { throw LaunchError(message: "清单应拒绝错误记录") }
        }
        var saved = [String: LoginFields]()
        let changes = try CredentialImport(rows) { saved[$0] }
        let failed = try? changes.save { fields, email in
            if email == rows[1].email { throw LaunchError(message: "fixture") }
            saved[email] = fields.password.isEmpty ? nil : fields
        }
        guard failed == nil, saved.isEmpty else { throw LaunchError(message: "钥匙串写入失败未回滚") }
        saved[rows[0].email] = LoginFields(password: " pass ! ")
        let summary = try CredentialImport(rows) { saved[$0] }.save { saved[$1] = $0 }
        guard summary.accounts == 2, summary.passwords == 1, summary.seeds == 2,
              saved[rows[0].email]?.seed == seed,
              (try? CredentialImport(rows) { _ in LoginFields(password: "conflict") }) == nil else {
            throw LaunchError(message: "私密字段合并异常")
        }
        let fields = LoginFields(seed: "gezdgnbv gy3tqojq gezdgnbv gy3tqojq")
        for (seconds, expected) in [(59.0,"287082"),(1111111109.0,"081804"),(1234567890.0,"005924")] {
            guard try fields.code(at: Date(timeIntervalSince1970: seconds)) == expected else {
                throw LaunchError(message: "验证器测试向量异常")
            }
        }
        guard (try? LoginFields(seed: "bad!").code()) == nil,
              let start = URL(string: "https://auth.openai.com/login?state=sample&redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback"),
              let callback = URL(string: "http://localhost:1455/auth/callback?state=sample&code=test"),
              LoginNavigation.callback(callback, for: start),
              !LoginNavigation.callback(URL(string: callback.absoluteString + "&state=sample")!, for: start),
              !LoginNavigation.callback(URL(string: callback.absoluteString + "&error=denied")!, for: start),
              !LoginNavigation.callback(URL(string: callback.absoluteString + "&code=more")!, for: start),
              !LoginNavigation.callback(URL(string: "http://localhost:1457/auth/callback?state=sample&code=test")!, for: start),
              !LoginNavigation.trusted(URL(string: "https://auth.openai.com.example.invalid/")!)
        else { throw LaunchError(message: "授权回调隔离异常") }
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        let clip = LoginClipboard(board: board)
        try clip.copy("sample")
        guard board.string(forType: .string) == "sample" else { throw LaunchError(message: "复制失败") }
        board.clearContents()
        board.setString("later", forType: .string)
        clip.clear()
        guard board.string(forType: .string) == "later" else { throw LaunchError(message: "错误清除了其他剪贴板内容") }
        try clip.copy("sample")
        clip.clear()
        guard board.string(forType: .string) == nil else { throw LaunchError(message: "未清除临时内容") }
        let name = "io.github.saksk-it.CodexDock.check." + UUID().uuidString
        guard let prefs = UserDefaults(suiteName: name) else { throw LaunchError(message: "无法创建临时设置") }
        defer { prefs.removePersistentDomain(forName: name) }
        let clock = Date.now
        let oldMark = clock.addingTimeInterval(-3600)
        let owner = state!.library[0], spare = state!.library[1]
        QualityMark.record(owner, now: oldMark, preferences: prefs)
        QualityMark.record(owner, now: clock, preferences: prefs)
        QualityMark.record(owner, previous: owner.options.flagged, now: clock.addingTimeInterval(120), preferences: prefs)
        let event = Activity(name: spare.name, title: "账号测智", message: "完成", accountID: owner.id)
        guard QualityMark.date(owner, preferences: prefs) == clock, QualityMark.date(spare, preferences: prefs) == nil,
              QualityMark.label(clock, now: clock).hasPrefix("今天 "),
              QualityMark.resolve(event, in: [owner,spare])?.id == owner.id,
              QualityMark.resolve(event, in: [spare]) == nil else {
            throw LaunchError(message: "最近标记时间或测智账号归属异常")
        }
        prefs.set(5, forKey: "refreshMinutes")
        var plan = RefreshPlan(preferences: prefs)
        guard plan.interval(live) == 300, plan.interval(idle) == 300 else { throw LaunchError(message: "刷新设置未迁移") }
        prefs.set(30, forKey: "liveSeconds")
        prefs.set(0, forKey: "poolSeconds")
        prefs.set(true, forKey: "retryQuota")
        let now = Date()
        plan.finish(live.id, failed: true, now: now)
        guard !plan.due(live, now: now.addingTimeInterval(59)), !plan.due(idle),
              plan.due(live, now: now.addingTimeInterval(61)) else { throw LaunchError(message: "重试间隔异常") }
        plan = RefreshPlan(preferences: prefs)
        plan.finish(live.id, failed: true, now: now)
        guard !plan.due(live, now: now.addingTimeInterval(299)) else { throw LaunchError(message: "重启后失败次数丢失") }
        plan.finish(live.id, failed: true, loginRequired: true, now: now)
        guard !plan.due(live, now: .distantFuture) else { throw LaunchError(message: "需要登录时不应自动重试") }
        plan.finish(live.id, now: now)
        guard plan.due(live, now: now.addingTimeInterval(31)) else { throw LaunchError(message: "运行中实例未恢复刷新") }
        plan.postpone(live.id, now: now.addingTimeInterval(31))
        guard !plan.due(live, now: now.addingTimeInterval(32)),
              plan.due(live, now: now.addingTimeInterval(62)) else { throw LaunchError(message: "停止排队后应等待下个刷新周期") }
        var scope = LibraryScope()
        scope.group = "开发"
        scope.tag = "工作"
        scope.quality = 2
        guard scope.matches(live, info: nil, failed: false), !scope.matches(idle, info: nil, failed: false)
        else { throw LaunchError(message: "组合筛选不正确") }
        let session = Session(id: "sample", title: "代码审查", cwd: "/example", status: "active", updated: nil, waiting: true)
        let entry = IndexedSession(instance: live, session: session, readAt: now)
        guard entry.matches("审查", status: 1, hidden: false), !entry.matches("审查", status: 1, hidden: true),
              !entry.matches("example", status: 0, hidden: true), !entry.matches("", status: 2, hidden: false),
              entry.matches("codex", status: 1, hidden: true) else { throw LaunchError(message: "会话过滤或隐私选项异常") }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(name)
        let archive = ReplyArchive(directory: folder)
        defer { try? FileManager.default.removeItem(at: folder) }
        let reply = Activity(name: "示例", title: "测试", message: "完成", reply: "只读示例")
        let other = Activity(name: "示例", title: "刷新", message: "忽略")
        guard let launch = Activity.terminal(["terminal", live.id], in: state),
              let resume = Activity.terminal(["terminal-resume-here", live.id, "private-id"], in: state),
              let failure = Activity.terminal(["terminal", idle.id], in: state, failure: "失败"),
              launch.matches("cli", filter: 0), !launch.matches("", filter: 1),
              resume.matches("恢复", filter: 0), !resume.matches("private-id", filter: 0),
              !resume.matches("", filter: 2), failure.matches(idle.name, filter: 2),
              reply.matches("只读示例", filter: 1), !reply.matches("刷新", filter: 1),
              Activity.terminal(["list"], in: state) == nil,
              Runtime.displayError("Error: 已占用\n\nCaused by:\n    would block") == "已占用"
        else { throw LaunchError(message: "终端操作、任务筛选或错误说明异常") }
        try archive.save([launch, other, reply])
        try archive.save([failure, resume, other, reply])
        let events = try archive.read()
        guard events.count == 1, events.first?.id == reply.id, events.first?.reply == reply.reply else {
            throw LaunchError(message: "任务记录读取错误")
        }
        try archive.clear()
        guard try archive.read().isEmpty else { throw LaunchError(message: "未清除临时存档") }
    }

    // Use disposable copies of this native build. Keep the production app, release
    // key and user data out of the fixture. Only the test copies are re-signed.
    static func verifyReplacement(in folder: URL, key: Curve25519.Signing.PrivateKey) throws {
        guard let source = ProcessInfo.processInfo.environment["CODEXDOCK_TEST_PACKAGE"] else {
            throw LaunchError(message: "缺少 Apple Silicon 测试包")
        }
        let fm = FileManager.default
        let home = folder.appendingPathComponent("临时 工作目录")
        try fm.createDirectory(at: home, withIntermediateDirectories: false)
        func run(_ path: String, _ args: [String]) throws {
            let task = Process()
            task.executableURL = URL(fileURLWithPath: path)
            task.arguments = args
            task.environment = ["PATH": "/usr/bin:/bin", "HOME": home.path, "CFFIXED_USER_HOME": home.path]
            try task.run()
            task.waitUntilExit()
            guard task.terminationStatus == 0 else { throw LaunchError(message: "临时升级测试失败 \(task.terminationStatus)") }
        }
        let app = home.appendingPathComponent("CodexDock.app")
        let bundle = home.appendingPathComponent("fixture.zip")
        let signer = key.publicKey.rawRepresentation
        try run("/usr/bin/ditto", ["-x", "-k", source, home.path])
        try signer.base64EncodedData().write(to: app.appendingPathComponent("Contents/Resources/update.pub"))
        func stamp(_ version: String) throws {
            for field in ["CFBundleVersion", "CFBundleShortVersionString"] {
                try run("/usr/bin/plutil", ["-replace", field, "-string", version, app.appendingPathComponent("Contents/Info.plist").path])
            }
            try run("/usr/bin/codesign", ["--force", "--options", "runtime", "--sign", "-", "--timestamp=none", app.path])
        }
        try stamp("1.2.3")
        try run("/usr/bin/ditto", ["-c", "-k", "--keepParent", app.path, bundle.path])
        try stamp("1.2.2")
        let zip = try Data(contentsOf: bundle)
        let hash = SHA256.hash(data: zip).map { String(format: "%02x", $0) }.joined()
        let message = Data("CodexDock-macos-arm64\n1.2.3\n\(zip.count)\n\(hash)\n".utf8)
        let checksum = Data("\(hash)  CodexDock-macos-arm64-1.2.3.zip\n".utf8)
        let update = try MacUpdate(version: "1.2.3", current: "1.2.2", zip: zip, checksum: checksum,
                                   signature: key.signature(for: message), key: signer)
        guard (try? update.replace(app, current: "1.2.1")) == nil else {
            throw LaunchError(message: "安装时未核对磁盘上的版本")
        }
        let backup = try update.replace(app, current: "1.2.2").appendingPathComponent("CodexDock.app")
        try MacUpdate.validate(backup, version: "1.2.2", key: signer)
        try MacUpdate.validate(app, version: "1.2.3", key: signer)
        let ui = app.appendingPathComponent("Contents/MacOS/CodexDock")
        try run(ui.path, ["--smoke-test"])
        try MacUpdate.exchange(app, backup)
        try MacUpdate.validate(app, version: "1.2.2", key: signer)
        try run(ui.path, ["--smoke-test"])
        print("Verified signed Apple Silicon replacement, startup and restoration")
    }

    static func verifyUpdater() async throws {
        let key = Curve25519.Signing.PrivateKey()
        let signer = key.publicKey.rawRepresentation
        let bytes = Data([80, 75, 3, 4, 12, 10, 54])
        let hash = SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
        let message = Data("CodexDock-macos-arm64\n1.2.3\n7\n\(hash)\n".utf8)
        let signature = try key.signature(for: message)
        func index(_ target: String, _ version: String, _ sig: Data) throws -> Data {
            try JSONSerialization.data(withJSONObject: [
                "target": target, "version": version, "size": bytes.count,
                "sha256": hash, "signature": sig.base64EncodedString()
            ] as [String: Any])
        }
        let valid = try index(Release.target, "1.2.3", signature)
        let winMessage = Data("CodexDock-windows-x86_64\n2.0.0\n7\n\(hash)\n".utf8)
        let windows = try index("CodexDock-windows-x86_64", "2.0.0", key.signature(for: winMessage))
        var requests = [String]()
        let discovered = try await ReleaseReader.latest(key: signer) { path in
            requests.append(path)
            if path.hasPrefix("https://api.github.com/") { throw URLError(.badServerResponse) }
            if path.hasSuffix("/latest.json") { return windows }
            return valid
        }
        guard requests == ["https://github.com/Saksk-IT/CodexDock/releases/latest/download/latest-macos-arm64.json"],
              discovered.version == "1.2.3", discovered.signature == signature,
              (try? Release.verified(windows, key: signer)) == nil,
              (try? Release.verified(index(Release.target, "1.2.4", signature), key: signer)) == nil,
              (try? Release.verified(valid, key: Data(repeating: 0, count: 32))) == nil else {
            throw LaunchError(message: "Mac 版本发现依赖其他平台，或接受了无效清单")
        }
        print("PASS Mac signed feed with unavailable API and unrelated Windows release")
        func accepts(_ target: String = "1.2.3", _ current: String = "1.2.2", zip: Data? = nil,
                     sig: Data? = nil, publicKey: Data? = nil) -> Bool {
            let checksum = Data("\(hash)  CodexDock-macos-arm64-\(target).zip\n".utf8)
            return (try? MacUpdate(version: target, current: current, zip: zip ?? bytes, checksum: checksum,
                                   signature: sig ?? signature, key: publicKey ?? signer)) != nil
        }
        guard Release.target == "CodexDock-macos-arm64", Release.maxBytes == 60 * 1024 * 1024,
              Release.valid("01.002.003"), !Release.valid("1.0.0\n"), !Release.valid("1.0.0-dev"),
              Release.newer("1.0.11", than: "1.0.9"), !Release.newer("1.0.1", than: "1.0.01"),
              Release.message("1.2.3", size: bytes.count, hash: hash) == message,
              Release.message("1.2.3", size: bytes.count, hash: "bad") == nil,
              Release.message("1.2.3", size: Release.maxBytes + 1, hash: hash) == nil,
              accepts(), !accepts("1.2.4"), !accepts("1.2.3","1.2.3"), !accepts("1.2.3","1.2.10"),
              !accepts(zip: bytes + Data([0])), !accepts(sig: Data(repeating: 0, count: 64)),
              !accepts(publicKey: Curve25519.Signing.PrivateKey().publicKey.rawRepresentation),
              !MacUpdate.validLocation(Bundle.main.bundleURL)
        else { throw LaunchError(message: "更新签名、目标版本或安装目录校验异常") }

        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let original = root.appendingPathComponent("original")
        let staged = root.appendingPathComponent("staged")
        defer { try? fm.removeItem(at: root) }
        try fm.createDirectory(at: original, withIntermediateDirectories: true)
        try fm.createDirectory(at: staged, withIntermediateDirectories: false)
        try bytes.write(to: staged.appendingPathComponent("synthetic"))
        try MacUpdate.exchange(original, staged)
        guard fm.fileExists(atPath: original.appendingPathComponent("synthetic").path) else {
            throw LaunchError(message: "更新交换失败")
        }
        try MacUpdate.exchange(original, staged)
        guard fm.fileExists(atPath: staged.appendingPathComponent("synthetic").path) else {
            throw LaunchError(message: "更新回滚失败")
        }
        try verifyReplacement(in: root, key: key)
    }

    static func verifyDrawings() async throws {
        let html = "<!DOCTYPE html><html><head><style>svg{width:100%}</style></head><body><svg viewBox=\"0 0 320 150\"><circle cx=\"160\" cy=\"75\" r=\"68\" fill=\"#2266cc\"/></svg></body></html>"
        let envelope = ReplyImage.document("说明\n```html\n" + html + "\n```")
        guard ReplyImage.html("示例 \u{1F426}<body>图</body> 结尾") == "<body>图</body>",
              SharedCore.drawing("文字 <svg></svg> 图片")?.source == "<svg></svg>",
              SharedCore.drawing("<svg>") == nil, SharedCore.drawing("") == nil,
              let envelope, envelope.contains("default-src 'none'"), envelope.contains("svg{width:100%}"),
              !envelope.contains("script-src 'unsafe-inline'"), envelope.hasSuffix(html), ReplyImage.html(html) == html,
              ReplyImage.document(html, play: true)?.contains("script-src 'unsafe-inline'") == true else {
            throw LaunchError(message: "HTML 绘图隔离异常")
        }
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let dir = root.appendingPathComponent("project")
        try fm.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }
        let file = dir.appendingPathComponent("local.svg")
        try Data("<svg><circle/></svg>".utf8).write(to: file)
        try fm.createSymbolicLink(at: dir.appendingPathComponent("link.svg"), withDestinationURL: file)
        try fm.copyItem(at: file, to: root.appendingPathComponent("outside.svg"))
        guard ReplyImage.linked("[图](\(file.path))", project: dir.path) != nil,
              ReplyImage.linked("[图](local.svg)", project: dir.path) != nil,
              ReplyImage.linked("[图](../outside.svg)", project: dir.path) == nil,
              ReplyImage.linked("[图](link.svg)", project: dir.path) == nil,
              ReplyImage.linked("[图](https://example.invalid/image.svg)", project: dir.path) == nil else {
            throw LaunchError(message: "会话绘图文件范围异常")
        }
        try await panel(ReplyView(event: Activity(name: "预览测试", title: "账号测智", message: "已完成", reply: html)),
                        page: "drawing", size: NSSize(width: 700, height: 470))
        let workspace = Workspace()
        let accounts = ["A", "B"].map { Instance(id: $0, name: "测试账号 " + $0, project: nil, home: "/example",
            workdir: "/example", pid: nil, options: Options(flagged: $0 == "B"), hasLogin: true, isAccount: true) }
        workspace.state = Snapshot(instances: [], desktop: nil, desktopError: nil, cli: nil, cliError: nil,
                                   models: [], efforts: [], library: accounts)
        let now = Date()
        defer { for account in accounts { UserDefaults.standard.removeObject(forKey: QualityMark.key(account.id)) } }
        for account in accounts { QualityMark.record(account, now: now) }
        let landscape = """
        <svg viewBox="0 0 320 188"><rect width="320" height="188" fill="#bbe9ff"/>
        <circle cx="239" cy="54" r="29" fill="#ffcf68"/>
        <path d="M0 101L54 36 111 74 130 56 187 101" fill="#6d9dbe"/>
        <path d="M0 118L96 86 179 38 251 102 320 81V188H0Z" fill="#2266cc"/>
        <path d="M0 112Q90 94 190 113T320 98V188H0Z" fill="#53b7c7"/>
        <path d="M0 124Q90 139 180 121T320 124V188H0Z" fill="#235077"/>
        <path d="M224 140h47l-9 8h-29Z" fill="#ff975a"/><path d="M247 105v32h-22Z" fill="white"/>
        <path d="M250 110v27h15Z" fill="#ffdd84"/></svg>
        """
        let scene = "<html><body style='margin:0;background:#bbe9ff'>" + landscape + "</body></html>"
        let svg = landscape.replacingOccurrences(of: "#bbe9ff", with: "#f9d6b7")
            .replacingOccurrences(of: "#6d9dbe", with: "#9e84af")
            .replacingOccurrences(of: "#2266cc", with: "#3d56b3")
            .replacingOccurrences(of: "#53b7c7", with: "#eb9987")
            .replacingOccurrences(of: "#235077", with: "#423b71")
            .replacingOccurrences(of: "#ffcf68", with: "#fff6c2")
            .replacingOccurrences(of: "<svg viewBox", with: "<svg preserveAspectRatio='xMidYMid slice' viewBox")
        let run = TestRun(id: UUID(), events: [
            Activity(name: accounts[0].name, title: "账号测智", message: "完成", reply: scene, ordinal: 0, accountID: "A"),
            Activity(name: accounts[1].name, title: "账号测智", message: "完成", reply: svg, ordinal: 1, accountID: "B"),
            Activity(name: "文字回复", title: "账号测智", message: "完成", reply: "普通文本", ordinal: 2),
            Activity(name: "未返回", title: "账号测智", message: "已取消", ordinal: 3, wasCancelled: true)
        ])
        let earlier = Calendar.current.date(bySettingHour: 2, minute: 0, second: 0, of: now)!
        let previous = Calendar.current.date(byAdding: .day, value: -1, to: now)!
        let legacy = Activity(name: accounts[0].name, title: "账号测智", message: "")
        guard QualityMark.label(earlier, now: now) == "今天 02:00", !QualityMark.label(previous, now: now).contains("今天"),
              QualityMark.resolve(legacy, in: accounts)?.id == "A",
              QualityMark.resolve(legacy, in: accounts + [accounts[0]]) == nil,
              QualityMark.resolve(run.events[0], in: Array(accounts.dropFirst())) == nil else {
            throw LaunchError(message: "标记时间或旧版账号识别失败")
        }
        let size = NSSize(width: 996, height: 678)
        try await panel(RunReplies(workspace: workspace, run: run), page: "drawings-batch", size: size)
        let pair = Array(run.events.prefix(2))
        let prompt = "用 SVG 画两张风景图，表现海面、远山和帆船。只返回完整的 SVG 代码。"
        let pending = QueuedTask(id: "pending", action: "test",
                                 parameters: ["model": "", "effort": "medium", "prompt": prompt],
                                 runID: run.id, ordinal: 2, total: 3, label: "自动化测试")
        let running = TestRun(id: run.id, events: pair, pending: [pending])
        guard running.total == 3, running.replies == 2, running.active else {
            throw LaunchError(message: "汇总查看的等待计数错误")
        }
        try await panel(RunReplies(workspace: workspace, run: running), page: "reply-comparison", size: size)
        let cards = pair.compactMap { frames["reply-card-" + $0.id.uuidString] }
        guard cards.count == 2, abs(cards[0].minY - cards[1].minY) < 1,
              abs(cards[1].minX - cards[0].maxX - 22) < 2, cards[0].height >= 384 else {
            throw LaunchError(message: "汇总查看的双列卡片尺寸错误 \(cards)")
        }
        print("PASS two reply cards, a pending account and live-only prompt")
    }

    static func verifyCallbacks() async throws {
        let listener = LoginCallbacks(ports: [.any])
        let first = JobControl(), second = JobControl()
        defer { listener.remove(first); listener.remove(second) }
        var received = [String]()
        func route(_ url: URL, _ name: String) -> Bool {
            guard LoginNavigation.queries(url, "state") == name, !received.contains(name) else { return false }
            received.append(name)
            return true
        }
        let port = try await listener.register(first) { route($0, "first") }
        guard try await listener.register(second, accept: { route($0, "second") }) == port else {
            throw LaunchError(message: "未共享回调端口")
        }
        let config = URLSessionConfiguration.ephemeral
        config.connectionProxyDictionary = [:]
        config.timeoutIntervalForRequest = 4
        let session = URLSession(configuration: config)
        defer { session.invalidateAndCancel() }
        func send(_ state: String) async throws -> Int {
            let url = URL(string: "http://127.0.0.1:\(port)/auth/callback?state=\(state)&code=fixture")!
            let (_, response) = try await session.data(from: url)
            return (response as? HTTPURLResponse)?.statusCode ?? -1
        }
        guard try await send("other") == 400, try await send("second") == 200,
              try await send("second") == 400 else { throw LaunchError(message: "回调未正确隔离") }
        listener.remove(second)
        guard try await send("first") == 200, received == ["second", "first"] else {
            throw LaunchError(message: "关闭第二个授权窗口影响了第一个窗口")
        }
    }

    static func verifyQueue(_ info: Account) async throws {
        let runner = Workspace()
        let items = (1...8).map { n in
            Instance(id: "fake-\(n)", name: "测试 \(n)", project: nil, home: "/example",
                     workdir: "/example", pid: nil, options: Options(), hasLogin: true, isAccount: true)
        }
        runner.state = Snapshot(instances: [], desktop: nil, desktopError: nil, cli: "/example",
                                cliError: nil, models: [], efforts: [], library: items)
        for item in items { runner.accounts[item.id] = info }
        let tests = Array(items.prefix(4)), refresh = Array(items.suffix(4))
        runner.enqueue(tests, action: "test")
        runner.enqueue(tests, action: "test")
        runner.enqueue(refresh)
        let pending = (Array(runner.executing.values) + runner.batch).filter { $0.action == "test" }
        guard runner.executing.values.filter({ $0.action == "account" }).count == 3,
              runner.batch.count == 2, runner.refreshSummary?.total == 4 else {
            throw LaunchError(message: "刷新与测智未独立调度")
        }
        // Cancel on the same actor before yielding. This must never call the client.
        runner.cancelQueue()
        for item in items { runner.cancel(item.id) }
        guard runner.executing.count == 6, pending.count == 4, Set(pending.map(\.runID)).count == 1,
              Set(pending.map(\.ordinal)) == Set(0..<4) else {
            throw LaunchError(message: "批次并发上限或去重异常")
        }
        for _ in 0..<50 where !runner.executing.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        let groups = TestRun.collect(runner.activities, pending: [])
        guard runner.jobs.isEmpty, runner.batch.isEmpty, runner.refreshSummary?.finished == true, groups.count == 1,
              groups.first?.cancelled == 4, groups.first?.total == 4 else {
            throw LaunchError(message: "批次取消记录不完整")
        }
    }

    static func verifyRegression(_ workspace: Workspace, _ a: Instance, _ b: Instance) throws {
        let run = UUID()
        let rows = (0..<12).map { index in
            Activity(name: "测试 \(index + 1)", title: "账号测智", message: "完成",
                     failed: index == 1, reply: index == 1 ? nil : "回复",
                     runID: run, ordinal: index, total: 12)
        }
        let legacy = Activity(name: "旧记录", title: "账号测智", message: "完成")
        let grouped = TestRun.collect(rows + [legacy, Activity(name: "旧记录二", title: "账号测智", message: "完成")], pending: [])
        var progress = RefreshProgress(total: 3)
        progress.finish()
        progress.finish(failed: true, needsLogin: true)
        progress.finish(cancelled: true)
        progress.finish()
        var scope = LibraryScope()
        scope.quality = 1
        guard grouped.count == 3, grouped[0].total == 12, grouped[0].replies == 11, grouped[0].failed == 1,
              progress.finished, progress.failed == 1, progress.cancelled == 1, progress.loginRequired == 1,
              scope.matches(b, info: nil, failed: false), !scope.matches(a, info: nil, failed: false),
              workspace.menuInstances.map(\.id) == [a.id], workspace.menuText(a, week: true).contains("48%"),
              workspace.menuText(b, week: true).contains("未绑定")
        else { throw LaunchError(message: "测智分组、刷新进度或实例菜单异常") }
        scope.quality = 2
        guard scope.matches(a, info: nil, failed: false), !scope.matches(b, info: nil, failed: false)
        else { throw LaunchError(message: "正常标记筛选异常") }

        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: folder) }
        let log = Journal(folder: folder)
        log.add("binding-status", "failed", error: "桌面锁 PID 100 /sensitive/dir private@example.invalid",
                profile: UUID().uuidString)
        log.add("private@example.invalid", "ok")
        let output = try log.snapshot()
        let stored = try Journal(folder: folder).snapshot()
        let text = String(decoding: try JSONSerialization.data(withJSONObject: stored), as: UTF8.self)
        guard output.count == 2, stored.count == 2, text.contains("desktop_pid_alive"),
              !text.contains("sensitive"), !text.contains("example.invalid") else {
            throw LaunchError(message: "诊断隐私检查未通过")
        }
        let hidden = "private@example.invalid"
        var sender = Account(email: hidden, plan: nil, workspace: nil, updated: 123, limits: nil,
                             warning: nil, message: nil, reply: nil, bridgeCompatible: true,
                             bridge: RecoveryBridge(helperVersion: "0.5.17", protocolVersion: 1,
                                                    adapterRevision: 1, helperStarted: 123))
        let target = RecoveryTarget(id: hidden, cwd: "/sensitive", project: hidden, turn: "privateTurn",
                                    state: "quota", sent: false)
        var saved = RecoveryBatch(previous: hidden, incoming: hidden, entries: [.init(target: target)])
        saved.entries[0].transition(to: .sent)
        for _ in 0..<15 {
            saved.entries[0].transition(to: .running)
            saved.entries[0].transition(to: .waiting)
        }
        log.trace(saved, .blocked, account: sender, reason: "dispatch_unconfirmed")
        log.trace(saved, .blocked, reason: hidden)
        sender.bridge = RecoveryBridge(helperVersion: hidden, protocolVersion: 1, adapterRevision: 1, helperStarted: 123)
        log.trace(saved, .inspect, account: sender)
        for _ in 0...Journal.capacity { log.add("list", "start") }
        log.flush()
        let reopened = Journal(folder: folder)
        let recent = try reopened.recoverySnapshot()
        let summary = String(decoding: try JSONSerialization.data(withJSONObject: recent), as: UTF8.self)
        guard try reopened.snapshot().count == Journal.capacity, recent.count == 1,
              recent.first?["attempted"] as? Int == 1, recent.first?["helper"] as? String == "0.5.17",
              summary.contains("dispatch_unconfirmed"), !summary.contains("sensitive"),
              !summary.contains("privateTurn"), !summary.contains(hidden) else {
            throw LaunchError(message: "恢复诊断被刷新日志挤出或包含敏感内容")
        }
        try log.clear()
        guard try log.snapshot().isEmpty, try log.recoverySnapshot().isEmpty,
              try Journal(folder: folder).recoverySnapshot().isEmpty else { throw LaunchError(message: "日志清空失败") }
        let xml = """
        <rss xmlns:sparkle="urn:example"><channel>
          <item><sparkle:shortVersionString>25.9.7</sparkle:shortVersionString></item>
          <item><sparkle:shortVersionString>26.2.5</sparkle:shortVersionString><sparkle:minimumSystemVersion>99.0</sparkle:minimumSystemVersion></item>
          <item><sparkle:shortVersionString>25.10.1</sparkle:shortVersionString><sparkle:hardwareRequirements>arm64</sparkle:hardwareRequirements></item>
          <item><sparkle:shortVersionString>29.1.0</sparkle:shortVersionString><sparkle:channel>beta</sparkle:channel></item>
        </channel></rss>
        """
        guard try DesktopUpdate.latest(Data(xml.utf8), system: .init(majorVersion: 15, minorVersion: 0, patchVersion: 0)) == "25.10.1"
        else { throw LaunchError(message: "桌面版更新源筛选不正确") }
    }

    static func verifyPaths() throws {
        let buttons = ["项目目录", "实例目录", "桌面版", "Codex CLI"].compactMap { frames[$0] }
        guard buttons.count == 4, let first = buttons.first, let divider = frames["divider"],
              abs(divider.minX - 211) <= 1, divider.width <= 1,
              buttons.allSatisfy({ abs($0.midX - first.midX) <= 0.5 && $0.width >= 22 && $0.height >= 22 })
        else { throw LaunchError(message: "目录按钮或分栏未对齐 \(frames)") }
    }

    static func capture(_ view: NSView, page: String) throws {
        view.layoutSubtreeIfNeeded()
        guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
            throw LaunchError(message: "窗口渲染失败")
        }
        view.cacheDisplay(in: view.bounds, to: bitmap)
        guard let data = bitmap.representation(using: .png, properties: [:]) else {
            throw LaunchError(message: "无法编码界面")
        }
        try data.write(to: URL(fileURLWithPath: "target/layout/\(page).png"))
    }

    static func verifyAccessGuide() async throws {
        let home = try testHome()
        let missing = home.appendingPathComponent("missing-project")
        guard AccessSetup.canOpenFolder(home), !AccessSetup.canOpenFolder(missing),
              !FileManager.default.fileExists(atPath: missing.path),
              let executable = Bundle.main.executableURL, !AccessSetup.canOpenFolder(executable),
              ["NSDesktopFolderUsageDescription", "NSDocumentsFolderUsageDescription"].allSatisfy({
                  (Bundle.main.infoDictionary?[$0] as? String)?.isEmpty == false
              }) else { throw LaunchError(message: "项目目录检查误报、写入文件或缺少授权用途") }
        let suite = "io.github.saksk-it.CodexDock.setup." + UUID().uuidString
        guard let prefs = UserDefaults(suiteName: suite) else { throw LaunchError(message: "无法读取测试设置") }
        defer { prefs.removePersistentDomain(forName: suite) }
        let regular = "io.github.saksk-it.CodexDock", beta = regular + ".recoverytest"
        prefs.set(true, forKey: "seenAccessGuide")
        prefs.set(1, forKey: AccessSetup.key(regular))
        guard AccessSetup.needed(prefs, id: regular), AccessSetup.needed(prefs, id: beta) else {
            throw LaunchError(message: "旧版权限引导阻止了首次检查")
        }
        AccessSetup.finish(prefs, id: regular)
        guard !AccessSetup.needed(prefs, id: regular), AccessSetup.needed(prefs, id: beta) else {
            throw LaunchError(message: "正式版和测试版的首次权限设置互相影响")
        }
        AccessSetup.finish(prefs, id: beta)
        let links = AccessPane.allCases.compactMap { $0.link }
        guard !AccessSetup.needed(prefs, id: beta), Set(links).count == 6,
              links.allSatisfy({ $0.scheme == "x-apple.systempreferences" }),
              AccessPane.apps.link?.query == "Privacy_AppBundles", AccessPane.disk.link?.query == "Privacy_AllFiles" else {
            throw LaunchError(message: "系统权限入口或再次启动状态错误")
        }
        let paused = Workspace(awaitingPermissions: true)
        paused.run()
        paused.scheduleRecovery()
        guard !paused.busy, paused.state == nil, paused.recoveryTasks.isEmpty else {
            throw LaunchError(message: "权限引导期间启动了后台任务")
        }
        try await panel(AccessGuide(firstLaunch: true), page: "permissions", size: NSSize(width: 980, height: 708))
        for (name, page) in [("access", AccessPane.accessibility), ("allowed", .accessibility), ("files", .files),
                             ("automation", .automation), ("notifications", .notifications), ("apps", .apps), ("disk", .disk)] {
            try await panel(AccessGuide(preview: page, allowed: name == "allowed"), page: "permissions-" + name,
                            size: NSSize(width: 980, height: 708))
        }
        print("PASS access setup migration, separate test builds, repeated launches, links and paused scheduler")
    }

    static func panel<Content: View>(_ view: Content, page: String, size: NSSize) async throws {
        let panel = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: .borderless,
                             backing: .buffered, defer: false)
        let content = NSHostingView(rootView: view
            .frame(width: size.width, height: size.height)
            .background(Color(nsColor: .windowBackgroundColor)))
        panel.contentView = content
        panel.setContentSize(size)
        panel.orderFront(nil)
        defer { panel.orderOut(nil) }
        try await Task.sleep(for: .milliseconds(350))
        try capture(content, page: page)
        if page == "drawing" || page == "drawings-batch" {
            func webViews(in view: NSView) -> [WKWebView] {
                if let web = view as? WKWebView { return [web] }
                return view.subviews.flatMap { webViews(in: $0) }
            }
            let views = webViews(in: content)
            guard views.count == (page == "drawing" ? 1 : 2) else { throw LaunchError(message: "汇总展示的绘图数量异常 \(views.count)") }
            for (index, web) in views.enumerated() {
                var rendered = false
                for _ in 0..<30 {
                    try await Task.sleep(for: .milliseconds(100))
                    guard !web.isLoading, let image = try? await web.takeSnapshot(configuration: nil),
                          let tiff = image.tiffRepresentation, let bitmap = NSBitmapImageRep(data: tiff),
                          let color = bitmap.colorAt(x: bitmap.pixelsWide / 2, y: bitmap.pixelsHigh / 2)?.usingColorSpace(.sRGB),
                          color.blueComponent > 0.55, color.blueComponent > color.redComponent + 0.25,
                          color.blueComponent > color.greenComponent + 0.15 else { continue }
                    let name = page == "drawing" ? "drawing-web" : "batch-web-\(index)"
                    try bitmap.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "target/layout/\(name).png"))
                    rendered = true
                    break
                }
                guard rendered else { throw LaunchError(message: "\(page) 的绘图 \(index) 未显示蓝色样本") }
            }
            try capture(content, page: page)
            print("PASS \(page) actual WebKit previews \(views.count)")
        }
    }

    static func chooseRemoval(_ item: Instance, in window: NSWindow) async throws {
        // Open the actual SwiftUI menu with a window-local event. Dispatch
        // only its fixture's specific action, never a global mouse click.
        guard let view = archivedMenu, view.window === window, view.bounds.width > 48 else {
            throw LaunchError(message: "找不到归档实例菜单")
        }
        let token = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification,
                                                           object: nil, queue: .main) { note in
            MainActor.assumeIsolated {
                guard let menu = note.object as? NSMenu else { return }
                RunLoop.main.perform(inModes: [.eventTracking, .default]) {
                    MainActor.assumeIsolated {
                        guard let submenu = menu.item(withTitle: item.name)?.submenu else {
                            menu.cancelTrackingWithoutAnimation()
                            print("Fixture menu entries: \(menu.items.map(\.title))")
                            return
                        }
                        menu.cancelTrackingWithoutAnimation()
                        submenu.update()
                        let index = submenu.indexOfItem(withTitle: "删除实例…")
                        guard index >= 0, submenu.item(at: index)?.isEnabled == true else {
                            print("Fixture actions: \(submenu.items.map(\.title))")
                            return
                        }
                        submenu.performActionForItem(at: index)
                        print("PASS archived instance menu action")
                    }
                }
            }
        }
        defer { NotificationCenter.default.removeObserver(token) }
        let rect = view.convert(view.bounds, to: nil)
        let point = NSPoint(x: rect.midX, y: rect.midY - 4)
        func mouse(_ type: NSEvent.EventType) throws -> NSEvent {
            guard let event = NSEvent.mouseEvent(with: type, location: point, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                    context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)
            else { throw LaunchError(message: "无法点击归档实例菜单") }
            return event
        }
        // The previous recovery test opens another app. The first posted click
        // can be consumed by activation. Send the press to this host directly,
        // with its release already queued for AppKit's nested tracking loop.
        let down = try mouse(.leftMouseDown)
        NSApp.postEvent(try mouse(.leftMouseUp), atStart: true)
        window.sendEvent(down)
        for _ in 0..<35 where window.attachedSheet == nil { try await Task.sleep(for: .milliseconds(60)) }
    }

    static func verifyRemoval(_ workspace: Workspace, in window: NSWindow) async throws {
        let home = try testHome()
        let previous = workspace.state
        defer {
            workspace.state = previous
            workspace.notice = nil
        }
        let fm = FileManager.default
        let project = home.appendingPathComponent("project")
        try fm.createDirectory(at: project, withIntermediateDirectories: false)
        let keep = project.appendingPathComponent("keep")
        try Data("keep".utf8).write(to: keep)
        guard try Runtime.read().records.isEmpty else { throw LaunchError(message: "需要空的测试实例目录") }
        _ = try Runtime.call(["create", "归档删除测试", project.path])
        _ = try Runtime.call(["create", "保留的同级实例"])
        _ = try Runtime.call(["contacts"], input: JSONEncoder().encode(["text":"demo@example.invalid"]))
        let initial = try Runtime.read()
        guard let unit = initial.instances.first(where: { $0.name == "归档删除测试" }),
              unit.home.hasPrefix(home.path + "/"), let account = initial.library.first else {
            throw LaunchError(message: "隔离实例创建失败")
        }
        let mark = QualityMark.key(account.id)
        defer { UserDefaults.standard.removeObject(forKey: mark) }
        workspace.state = initial
        for flag in [true,false,true] {
            workspace.change([account], action: flag ? "flag" : "unflag")
            for _ in 0..<100 where workspace.busy { try await Task.sleep(for: .milliseconds(50)) }
            guard let saved = try Runtime.read().library.first, saved.options.flagged == flag,
                  QualityMark.date(saved) != nil else { throw LaunchError(message: "测智标记未保存") }
        }
        print("PASS manual quality flags and timestamps")
        _ = try Runtime.call(["batch"], input: JSONSerialization.data(withJSONObject: ["ids":[unit.id],"action":"archive"] as [String:Any]))
        let archived = try Runtime.read()
        guard let item = archived.instances.first(where: { $0.id == unit.id }), item.options.archived else {
            throw LaunchError(message: "隔离实例归档失败")
        }
        workspace.state = archived
        let file = URL(fileURLWithPath: item.home).appendingPathComponent("fixture-only")
        let marker = Data(UUID().uuidString.utf8)
        try marker.write(to: file)
        // An inactive SwiftUI host can expose only the sheet's AX group.
        if !NSApp.isActive { try await reopenWorkspace() }
        for action in ["remove-cancel","remove-confirm"] {
            NSApp.activate()
            window.makeKeyAndOrderFront(nil)
            for _ in 0..<60 where !window.isKeyWindow || archivedMenu?.window !== window || window.attachedSheet != nil {
                try await Task.sleep(for: .milliseconds(50))
            }
            if let sheet = window.attachedSheet {
                if let surface = sheet.contentView { try capture(surface, page: "removal-blocked") }
                throw LaunchError(message: "归档操作前有其他弹窗，\(workspace.error ?? "无工作台错误")")
            }
            window.contentView?.layoutSubtreeIfNeeded()
            try await chooseRemoval(item, in: window)
            try await Task.sleep(for: .milliseconds(600))
            guard fm.fileExists(atPath: file.path) else { throw LaunchError(message: "未确认就删除了测试实例") }
            guard workspace.removal?.id == item.id else { throw LaunchError(message: "未触发目标实例的删除菜单操作") }
            guard let sheet = window.attachedSheet, var surface = sheet.contentView,
                  let button = action == "remove-cancel" ? removeCancel : removeConfirm,
                  button.window === sheet, button.bounds.width > 30,
                  workspace.removalBlock(item) == nil else {
                throw LaunchError(message: "删除确认页未显示可用的 \(action) 控件")
            }
            sheet.makeKeyAndOrderFront(nil)
            while let parent = surface.superview { surface = parent }
            try capture(surface, page: "remove-instance")
            let frame = button.convert(button.bounds, to: nil)
            let point = NSPoint(x: frame.midX, y: frame.midY)
            // Press only inside this disposable host. Looking up the native
            // control avoids a foreground change consuming synthetic events.
            // SwiftUI's virtual buttons can implement the AppKit selectors
            // without formally conforming to NSAccessibilityProtocol.
            let hit = sheet.accessibilityHitTest(sheet.convertPoint(toScreen: point)) as AnyObject?
            let label = action == "remove-cancel" ? "取消" : "删除实例"
            let matches = hit?.accessibilityIdentifier?() == action ||
                (hit?.accessibilityRole?() == .button &&
                 (hit?.accessibilityTitle?() == label || hit?.accessibilityLabel?() == label))
            if matches, hit?.accessibilityPerformPress?() == true {
                print("PASS native button \(action)")
            } else {
                // Queue the release for controls that track the press synchronously.
                for type in [NSEvent.EventType.leftMouseUp, .leftMouseDown] {
                    guard let event = NSEvent.mouseEvent(with: type, location: point, modifierFlags: [],
                           timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: sheet.windowNumber,
                           context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)
                    else { throw LaunchError(message: "无法模拟点击") }
                    if type == .leftMouseUp { NSApp.postEvent(event, atStart: true) }
                    else { sheet.sendEvent(event) }
                }
            }
            for _ in 0..<100 where workspace.removal != nil || workspace.busy || window.attachedSheet != nil {
                try await Task.sleep(for: .milliseconds(50))
            }
            guard workspace.removal == nil, workspace.error == nil else {
                throw LaunchError(message: "删除确认按钮 \(action) 操作失败，\(workspace.error ?? "未关闭")")
            }
            if action == "remove-cancel" {
                guard try Data(contentsOf: file) == marker, try Runtime.read().instances.count == 2 else {
                    throw LaunchError(message: "取消删除后数据异常")
                }
            }
        }
        let after = try Runtime.read()
        guard after.instances.count == 1, after.instances[0].id != item.id, after.library.first?.id == account.id,
              try Data(contentsOf: keep) == Data("keep".utf8), !fm.fileExists(atPath: file.path),
              let trash = workspace.testTrash, trash.lastPathComponent.hasPrefix(item.id),
              try Data(contentsOf: trash.appendingPathComponent("fixture-only")) == marker else {
            throw LaunchError(message: "隔离实例删除、废纸篓或项目保留异常，\(workspace.notice ?? "")")
        }
        try fm.moveItem(at: trash, to: home.appendingPathComponent("recovered-fixture"))
        print("PASS removal sheet, cancel, confirm, Trash retrieval and preserved project, sibling and account")
    }

    static func verifyRecovery(_ workspace: Workspace, item: Instance, in window: NSWindow) async throws {
        let id = item.id
        let global = RecoveryPlan.global
        defer {
            try? RecoveryPlan.remove(id)
            try? RecoveryPlan.remove(global)
            try? RecoveryVault.remove(RecoveryBatch.key(id))
            workspace.recoveryLog[id] = nil
            workspace.recoveryStatus[id] = nil
        }
        func row(_ i: Int, _ project: String, _ state: String = "quota", desktop: Bool = true) -> RecoveryTarget {
            RecoveryTarget(id: "thread-\(i)", cwd: "/example/\(project)", project: project, turn: "t\(i)",
                           state: state, sent: false, title: "会话 \(i)", desktop: desktop)
        }
        let one = row(1, "Project A"), two = row(2, "Project A"), three = row(3, "Project B")
        let done = row(4, "Project B", "completed"), waiting = row(5, "Project B", "waiting")
        let active = row(6, "Project C", "running")
        let all = [one, two, three, done, waiting, row(7, "Project C", "interrupted"), row(8, "CLI", desktop: false)]
        var plan = RecoveryPlan(targets: [one], backups: [id], logins: ["demo"], short: 5, week: 10,
                                prompt: "继续", quitDesktop: true)
        let legacy = try JSONDecoder().decode(RecoveryPlan.self, from: JSONEncoder().encode(plan))
        try verifyLegacySettings(legacy)
        let terminal = row(1, "Project A", desktop: false)
        var unknownOrigin = one
        unknownOrigin.desktop = nil
        guard !terminal.canSend, !unknownOrigin.canSend,
              legacy.pending([terminal, unknownOrigin]).isEmpty else {
            throw LaunchError(message: "旧规则不能自动恢复终端或来源不明的会话")
        }
        guard !legacy.options.automaticPool, !legacy.options.discover, legacy.limit == 1,
              legacy.pending(all).map(\.id) == [one.id] else { throw LaunchError(message: "旧配置扩大了范围") }
        plan.policy = RecoveryPolicy(mode: .multi, parallel: 2, serialDirectory: true, automaticPool: true, discover: true)
        try plan.save(global)
        guard try RecoveryPlan.load(id)?.limit == 2, !RecoveryPlan.override(id),
              plan.pending(all).map(\.id) == [one.id, two.id, three.id],
              (try? plan.checkActivity([waiting])) == nil, (try? plan.checkActivity([active])) == nil
        else { throw LaunchError(message: "全局规则、活动保护或桌面范围异常") }
        guard SharedCore.defaultPrompt == "ciallo", SharedCore.promptLimit == 4000,
              SharedCore.validModel("demo:1.0_2"), !SharedCore.validModel("-c"),
              !SharedCore.validModel("abc\0x"), !SharedCore.validModel(""),
              SharedCore.recoveryOrder([]).isEmpty,
              SharedCore.recoveryOrder(["a", "b", "b", "a"]) == [0, 1, 2, 3],
              SharedCore.recoveryOrder(["a", "a", "b", "b"]) == [0, 2, 1, 3],
              [-1, 0, 5, 11, .max].map(SharedCore.parallel) == [1, 1, 5, 10, 10] else {
            throw LaunchError(message: "共享调度顺序或并发限制异常")
        }
        var queue = RecoveryQueue([one, two, three, one], plan: plan)
        guard queue.take()?.id == one.id, queue.take()?.id == three.id, queue.take() == nil else {
            throw LaunchError(message: "项目轮转异常")
        }
        queue.finish(three.id)
        guard queue.take() == nil else { throw LaunchError(message: "同一目录并发超限") }
        queue.finish(one.id)
        guard queue.take()?.id == two.id, queue.take() == nil else { throw LaunchError(message: "重复派发任务") }
        plan.policy?.allowInterrupt = true
        let sent = RecoveryTarget(id: active.id, cwd: active.cwd, project: active.project, turn: active.turn,
                                  state: active.state, sent: true, desktop: true)
        guard (try? plan.checkActivity([active])) == nil, SharedCore.switchCountdown == 8,
              (try? plan.checkActivity([waiting])) == nil, (try? plan.checkActivity([sent])) == nil,
              (try? plan.checkActivity([row(9, "CLI", "running", desktop: false)])) == nil,
              (try? plan.checkActivity([row(10, "Project B", "unknown")])) == nil,
              (try? plan.checkActivity([row(11, "Project B", "future-state")])) == nil else {
            throw LaunchError(message: "旧规则不应中断运行中或等待交互的会话")
        }
        plan.policy?.mode = .single
        let active2 = row(12, "Project D", "running")
        let onlyOne = plan.pending([one, active, active2], canPause: true)
        guard onlyOne.map(\.id) == [active.id],
              (try? plan.checkActivity([one, active], allowing: onlyOne)) != nil,
              (try? plan.checkActivity([active, active2], allowing: onlyOne)) == nil,
              (try? plan.checkActivity([waiting, active], allowing: onlyOne)) == nil,
              plan.pending([active], skipping: [active.turn], canPause: true).isEmpty,
              plan.pending([sent], canPause: true).isEmpty,
              legacy.pending([active], canPause: true).isEmpty else {
            throw LaunchError(message: "单会话选择扩大了中断范围")
        }
        plan.policy?.excluded = [active.project]
        guard plan.pending([active], canPause: true).isEmpty,
              (try? plan.checkActivity([active], allowing: onlyOne)) == nil else {
            throw LaunchError(message: "已排除的活动会话不能被中断")
        }
        plan.policy?.excluded = [one.project]
        guard plan.options.excludes(one), plan.pending(all).map(\.id) == [three.id] else {
            throw LaunchError(message: "按项目排除的预览和派发范围不一致")
        }
        plan.policy?.excluded = [one.cwd]
        try plan.save(id)
        guard try RecoveryPlan.load(id)?.pending(all).map(\.id) == [three.id], plan.limit == 1 else {
            throw LaunchError(message: "独立规则和排除目录异常")
        }
        try RecoveryPlan.remove(id, disable: true)
        guard !RecoveryPlan.enabled(id) else { throw LaunchError(message: "停用后仍继承规则") }
        try RecoveryPlan.remove(id)
        guard try RecoveryPlan.load(id)?.options.mode == .multi else { throw LaunchError(message: "全局继承异常") }
        plan.policy?.excluded = []
        guard plan.pending(all, skipping: [one.turn]).first?.id == two.id else {
            throw LaunchError(message: "取消单条后错误跳过了新的轮次")
        }
        var batch = RecoveryBatch(previous: "second", incoming: "first", entries: [
            .init(target: one, phase: .done), .init(target: two, phase: .queued),
            .init(target: three, phase: .running, started: Date()), .init(target: active, phase: .waiting, started: Date())
        ], switched: true)
        var outcomes = RecoveryBatch(previous: "old", incoming: "new", entries: [
            .init(target: one, phase: .failed), .init(target: two, phase: .interrupted),
            .init(target: three, phase: .cancelled)
        ], switched: true)
        outcomes.close("test", interrupted: true)
        guard outcomes.totals.failed == 2, outcomes.totals.stopped == 1, outcomes.completed == 0,
              outcomes.entries.map(\.phase) == [.failed, .interrupted, .cancelled]
        else { throw LaunchError(message: "失败、中断与停止派发的统计或记录异常") }
        let counts = batch.totals
        let observation = [("active", true), ("active", false), ("systemError", false),
                           ("idle", true), ("notLoaded", false)]
        for (i, sample) in observation.enumerated() {
            let session = Session(id: "demo", title: "sample", cwd: nil, status: sample.0, updated: nil, waiting: sample.1)
            guard session.matchesStatus(i + 1), session.matchesStatus(0),
                  session.isActive == (i < 2), session.isWaiting == (i == 0)
            else { throw LaunchError(message: "会话筛选或活动判断异常") }
        }
        guard SharedCore.pageSize == 50, SharedCore.manualLimit == 12,
              counts.done == 1, counts.queued == 1, counts.running == 1,
              counts.waiting == 1, counts.unknown == 0, counts.stopped == 0,
              RecoveryBatch.Phase.queued.onClose(interruptedAfterSwitch: false) == .cancelled,
              RecoveryBatch.Phase.sent.onClose(interruptedAfterSwitch: false) == .uncertain,
              RecoveryBatch.Phase.done.onClose(interruptedAfterSwitch: true) == .done
        else { throw LaunchError(message: "恢复进度或中断保护异常") }
        print("PASS shared session filters, mixed progress counts and interrupted dispatch")
        let project = RecoveryLogFilter(directory: one.cwd)
        let thread = RecoveryLogFilter(thread: one.id)
        guard project.entries(in: batch).map(\.id) == [one.id, two.id],
              thread.entries(in: batch).map(\.id) == [one.id] else { throw LaunchError(message: "恢复日志过滤异常") }
        batch.entries[0].steps = [.init(phase: .accepted, date: Date().addingTimeInterval(-30)),
                                  .init(phase: .done, date: Date())]
        try RecoveryBatch.write([batch], for: id)
        let read = try RecoveryBatch.read(id)
        guard read.first?.entries.map(\.phase) == [.done, .uncertain, .uncertain, .uncertain],
              read.first?.result != nil else { throw LaunchError(message: "未结批次不能自动重发") }
        workspace.recoveryLog[id] = [batch]
        workspace.recoveryStatus[id] = "已切换账号 · 正在恢复原项目"
        workspace.selection = "recovery"
        try await Task.sleep(for: .milliseconds(350))
        guard var view = window.contentView else { throw LaunchError(message: "缺少恢复页") }
        while let parent = view.superview { view = parent }
        try capture(view, page: "recovery-progress")
        try await verifyRecoveryBoard(item, plan: plan, original: batch, stopped: outcomes, restored: read[0])
        workspace.selection = "overview"
        print("PASS recovery rules, inheritance, exclusions, approval guards, fairness, concurrency and interrupted log")
    }

    static func verifyRecoveryBoard(_ item: Instance, plan: RecoveryPlan, original: RecoveryBatch,
                                    stopped: RecoveryBatch, restored: RecoveryBatch) async throws {
        let model = Workspace()
        let others = ["接口开发", "单会话恢复", "文档"].enumerated().map { i, name in
            Instance(id: "unit-\(i)", name: name, project: nil, home: "/example", workdir: "/example",
                     pid: 221, options: Options(), hasLogin: true, accountId: "acct-\(i)",
                     email: "demo-\(i)@example.invalid", binding: "fixture", started: 100)
        }
        let items = [item] + others
        model.state = Snapshot(instances: items, desktop: "/example", desktopError: nil,
                               cli: "/example/cli", cliError: nil, models: [], efforts: [])
        let account = Account(email: "layout@example.invalid", plan: nil, workspace: nil,
                              updated: Date().timeIntervalSince1970, limits: nil, warning: nil,
                              message: nil, reply: nil, daily: nil, binding: "fixture", loginKey: "fixture")
        var delayed = RecoveryBatch(previous: "second", incoming: "first", entries: [
            original.entries[0], .init(target: original.entries[1].target, phase: .done),
            .init(target: original.entries[2].target, detail: "连接原会话超时，未发送。")
        ], result: "连接原会话超时，未发送。", switched: true)
        delayed.intent = try RecoveryIntent(item, bundle: "/example", plan: plan, account: account,
                                            desktop: RecoveryDesktop(item))
        delayed.intent?.automaticBinding = true
        delayed.blockedBy = "dispatch_deferred"
        var running = RecoveryBatch(previous: "previous", incoming: "acct-0", entries: [
            original.entries[0], .init(target: original.entries[1].target, phase: .checking),
            .init(target: original.entries[2].target)
        ], switched: true)
        var finished = RecoveryBatch(previous: "previous", incoming: "acct-1", entries: [original.entries[0]],
                                     result: "本轮完成", switched: true)
        let paused = RecoveryDisplay.batch(delayed, live: false)
        var attempted = delayed
        attempted.entries[2].attempted = true
        var missingReceipt = delayed
        missingReceipt.blockedBy = "dispatch_unconfirmed"
        guard paused.tone == .failure, paused.count.hasPrefix("2 / 3"), paused.detail.contains("超时"),
              paused.detail.contains("切号成功"), delayed.retryCount == 1, attempted.retryCount == 0,
              missingReceipt.retryCount == 0, restored.retryCount == 0,
              RecoveryDisplay.batch(attempted, live: false).title == "待核对",
              RecoveryDisplay.batch(restored, live: false).title == "待核对",
              RecoveryDisplay.batch(stopped, live: false).tone == .failure,
              RecoveryDisplay.batch(running, live: true).tone == .working,
              RecoveryDisplay.batch(finished, live: false).tone == .success,
              RecoveryDisplay.entry(restored.entries[1]).detail == "不重发",
              RecoveryDisplay.entry(delayed.entries[2]).detail == "未发送",
              RecoveryDisplay.entry(finished.entries[0]).detail == "已发送 1 次"
        else { throw LaunchError(message: "切号、执行、回执和未发送的显示状态不正确") }
        var totals = RecoveryDisplay.Counts()
        for batch in [delayed, running, finished] { totals.add(batch) }
        guard totals.total == 7, totals.pending == 2, totals.resumed == 4,
              totals.failed == 1, totals.uncertain == 0 else { throw LaunchError(message: "多实例会话统计出错") }
        let aborted = RecoveryBatch(previous: "previous", incoming: "first",
                                    entries: [.init(target: original.entries[2].target, phase: .cancelled)],
                                    result: "原桌面连接失败，未发送。")
        model.activities = [Activity(name: item.name, title: "自动换号续跑", message: aborted.result!,
                                     failed: true, runID: aborted.id)]
        let failed = RecoveryDisplay.batch(aborted, live: false, dispatchFailed: model.dispatchFailed(aborted))
        model.activities[0].wasCancelled = true
        guard failed.tone == .failure, failed.detail.contains("连接失败"),
              RecoveryDisplay.batch(aborted, live: false, dispatchFailed: model.dispatchFailed(aborted)).title == "已停止"
        else { throw LaunchError(message: "失败和主动停止未分开显示") }
        model.recoveryLog = [item.id: [delayed, restored], others[0].id: [running], others[1].id: [finished]]
        model.recoveryTasks[others[0].id] = Task {}
        defer { model.recoveryTasks.removeAll() }
        for width in [530, 770] {
            try await panel(RecoveryHub(workspace: model), page: "recovery-multi-\(width)",
                            size: NSSize(width: width, height: 695))
            for row in items {
                guard let bounds = frames["recovery-row-" + row.id], bounds.minX >= 20, bounds.maxX <= CGFloat(width) - 20,
                      bounds.height > 38, bounds.maxY <= 695 else { throw LaunchError(message: "多实例恢复行未显示或截断 \(width) \(row.id)") }
            }
        }
        try await panel(ScrollView { RecoveryHistory(workspace: model, items: items) }, page: "recovery-log",
                        size: NSSize(width: 535, height: 280))
        try await panel(ScrollView { RecoverySettings(workspace: model, item: item, selected: [], onClose: {}) },
                        page: "recovery-inline", size: NSSize(width: 535, height: 720))
        running.entries[1].transition(to: .sent)
        guard RecoveryDisplay.entry(running.entries[1]).title == "等待回执" else {
            throw LaunchError(message: "提交后未确认被误认为成功")
        }
        finished.entries[0].progressed = true
        guard RecoveryDisplay.batch(finished, live: false).tone == .neutral else {
            throw LaunchError(message: "跳过的任务被误认为恢复成功")
        }
        print("PASS recovery board, four instances, original receipt, retry scope and old logs")
    }

    static func verifyRouteTabs(_ workspace: Workspace, in window: NSWindow, view: NSView) async throws {
        guard let tabs = routeTabs, tabs.window === window else { throw LaunchError(message: "代理标签未显示") }
        let rect = tabs.convert(tabs.bounds, to: nil)
        for (index, x) in [(1, rect.midX), (2, rect.maxX - 30), (0, rect.minX + 25)] {
            let table = "route-table-\(index)"
            frames[table] = nil
            for kind in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                guard let event = NSEvent.mouseEvent(
                    with: kind, location: NSPoint(x: x, y: rect.midY), modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                    context: nil, eventNumber: index * 2 + (kind == .leftMouseDown ? 1 : 2),
                    clickCount: 1, pressure: kind == .leftMouseDown ? 1 : 0
                ) else { throw LaunchError(message: "无法构造代理标签点击事件") }
                NSApp.postEvent(event, atStart: false)
            }
            for _ in 0..<25 {
                if frames[table] != nil { break }
                try await Task.sleep(for: .milliseconds(60))
            }
            guard workspace.selection == "routes", let row = frames[table], row.width > 400 else {
                throw LaunchError(message: "代理范围切换失败 \(index)")
            }
            try capture(view, page: table)
        }
        print("PASS native instance, account and engine proxy tabs")
    }

    static func captureCompact(_ view: NSView, _ page: String) async throws {
        let prefs = UserDefaults.standard
        let previous = prefs.object(forKey: "showSidebar")
        defer { prefs.set(previous, forKey: "showSidebar") }
        prefs.set(false, forKey: "showSidebar")
        try await Task.sleep(for: .milliseconds(300))
        guard let divider = frames["divider"], abs(divider.maxX - 80) < 2 else {
            throw LaunchError(message: "未能收起侧栏 \(page)")
        }
        try capture(view, page: "compact-" + page)
    }

    static func verifyInstanceActions(_ click: () async throws -> Void) async throws {
        // Inspect the system menu attached to the fixture without invoking a command.
        @MainActor final class Contents { var titles = [String]() }
        let actual = Contents()
        let token = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification,
                                                           object: nil, queue: .main) { note in
            MainActor.assumeIsolated {
                guard let menu = note.object as? NSMenu else { return }
                RunLoop.main.perform(inModes: [.eventTracking, .default]) {
                    MainActor.assumeIsolated {
                        actual.titles = menu.items.filter { !$0.isSeparatorItem && !$0.isHidden }.map(\.title)
                        menu.cancelTrackingWithoutAnimation()
                    }
                }
            }
        }
        defer { NotificationCenter.default.removeObserver(token) }
        try await click()
        guard actual.titles == ["启动 CLI", "编辑实例", "设置代理", "会话恢复", "重启实例", "退出实例"] else {
            throw LaunchError(message: "实例菜单文字或顺序不符 \(actual.titles)")
        }
        print("PASS instance menu order and titles \(actual.titles.joined(separator: " / "))")
    }

    static func verifyInstanceList(_ view: NSView, _ workspace: Workspace) async throws {
        let prefs = UserDefaults.standard
        let previous = prefs.object(forKey: "overviewList")
        defer { prefs.set(previous, forKey: "overviewList") }
        prefs.set(true, forKey: "overviewList")
        try await Task.sleep(for: .milliseconds(400))
        try capture(view, page: "instance-list")
        try await captureCompact(view, "instance-list")
        let rows = workspace.active.compactMap { frames["instance-list-row-" + $0.id] }
        guard let table = frames["instance-list"], abs(table.width - 1136) < 3,
              abs(table.minX - 112) < 3, abs(table.height - 411) < 2, rows.count == 3,
              rows.enumerated().allSatisfy({ i, row in
                  abs(row.height - 123) < 1 && abs(row.minY - table.minY - 42 - CGFloat(i * 123)) < 1
              }) else { throw LaunchError(message: "实例列表表头、列宽或行高不符 \(rows)") }
        print("PASS three instance rows, 42 pt heading, 123 pt row and compact sidebar")
    }

    static func verifyMenuVariants(_ state: Snapshot?) async throws {
        let model = Workspace.tourExample(step: 2)
        let sample = model.active
        model.state = Snapshot(instances: sample, desktop: state?.desktop, desktopError: nil,
                               cli: state?.cli, cliError: nil, models: [], efforts: [])
        let running = Session(id: "r", title: "", cwd: nil, status: "active", updated: nil)
        let waiting = Session(id: "w", title: "", cwd: nil, status: "active", updated: nil, waiting: true)
        let page = History(threads: [waiting, running], cursor: nil)
        guard sample.count == 3, let pid = sample[0].pid, let other = sample[1].pid else {
            throw LaunchError(message: "缺少菜单栏样本")
        }
        model.menuCounts[sample[0].id] = SessionCounts(pid: pid, page: page)
        model.menuCounts[sample[1].id] = SessionCounts(pid: other, page: History(threads: [], cursor: nil))
        let menu = DockMenu(workspace: model)
        let size = NSSize(width: 344, height: 548)
        guard model.sessionBadge == "待处理 1 · 进行中 1", !model.menuCountsExpired else {
            throw LaunchError(message: "菜单栏未按实例显示有效会话")
        }
        try await panel(menu, page: "menu-three", size: size)
        for (i, item) in sample.enumerated() {
            try await panel(menu.instanceCommands(item, i + 1), page: "menu-action-\(i + 1)",
                            size: NSSize(width: 264, height: 278))
        }
        let keys = ["menuQuota", "menuWeek", "menuAllInstances", "menuSessions"]
        let prefs = UserDefaults.standard
        let original = keys.map { prefs.object(forKey: $0) }
        defer { for (key, value) in zip(keys, original) { prefs.set(value, forKey: key) } }
        for (name, options) in [("full", [true, true, true, true]), ("quota", [true, true, true, false]),
                                ("icon", [false, false, false, false]), ("one", [true, true, false, false]),
                                ("one-short", [true, false, false, false]),
                                ("short", [true, false, true, false])] {
            for (key, flag) in zip(keys, options) { prefs.set(flag, forKey: key) }
            try await panel(MenuLabel(workspace: model), page: "menu-label-" + name, size: NSSize(width: 620, height: 32))
        }
        prefs.set(true, forKey: "menuSessions")
        let previous = model.accounts.removeValue(forKey: sample[1].id)
        try await panel(menu, page: "menu-pending", size: size)
        model.accounts[sample[1].id] = previous
        model.menuCounts[sample[0].id] = SessionCounts(pid: pid, page: page, date: Date().addingTimeInterval(-120))
        guard model.menuCountsExpired, model.sessionBadge.isEmpty, model.counts(for: sample[0]) == nil,
              model.quotaInfo(sample[0])?.limits?.short == 76 else {
            throw LaunchError(message: "过期会话计数仍可见或影响了剩余额度")
        }
        try await panel(menu, page: "menu-expired", size: size)
        model.menuCounts.removeAll()
        try await panel(menu, page: "menu-offline", size: size)
        let empty = Workspace.tourExample(step: 0)
        try await panel(DockMenu(workspace: empty), page: "menu-empty", size: NSSize(width: 344, height: 308))
        print("PASS native menu labels, instance actions, expired counts, missing quota and empty state")
    }

    static func verifyWorkbenchLayouts(_ workspace: Workspace, in window: NSWindow) async throws {
        guard var view = window.contentView else { throw LaunchError(message: "找不到主视图") }
        while let parent = view.superview { view = parent }
        let accounts = workspace.accounts, state = workspace.state, selection = workspace.selection
        let logs = workspace.recoveryLog, sessions = workspace.layoutSessions, tab = workspace.detailTab
        let tasks = workspace.recoveryTasks, recoveryID = workspace.recoveryID
        let initial = UserDefaults.standard.object(forKey: "libraryCards")
        let preferences = UserDefaults.standard
        let originalMenu = preferences.object(forKey: "showMenuBar")
        let originalList = preferences.object(forKey: "overviewList")
        preferences.set(false, forKey: "overviewList")
        let originalSessions = preferences.object(forKey: "menuSessions")
        let originalBackground = preferences.object(forKey: "keepRunning")
        preferences.set(true, forKey: "showMenuBar")
        preferences.set(true, forKey: "menuSessions")
        preferences.set(true, forKey: "keepRunning")
        let priorGlobal = try RecoveryPlan.load(RecoveryPlan.global)
        defer {
            if let priorGlobal { try? priorGlobal.save(RecoveryPlan.global) }
            else { try? RecoveryPlan.remove(RecoveryPlan.global) }
        }
        let ids = ["proof-front", "proof-apis", "proof-tests"]
        let names = ["前端开发", "接口服务", "自动化测试"]
        let units = ids.enumerated().map { i, id in
            Instance(id: id, name: names[i], project: "/example/web-client", home: "/example/\(id)", workdir: "/example/web-client",
                     pid: i == 2 ? nil : 1001 + Int32(i), options: Options(favorite: i == 0), hasLogin: true,
                     accountId: "sample-\([5, 3, 0][i])", binding: "proof", started: i == 2 ? nil : 100)
        }
        workspace.state = Snapshot(instances: units, desktop: state?.desktop, desktopError: nil,
                                   cli: state?.cli, cliError: nil, models: [], efforts: [])
        defer {
            workspace.accounts = accounts
            workspace.state = state
            workspace.selection = selection
            workspace.recoveryLog = logs
            workspace.layoutSessions = sessions
            for id in ids { workspace.noteLaunchedNetwork(id, Data()) }
            workspace.recoveryTasks = tasks
            workspace.detailTab = tab
            workspace.recoveryID = recoveryID
            try? RecoveryPlan.remove(ids[0])
            UserDefaults.standard.set(initial, forKey: "libraryCards")
            preferences.set(originalMenu, forKey: "showMenuBar")
            preferences.set(originalList, forKey: "overviewList")
            preferences.set(originalSessions, forKey: "menuSessions")
            preferences.set(originalBackground, forKey: "keepRunning")
        }
        let delegate = DockDelegate()
        let isolated = Workspace(awaitingPermissions: true)
        delegate.workspace = isolated
        guard !delegate.applicationShouldTerminateAfterLastWindowClosed(NSApp) else {
            throw LaunchError(message: "后台运行选项未生效")
        }
        preferences.set(false, forKey: "keepRunning")
        guard delegate.applicationShouldTerminateAfterLastWindowClosed(NSApp) else {
            throw LaunchError(message: "空闲时未响应关闭窗口后退出")
        }
        isolated.busy = true
        guard !delegate.applicationShouldTerminateAfterLastWindowClosed(NSApp) else {
            throw LaunchError(message: "关闭工作台不能打断未完成的任务")
        }
        preferences.set(true, forKey: "keepRunning")
        func click(_ probe: NSView?, dx: CGFloat? = nil, top: CGFloat? = nil) async throws {
            guard let probe, probe.window === window else { throw LaunchError(message: "缺少界面切换控件") }
            let rect = probe.convert(probe.bounds, to: nil)
            for kind in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                guard let event = NSEvent.mouseEvent(
                    with: kind, location: NSPoint(x: rect.minX + (dx ?? rect.width / 2), y: top.map { rect.maxY - $0 } ?? rect.midY),
                    modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                    context: nil, eventNumber: 1, clickCount: 1, pressure: kind == .leftMouseDown ? 1 : 0
                ) else { throw LaunchError(message: "无法切换视图") }
                NSApp.postEvent(event, atStart: false)
            }
            try await Task.sleep(for: .milliseconds(340))
        }
        let now = Date().timeIntervalSince1970
        let samples = ["mika.studio", "nora.studio", "alex.studio", "remy.studio", "noah.studio", "lin.studio",
                       "jo.studio", "evan.studio", "very-long-address-for-layout+development"]
        var library: [Instance] = []
        // Keep the five-hour sort keys tied while measuring the card frames by ID.
        for index in 0..<23 {
            let name = index < samples.count ? samples[index] : "tester\(index)"
            let mail = name + "@example.com", id = "sample-\(index)"
            let owner = units.first { $0.accountId == id }?.id
            let item = Instance(id: id, name: mail, project: nil, home: "/example", workdir: "/example", pid: nil,
                                options: Options(flagged: index == 6), hasLogin: index != 7, isAccount: true,
                                ownerId: owner, email: mail, binding: index == 7 ? nil : "proof")
            library.append(item)
            if index == 7 { continue }
            let short: [Double] = [100, 100, 100, 8, 63, 76, 1.25, 0]
            let week: [Double] = [86, 72, 51, 48, 32, 64, 99, 0]
            let sky: [Double] = [74, 60, 36, 55, 45, 82, 0.3, 0]
            let n = index % 8
            let days: [Double] = [122, 53, 96, 33, 48, 78, 72, 0]
            let limits = Limits(short: short[n], week: week[n], shortReset: nil, weekReset: now + days[n] * 3600,
                                allowed: true, credits: 1, expiry: nil)
            let trial = SkydiveQuota.Trial(remaining: sky[n], exhausted: false, minutes: Int((sky[n] * 0.6).rounded()), resetAt: nil, willReset: true)
            workspace.accounts[id] = Account(email: mail, plan: "plus", workspace: nil, updated: now, limits: limits,
                                             warning: nil, message: nil, reply: nil, binding: "proof", loginKey: id, skydive: .init(endsAt: now + 900000, trial: trial))
        }
        workspace.state?.library = library
        UserDefaults.standard.set(true, forKey: "libraryCards")
        workspace.selection = "library"
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
        for (width, count) in [(800, 2), (1032, 3), (1280, 3)] {
            window.setContentSize(NSSize(width: width, height: 800))
            try await Task.sleep(for: .milliseconds(480))
            let cards = (0...count).compactMap { frames["wall-card-sample-\($0)"] }
            let meters = ["5 小时", "本周", "Skydive"].compactMap { frames["wall-\($0)-sample-0"] }
            try capture(view, page: width == 1280 ? "account-wall" : "account-wall-\(width)")
            guard cards.count == count + 1, cards[0].height == 214,
                  cards.prefix(count).allSatisfy({ abs($0.minY - cards[0].minY) < 1 && $0.maxX <= CGFloat(width) - 30 }),
                  (1..<count).allSatisfy({ cards[$0].minX >= cards[$0 - 1].maxX + 9 }),
                  cards[count].minY > cards[0].maxY, abs(cards[count].minX - cards[0].minX) < 1,
                  meters.count == 3, (1...2).allSatisfy({ meters[$0].minY >= meters[$0 - 1].maxY - 1 }),
                  meters.allSatisfy({ cards[0].contains($0) && $0.width >= cards[0].width - 34 })
            else { throw LaunchError(message: "账号墙列数或额度排列不符 \(width) \(cards) \(meters)") }
        }
        workspace.state?.library = Array(library.prefix(8))
        try await Task.sleep(for: .milliseconds(380))
        guard workspace.authorizedPool.count == 4 else { throw LaunchError(message: "未授权账号混入备用列表") }
        try capture(view, page: "account-wall-eight")
        try await click(tableMode)
        guard !UserDefaults.standard.bool(forKey: "libraryCards") else { throw LaunchError(message: "切换列表失败") }
        try capture(view, page: "account-table")
        try await captureCompact(view, "account-table")
        try await Task.sleep(for: .milliseconds(300))
        try await click(wallMode)
        guard UserDefaults.standard.bool(forKey: "libraryCards") else { throw LaunchError(message: "切换账号墙失败") }
        workspace.selection = "settings"
        try await Task.sleep(for: .milliseconds(400))
        for (index, key) in ["客户端", "后台刷新", "任务记录", "版本"].enumerated() {
            if index > 0 { try await click(settingsTabs, dx: [0, 80, 182, 280][index]) }
            try capture(view, page: "preferences-\(index)")
            guard let panel = frames["settings-panel-" + key], abs(panel.width - 1004) < 5,
                  abs(panel.minX - 244) < 4 else { throw LaunchError(message: "设置卡片宽度或标签异常 \(key) \(String(describing: frames["settings-panel-" + key]))") }
        }
        try await click(settingsTabs, dx: 12)
        try await captureCompact(view, "preferences")
        do {
            let saved = (workspace.activities, workspace.jobs, workspace.batch, workspace.executing)
            defer {
                (workspace.activities, workspace.jobs, workspace.batch, workspace.executing) = saved
            }
            let example = Workspace.tourExample(step: 4)
            guard var waiting = example.executing.values.first, let queued = example.batch.first else {
                throw LaunchError(message: "缺少测试批次")
            }
            var events = example.activities
            events[0].accountID = units[0].accountId
            events[1].accountID = units[1].accountId
            waiting.accountID = units[2].accountId
            events.swapAt(0, 1)
            workspace.activities = events
            workspace.jobs = example.jobs
            workspace.executing = [waiting.id: waiting]
            workspace.batch = [queued]
            workspace.selection = "activities"
            try await Task.sleep(for: .milliseconds(470))
            let members = (0..<3).compactMap { frames["task-member-\($0)"] }
            let queueKey = "task-live-" + queued.label
            guard let disclosure = frames["task-disclosure-" + waiting.runID.uuidString],
                  let queue = frames[queueKey], members.count == 3,
                  members.enumerated().allSatisfy({ index, member in
                    abs(member.height - 42) < 1 && abs(member.minY - disclosure.maxY - 42 * CGFloat(index)) < 1
                  }), abs(queue.minY - members[2].maxY) < 1 else {
                throw LaunchError(message: "任务批次的行高、顺序或队列位置不正确 \(members)")
            }
            try capture(view, page: "activities-eight")
            try await click(view, dx: disclosure.midX, top: disclosure.midY)
            guard let collapsed = frames[queueKey], abs(collapsed.minY - disclosure.maxY) < 1 else {
                throw LaunchError(message: "任务批次无法收起")
            }
            try await click(view, dx: disclosure.midX, top: disclosure.midY)
            guard frames[queueKey] == queue, workspace.batch.count == 1,
                  workspace.executing[waiting.id]?.runID == waiting.runID else {
                throw LaunchError(message: "展开任务批次改变了排队或执行中的任务")
            }
            try await captureCompact(view, "activities")
            print("PASS task batch reply order, pending account, collapse and expand")
        }
        print("PASS native account wall, list switch and four settings tabs")
        let titles = ["修复购物车数量更新", "补充下单流程测试", "检查接口兼容性", "修正日报汇总",
                      "核对退款逻辑", "检查请求超时策略", "导出回归测试报告", "整理组件文档"]
        let folders = ["web-client", "web-client", "order-service", "daily-report", "order-service", "api-service", "e2e-suite", "web-client"]
        let status = ["active", "notLoaded", "active", "notLoaded", "completed", "completed", "completed", "completed"]
        let owners = [0, 0, 0, 0, 0, 1, 2, 0]
        for i in titles.indices {
            let entry = Session(id: "proof-\(i)", title: titles[i], cwd: "/example/" + folders[i],
                                status: status[i], updated: now - Double(i * 60), waiting: i == 2)
            workspace.layoutSessions.append(IndexedSession(instance: units[owners[i]], session: entry,
                                                           readAt: Date(), number: owners[i] + 1))
        }
        let phases: [RecoveryBatch.Phase] = [.running, .queued, .waiting, .done, .uncertain]
        let entries = [0, 1, 2, 4, 3].enumerated().map { i, n in
            RecoveryBatch.Entry(target: RecoveryTarget(id: "proof-\(n)", cwd: "/example/" + folders[n], project: folders[n],
                                                       turn: "turn-\(n)", state: "quota", sent: false, title: titles[n], desktop: true),
                                phase: phases[i])
        }
        let batch = RecoveryBatch(previous: "example", incoming: "sample-5", entries: entries, switched: true)
        try RecoveryPlan(targets: [], backups: [], logins: [], short: 5, week: 10, prompt: RecoveryPlan.standardPrompt,
                         quitDesktop: false, policy: RecoveryPolicy(mode: .multi, parallel: 3, serialDirectory: true, automaticPool: true)).save(ids[0])
        try RecoveryPlan(targets: [], backups: [], logins: [], short: 5, week: 10, prompt: RecoveryPlan.standardPrompt,
                         quitDesktop: false, policy: RecoveryPolicy(mode: .notify, automaticPool: true)).save(RecoveryPlan.global)
        workspace.recoveryLog[ids[0]] = [batch]
        workspace.recoveryTasks[ids[0]] = Task {}
        workspace.selection = "sessions"
        try await Task.sleep(for: .milliseconds(440))
        try capture(view, page: "session-unselected")
        if let row = frames["sessions-row-proof-6"] { try await click(view, dx: row.minX + 26, top: row.midY) }
        try capture(view, page: "session-list")
        guard frames["session-selected-proof-6"] != nil else { throw LaunchError(message: "无法勾选会话") }
        guard let table = frames["sessions-table"], abs(table.minX - 244) < 3, abs(table.width - 1004) < 4,
              let first = frames["sessions-row-proof-0"], first.height == 61,
              let scope = frames["sessions-scope"], let search = frames["sessions-search"],
              scope.maxX < search.minX, search.maxX <= 1249
        else { throw LaunchError(message: "会话表格或搜索框未对齐") }
        try await captureCompact(view, "sessions")
        workspace.selection = ids[0]
        workspace.detailTab = 1
        try await Task.sleep(for: .milliseconds(450))
        try capture(view, page: "instance-recent")
        guard let recent = frames["recent-table"], abs(recent.width - table.width) < 3,
              frames["recent-row-proof-0"]?.height == 67 else { throw LaunchError(message: "最近会话未显示紧凑表格") }
        try await captureCompact(view, "recent")
        try await Task.sleep(for: .milliseconds(280))
        guard let restored = frames["recent-table"], abs(restored.width - recent.width) < 2,
              abs(restored.minX - recent.minX) < 2 else {
            throw LaunchError(message: "展开侧栏后最近会话表格越界 \(String(describing: frames["recent-table"]))")
        }
        try await click(recentDone)
        try capture(view, page: "instance-done")
        guard let done = frames["recent-table"], done.height < recent.height, done.height >= 177
        else { throw LaunchError(message: "已完成筛选未缩小会话表格") }
        workspace.detailTab = 2
        try await Task.sleep(for: .milliseconds(460))
        try capture(view, page: "instance-recovery")
        workspace.recoveryID = nil
        workspace.selection = "recovery"
        try await Task.sleep(for: .milliseconds(460))
        try capture(view, page: "session-recovery")
        guard let scoped = frames["batch-scoped"], let global = frames["batch-global-" + ids[0]],
              abs(scoped.minX - 244) < 3, abs(scoped.width - table.width) < 3,
              abs(global.minX - scoped.minX) < 2, abs(global.width - scoped.width) < 2,
              entries.allSatisfy({ frames["batch-row-" + $0.id]?.height == 44 &&
                                    frames["batch-local-row-" + $0.id]?.height == 59 })
        else { throw LaunchError(message: "全局或分实例恢复表格列宽、行高不符") }
        try await captureCompact(view, "recovery")
        workspace.selection = ids[0]
        workspace.detailTab = 2
        try await Task.sleep(for: .milliseconds(400))
        try await captureCompact(view, "instance-recovery")
        for (i, name) in [(1, "recovery-idle"), (2, "recovery-stopped")] {
            workspace.selection = ids[i]
            workspace.detailTab = 2
            try await Task.sleep(for: .milliseconds(450))
            try capture(view, page: name)
            guard let panel = frames["recovery-empty-" + ids[i]], abs(panel.width - table.width) < 3,
                  abs(panel.height - 303) < 1, abs(panel.minY - 371) < 4 else {
                throw LaunchError(message: "恢复空状态布局异常 \(name) \(String(describing: frames["recovery-empty-" + ids[i]]))")
            }
        }
        print("PASS active and stopped instances without a recovery batch")
        workspace.recoveryTasks[ids[0]] = nil
        try await panel(RecoverySettings(workspace: workspace, item: units[0], selected: []),
                        page: "instance-rule", size: NSSize(width: 742, height: 692))
        workspace.selection = ids[0]
        try await panel(InstanceEditor(draft: Draft(units[0]), workspace: workspace), page: "edit-instance-scoped",
                        size: NSSize(width: 620, height: 598))
        workspace.selection = "overview"
        try await panel(InstanceEditor(draft: Draft(units[0]), workspace: workspace), page: "edit-instance",
                        size: NSSize(width: 600, height: 590))
        var profile = Draft(library[1])
        profile.name = "备用开发"
        profile.options.tags = ["文档", "测试"]
        profile.options.group = "备用组"
        try await panel(AccountEditor(draft: profile, workspace: workspace), page: "edit-account",
                        size: NSSize(width: 600, height: 590))
        let form = NSSize(width: 600, height: 590)
        try await panel(ImportAccounts(workspace: workspace, imported: {}), page: "import-accounts", size: form)
        let exportScope = ExportScope(visible: Array(library.prefix(8)), selected: [])
        try await panel(ExportAccounts(workspace: workspace, scope: exportScope), page: "export-accounts", size: form)
        try await panel(RefreshReceipt(result: RefreshProgress(total: 8, completed: 8, failed: 1, loginRequired: 1), review: {}),
                        page: "refresh-result", size: NSSize(width: 594, height: 260))
        try await panel(BindingSheet(workspace: workspace, unit: units[0]), page: "switch-table",
                        size: NSSize(width: 750, height: 640))
        let sampleNodes = ["东京 01", "新加坡 02", "首尔 03"].enumerated().map { offset, name in
            ProxyNode(id: "sample-\(offset)", name: name, kind: offset == 1 ? "VLESS" : "Trojan")
        }
        workspace.noteLaunchedNetwork(ids[0], Data(#"{"pid":1001,"started":99,"proxy":"direct"}"#.utf8))
        guard workspace.currentNetwork(units[0]) == nil else { throw LaunchError(message: "复用的进程号不应沿用上次启动网络") }
        workspace.noteLaunchedNetwork(ids[0], Data(#"{"pid":1001,"started":100,"proxy":""}"#.utf8))
        guard workspace.networkTitle(units[0]) == "默认网络", workspace.currentNetwork(units[1]) == nil else {
            throw LaunchError(message: "实例网络回执归属不正确")
        }
        try await panel(InstanceRoutePanel(workspace: workspace, item: units[0], nodes: sampleNodes,
                                           client: .constant(sampleNodes[2].route), backgroundRoute: .constant("")),
                        page: "instance-network", size: NSSize(width: 600, height: 574))
        let baseDate = Date().addingTimeInterval(-420)
        var record = batch
        record.started = baseDate
        Journal.shared.trace(record, .verified)
        Journal.shared.trace(record, .ready)
        for i in record.entries.indices {
            let phase = record.entries[i].phase
            record.entries[i].steps = [.init(phase: phase, date: Date().addingTimeInterval(Double(i)))]
        }
        try await panel(InstanceBatchLog(workspace: workspace, item: units[0], batch: record) {
            RecoveryBatchDetail(workspace: workspace, item: units[0], batch: record)
        }, page: "instance-log", size: NSSize(width: 820, height: 638))
        try await verifyInstancePanels(workspace, unit: units[0], account: library[5])
        // Give each row its own series and verify column totals without proportional rounding.
        let series = [
            [4000, 5800, 7200, 3800, 6100, 8300, 7200],
            [2500, 5600, 6200, 2200, 3500, 6400, 4800],
            [4000, 4900, 5700, 3700, 3700, 5200, 3600],
            [19400, 28600, 37300, 17500, 37300, 47900, 32400],
            [3000, 4900, 3700, 1800, 2900, 2900, 2000],
            [10000, 16000, 21000, 12000, 17000, 25400, 18600],
            [2100, 2200, 3900, 2000, 2500, 1900, 1400]
        ]
        let expected = [45000, 68000, 85000, 43000, 73000, 98000, 70000]
        for (index, values) in series.enumerated() {
            let days = values.enumerated().map { slot, tokens -> UsageDay in
                let date = Calendar.current.date(byAdding: .day, value: slot - 6, to: Date())!
                return UsageDay(date: date.formatted(Date.ISO8601FormatStyle(timeZone: .current).year().month().day()),
                                tokens: tokens)
            }
            guard var account = workspace.quotaInfo(library[index]) else { throw LaunchError(message: "用量样本未载入") }
            // Exercise live reset clocks on the instance cards after measuring the library.
            if let minutes = [3: 48, 5: 136][index], let old = account.limits {
                let limits = Limits(short: old.short, week: old.week, shortReset: now + Double(minutes * 60),
                                    weekReset: old.weekReset, allowed: true, credits: 1, expiry: nil)
                account = Account(email: account.email, plan: account.plan, workspace: nil, updated: now, limits: limits,
                                  warning: nil, message: nil, reply: nil, binding: "proof", skydive: account.skydive)
            }
            account.daily = days
            workspace.setInfo(account, for: library[index])
        }
        let weeks = library.prefix(8).map { SharedCore.week(workspace.quotaInfo($0)?.daily) }
        guard SharedCore.usageReport(weeks, fullWeek: false).trend == expected.map(Optional.some) else {
            throw LaunchError(message: "每日用量合计不符")
        }
        workspace.selection = "usage"
        try await Task.sleep(for: .milliseconds(400))
        try capture(view, page: "usage-returned")
        try await captureCompact(view, "usage")
        workspace.selection = "overview"
        try await Task.sleep(for: .milliseconds(400))
        try capture(view, page: "overview-three")
        try await captureCompact(view, "overview")
        try await Task.sleep(for: .milliseconds(300))
        try await verifyInstanceList(view, workspace)
        frames.removeValue(forKey: "instance-actions")
        workspace.selection = ids[0]
        try await Task.sleep(for: .milliseconds(400))
        try capture(view, page: "unit-bound")
        guard let actions = frames["instance-actions"], actions.width == 39, actions.height == 35 else {
            throw LaunchError(message: "找不到实例操作菜单")
        }
        try await verifyInstanceActions { try await click(view, dx: actions.midX, top: actions.midY) }
        try await captureCompact(view, "unit")
        try await verifyNetworkViews(workspace, units, nodes: sampleNodes, view: view)
        try await verifyMenuVariants(workspace.state)
        let spare = library[1]
        workspace.setInfo(nil, for: spare, warning: "请先在此实例登录", needsLogin: true)
        var changed = spare
        changed.binding = "changed"
        guard workspace.previousQuota(spare)?.short == 100, workspace.previousQuota(changed) == nil,
              workspace.quotaInfo(spare) == nil, workspace.choices(for: units[0], rule: SwitchRule(), now: Date())
                .first(where: { $0.id == spare.id })?.fit != .ready else {
            throw LaunchError(message: "登录失效后的历史额度被误用于推荐或其他身份")
        }
        workspace.setInfo(nil, for: spare)
        print("PASS native global and instance sessions, completed tab and recovery progress tables")
    }

    static func verifyNetworkViews(_ workspace: Workspace, _ units: [Instance], nodes: [ProxyNode], view: NSView) async throws {
        let prior = workspace.state, oldNetwork = workspace.layoutNetwork
        let keys = nodes.map { "node-name-" + $0.route }
        let oldNames = keys.map { UserDefaults.standard.object(forKey: $0) }
        defer {
            workspace.state = prior
            workspace.layoutNetwork = oldNetwork
            for (key, name) in zip(keys, oldNames) { UserDefaults.standard.set(name, forKey: key) }
        }
        for (key, node) in zip(keys, nodes) { UserDefaults.standard.set(node.name, forKey: key) }
        let routes = [nodes[2].route, nodes[0].route, nodes[1].route]
        let assigned = units.enumerated().map { i, unit in
            Instance(id: unit.id, name: unit.name, project: unit.project, home: unit.home, workdir: unit.workdir,
                     pid: unit.pid, options: Options(proxy: routes[i]), hasLogin: true,
                     accountId: unit.accountId, binding: unit.binding, started: unit.started)
        }
        workspace.layoutNetwork = EngineStatus(nodes: nodes, ports: [:], installed: true)
        workspace.noteLaunchedNetwork(units[1].id, Data(#"{"pid":1002,"started":100,"proxy":"node:sample-0"}"#.utf8))
        workspace.state = Snapshot(instances: assigned, desktop: prior?.desktop, desktopError: nil,
                                   cli: prior?.cli, cliError: nil, models: [], efforts: [], library: prior?.library ?? [])
        guard workspace.currentNetwork(assigned[0]) == "", workspace.currentNetwork(assigned[1]) == routes[1],
              workspace.currentNetwork(assigned[2]) == nil else { throw LaunchError(message: "待生效网络覆盖了当前连接") }
        workspace.selection = "routes"
        try await Task.sleep(for: .milliseconds(400))
        try capture(view, page: "routes-assigned")
        try await captureCompact(view, "routes")
        workspace.selection = units[0].id
        workspace.detailTab = 3
        try await Task.sleep(for: .milliseconds(400))
        try capture(view, page: "unit-networks")
        try await captureCompact(view, "networks")
    }

    static func verifyInstancePanels(_ workspace: Workspace, unit: Instance, account: Instance) async throws {
        guard var info = workspace.quotaInfo(unit), workspace.related(unit)?.id == account.id else {
            throw LaunchError(message: "实例详情未关联测试账号")
        }
        info.daily = [10000, 16000, 21000, 12000, 17000, 25400, 18600].enumerated().map { index, tokens in
            let day = Calendar.current.date(byAdding: .day, value: index - 6, to: Date())!
            return UsageDay(date: day.formatted(Date.ISO8601FormatStyle(timeZone: .current).year().month().day()), tokens: tokens)
        }
        workspace.setInfo(info, for: unit)
        let week = SharedCore.week(info.daily)
        guard SharedCore.dailyAverage(week) == 17143, SharedCore.usageReport([week], fullWeek: true).total == 120000,
              SharedCore.dailyAverage([17, nil, nil, nil, nil, nil, 0]) == 9, SharedCore.dailyAverage(nil) == nil else {
            throw LaunchError(message: "单实例用量汇总、日均值或缺失日期处理错误")
        }
        var profile = Draft(account)
        profile.name = unit.name
        profile.options.group = "研发组"
        profile.options.tags = ["前端", "开发"]
        try await panel(AccountEditor(draft: profile, workspace: workspace, unit: unit), page: "profile-scoped",
                        size: NSSize(width: 600, height: 590))
        try await panel(InstanceUsagePanel(workspace: workspace, item: unit), page: "instance-usage",
                        size: NSSize(width: 762, height: 536))
        try await panel(InstanceQuotaReceipt(item: unit, account: info), page: "instance-quota",
                        size: NSSize(width: 610, height: 372))
        for choice in [true, false] {
            try await panel(InstanceOptionsPanel(workspace: workspace, item: unit, folders: choice),
                            page: choice ? "instance-folder" : "instance-client", size: NSSize(width: 610, height: 422))
            try await panel(InstanceActionReceipt(item: unit, email: info.email, located: choice),
                            page: choice ? "instance-focus" : "instance-terminal", size: NSSize(width: 608, height: 272))
        }
        print("PASS instance-specific forms, quota receipt, actions and daily usage")
    }

    static func verifyWidths(_ workspace: Workspace, in window: NSWindow, item: Instance) async throws {
        NSApp.activate()
        for (width, height) in [(800, 540), (1032, 668), (1280, 800), (1320, 780)] {
            window.setContentSize(NSSize(width: width, height: height))
            window.makeKeyAndOrderFront(nil)
            var baseline: CGFloat?
            let pages = Workspace.pages + ["account", "manual", "threads", "unit-recovery", "unit-proxy"]
            for page in pages {
                let names: [String]
                switch page {
                case "account", "threads", "unit-recovery", "unit-proxy":
                    workspace.selection = item.id
                    workspace.detailTab = page == "unit-recovery" ? 2 : (page == "unit-proxy" ? 3 : (page == "threads" ? 1 : 0))
                    names = ["instance-title"]
                case "manual":
                    workspace.recoveryID = item.id
                    workspace.selection = "recovery"
                    names = ["restore-title", "restore-instance", "restore-search", "restore-select"]
                case "recovery":
                    workspace.recoveryID = nil
                    workspace.selection = page
                    names = ["restore-title", "recovery-banner"]
                case "sessions":
                    workspace.selection = page
                    names = ["sessions-title", "sessions-scope", "sessions-search"]
                case "routes":
                    workspace.selection = page
                    names = ["route-title", "route-scope"]
                default:
                    workspace.selection = page
                    names = [page + "-title"]
                }
                try await Task.sleep(for: .milliseconds(300))
                #if RECOVERY_TEST
                if page == "recovery" {
                    guard frames.contains(where: { name, frame in
                        name.hasPrefix("recovery-test-") && frame.width >= 28 && frame.maxX < CGFloat(width)
                    }) else { throw LaunchError(message: "切号测试按钮未显示 \(width)") }
                }
                #endif
                guard var view = window.contentView, let divider = frames["divider"],
                      frames["sidebar-toggle"]?.width == 30, window.titleVisibility == .hidden else {
                    throw LaunchError(message: "侧栏按钮未显示或仍有系统标题 \(width) \(page)")
                }
                while let parent = view.superview { view = parent }
                try capture(view, page: "\(page)-\(width)")
                if page == "routes" {
                    guard let row = frames["route-assignment-" + item.id], row.minX >= divider.maxX + 30,
                          row.maxX <= CGFloat(width) - 30, row.height >= 60 else {
                        throw LaunchError(message: "默认实例代理行未显示或被截断 \(width)")
                    }
                }
                for name in names {
                    let trailingFilter = ["sessions-scope", "sessions-search"].contains(name)
                    guard let rect = frames[name], rect.width > 10,
                          (trailingFilter ? rect.minX >= divider.maxX + 30 : abs(rect.minX - divider.maxX - 32) <= 2),
                          rect.maxX <= CGFloat(width) - 21 else {
                        throw LaunchError(message: "\(page) \(width) \(name) 边界异常 \(String(describing: frames[name])) 分栏 \(divider)")
                    }
                    if name.hasSuffix("-title") {
                        baseline = baseline ?? rect.minY
                        guard abs(rect.minY - (baseline ?? 0)) <= 3 else {
                            throw LaunchError(message: "\(page) \(width) 标题高度异常 \(rect)")
                        }
                    }
                }
                if page == "routes" && width == 1280 {
                    try await verifyRouteTabs(workspace, in: window, view: view)
                }
                if page == "overview" {
                    guard let refresh = frames["overview-refresh"], let create = frames["overview-create"],
                          abs(refresh.midY - create.midY) <= 1, abs(refresh.height - create.height) <= 2,
                          refresh.maxX + 5 <= create.minX, abs(create.maxX - CGFloat(width) + 32) <= 2
                    else { throw LaunchError(message: "实例总览按钮未对齐 \(width) \(frames)") }
                }
                if page == "account" {
                    guard let meter = accountSkydive, meter.window === window, meter.bounds.height > 20,
                          meter.bounds.width > 110, meter.convert(meter.bounds, to: nil).minX > divider.maxX,
                          meter.convert(meter.bounds, to: nil).maxX < CGFloat(width) else {
                        throw LaunchError(message: "账号与额度页未完整显示 Skydive 余额和重置时间 \(width)")
                    }
                }
                if page.hasPrefix("unit-") {
                    guard workspace.selection == item.id else { throw LaunchError(message: "实例标签切换后丢失选择") }
                }
            }
            if width == 1280, var view = window.contentView {
                while let parent = view.superview { view = parent }
                guard DockInk.landscapes.count == 3 else { throw LaunchError(message: "实例卡片插图缺失") }
                workspace.selection = "overview"
                workspace.layoutDark = true
                let appearance = window.appearance
                window.appearance = NSAppearance(named: .darkAqua)
                try await Task.sleep(for: .milliseconds(350))
                try capture(view, page: "overview-dark")
                workspace.layoutDark = false
                window.appearance = appearance
                UserDefaults.standard.set(false, forKey: "showSidebar")
                try await Task.sleep(for: .milliseconds(350))
                guard let cut = frames["divider"], abs(cut.maxX - 80) < 2,
                    let title = frames["overview-title"], abs(title.minX - 112) < 2
                else { throw LaunchError(message: "折叠侧栏后内容未对齐") }
                try capture(view, page: "overview-compact")
                try await verifyTour(workspace, in: window, view: view)
                UserDefaults.standard.set(true, forKey: "showSidebar")
                try await Task.sleep(for: .milliseconds(300))
                print("PASS overview artwork, dark appearance and compact sidebar")
            }
            print("PASS layout \(width) × \(height), \(pages.count) pages, titles, divider, controls and paths")
        }
        window.setContentSize(NSSize(width: 1032, height: 668))
    }

    static func verifyDesktopBeforeSending(_ mode: RecoveryMode = .multi) async throws {
        let home = try testHome()
        let expectedCount = mode == .single ? 1 : 2
        let helper = home.appendingPathComponent("simulate-recovery.py")
        let root = home.deletingLastPathComponent()
        let fixture = root.appendingPathComponent("WindowTest.app")
        let fm = FileManager.default
        var workspace = Workspace()
        var app: NSRunningApplication?
        defer {
            if let app, !app.isTerminated { _ = app.forceTerminate() }
            workspace.cancelRecovery("unit")
            try? fm.removeItem(at: helper)
            try? RecoveryPlan.remove("unit")
        }
        try fm.copyItem(at: root.appendingPathComponent("macos-recovery.py"), to: helper)
        if mode == .single { try Data().write(to: home.appendingPathComponent("single-mode")) }
        workspace.state = try Runtime.read()
        let suite = "io.github.saksk-it.CodexDock.refresh." + UUID().uuidString
        guard let prefs = UserDefaults(suiteName: suite), let unit = workspace.active.first else {
            throw LaunchError(message: "无法初始化刷新测试")
        }
        defer { prefs.removePersistentDomain(forName: suite) }
        prefs.set(300, forKey: "liveSeconds")
        workspace.refresh = RefreshPlan(preferences: prefs)
        let now = Date().timeIntervalSince1970
        let trial = SkydiveQuota.Trial(remaining: 82, exhausted: false, minutes: 49, resetAt: now + 3600, willReset: true)
        workspace.setInfo(Account(email: "original@example.invalid", plan: "plus", workspace: nil, updated: now,
            limits: nil, warning: nil, message: nil, reply: nil, loginKey: "original", userId: "original",
            skydive: SkydiveQuota(endsAt: now + 86400, trial: trial)), for: unit)
        let rows = ["one", "two"].map { key in
            let path = home.appendingPathComponent(key).path
            return RecoveryTarget(id: key, cwd: path, project: path, turn: "turn-" + key, state: "quota", sent: false, desktop: true)
        }
        var plan = RecoveryPlan(targets: mode == .single ? [] : rows, backups: ["original", "spare"], logins: ["original", "spare"],
                                short: 5, week: 10, prompt: "test", quitDesktop: true,
                                policy: RecoveryPolicy(mode: mode, parallel: 2, allowInterrupt: true, discover: mode == .single))
        try plan.save("unit")
        func exists(_ key: String) -> Bool { fm.fileExists(atPath: home.appendingPathComponent(key).path) }
        if CommandLine.arguments.contains("--active") {
            // No unrelated account refresh may compete with the synthetic scheduler.
            prefs.set(0, forKey: "liveSeconds")
            let flags = CommandLine.arguments
            let forced = flags.contains("--force-switch")
            let resumed = flags.contains("--native-resumed")
            func mark(_ name: String) throws { try Data().write(to: home.appendingPathComponent(name)) }
            func awaitState(_ message: String, _ ready: () -> Bool) async throws {
                for _ in 0..<250 {
                    if ready() { return }
                    try await Task.sleep(for: .milliseconds(100))
                }
                throw LaunchError(message: message + " " + (workspace.recoveryStatus["unit"] ?? "-"))
            }
            func settled() async throws {
                try await awaitState("活动任务尚未结束") { workspace.recoveryTasks["unit"] == nil && !workspace.busy }
            }
            try mark("active")
            if resumed { try mark("native-resumed") }
            if forced { try mark("forced") }
            if flags.contains("--restart") { try mark("offline") }
            if flags.contains("--policy-change") { try mark("policy-change") }
            if flags.contains("--finished-before-quit") { try mark("finished-before-quit") }
            plan.policy?.switchWhileRunning = !forced
            try plan.save("unit")
            func start() {
                #if RECOVERY_TEST
                if forced { workspace.testRecovery(unit); return }
                #endif
                workspace.scheduleRecovery("unit")
            }
            if forced {
                workspace.scheduleRecovery("unit")
                try await settled()
                guard !exists("original-closed"), workspace.recoveryLog["unit"]?.isEmpty == true else {
                    throw LaunchError(message: "普通调度绕过了额度门槛")
                }
            }
            try mark("old-bridge")
            start()
            try await settled()
            guard workspace.recoveryStatus["unit"]?.contains("不支持运行中切号") == true,
                  !exists("original-closed"), !exists("sent-one") else {
                throw LaunchError(message: "旧连接错误执行了运行中切号")
            }
            try fm.removeItem(at: home.appendingPathComponent("old-bridge"))
            start()
            try await awaitState("未显示运行中切号倒计时") { workspace.activeCountdown.contains("unit") }
            if flags.contains("--wait-idle") || flags.contains("--cancel-switch") {
                if flags.contains("--wait-idle") { workspace.deferActiveSwitch(unit) }
                else { workspace.cancelRecovery("unit") }
                try await settled()
                workspace.scheduleRecovery("unit")
                try await settled()
                guard !exists("original-closed"), !exists("swapped"), !exists("sent-one"),
                      workspace.activeCountdown.isEmpty else { throw LaunchError(message: "倒计时取消后仍然切号") }
                print("PASS active switch honours wait or cancellation without closing the desktop")
                return
            }
            if exists("finished-before-quit") {
                try await settled()
                guard exists("verified-idle"), !exists("original-closed"), !exists("swapped"),
                      !exists("sent-one") else { throw LaunchError(message: "倒计时后没有重新检查活动轮次") }
                print("PASS completed task during countdown prevents close")
                return
            }
            try await awaitState("未重开桌面") { exists("start-desktop") }
            guard exists("swapped"), !exists("sent-one"), !exists("sent-two") else {
                throw LaunchError(message: "桌面核验前发送了指令")
            }
            let config = NSWorkspace.OpenConfiguration()
            config.createsNewApplicationInstance = true
            config.activates = false
            let window = try await NSWorkspace.shared.openApplication(at: fixture, configuration: config)
            guard window.bundleIdentifier?.hasPrefix("io.github.saksk-it.CodexDock.windowtest.") == true,
                  window.bundleURL?.standardizedFileURL == fixture.standardizedFileURL else {
                throw LaunchError(message: "测试窗口归属异常")
            }
            app = window
            try Data(String(window.processIdentifier).utf8).write(to: home.appendingPathComponent("window-pid"), options: .atomic)
            if exists("offline") {
                try await settled()
                guard !exists("sent-one"), try RecoveryBatch.read("unit").first?.pending.count == 2 else {
                    throw LaunchError(message: "重连前队列丢失")
                }
                workspace.recoveryDelays["unit"]?.cancel()
                if flags.contains("--legacy-inspection") {
                    var history = try RecoveryBatch.read("unit")
                    var old = history[0]
                    old.entries[0].transition(to: .checking)
                    old.entries[0].transition(to: .uncertain)
                    old.entries[0].detail = "原会话或项目已变化，请在原桌面核对"
                    old.blockedBy = "dispatch_unconfirmed"
                    var lost = old
                    lost.entries[0].detail = "连接中断"
                    var attempted = old
                    attempted.entries[0].attempted = true
                    var sent = old
                    sent.entries[0].transition(to: .sent)
                    sent.entries[0].transition(to: .uncertain)
                    sent.entries[0].attempted = nil
                    var cancelled = old
                    cancelled.abandoned = true
                    var manual = old
                    manual.intent?.automaticBinding = false
                    guard !lost.reopenInspectionOnly(), !attempted.reopenInspectionOnly(), !sent.reopenInspectionOnly(),
                          !cancelled.reopenInspectionOnly(), !manual.reopenInspectionOnly() else {
                        throw LaunchError(message: "不应再检查已派发、结果不明或撤销的任务")
                    }
                    history[0] = old
                    try RecoveryBatch.write(history, for: "unit")
                }
                try fm.removeItem(at: home.appendingPathComponent("offline"))
                workspace = Workspace()
                workspace.refresh = RefreshPlan(preferences: prefs)
                workspace.state = try Runtime.read()
                workspace.scheduleRecovery("unit")
            }
            try mark("complete")
            try await settled()
            if exists("policy-change") {
                guard let blocked = try RecoveryBatch.read("unit").first, blocked.pending.count == 2,
                      !blocked.unconfirmed, blocked.blockedBy == "policy_changed",
                      !exists("sent-one"), !exists("sent-two") else {
                    throw LaunchError(message: "发送前权限核验失败应保留原队列")
                }
                try fm.removeItem(at: home.appendingPathComponent("policy-change"))
                workspace.scheduleRecovery("unit")
                try await settled()
            }
            guard let batch = try RecoveryBatch.read("unit").first else { throw LaunchError(message: "缺失切号记录") }
            guard exists("sent-one") != resumed, exists("sent-two"),
                  batch.switched, batch.completed == (resumed ? 1 : 2), batch.intent == nil,
                  batch.entries.first?.progressed == (resumed ? true : nil),
                  workspace.activeCountdown.isEmpty, workspace.jobs.isEmpty else {
                throw LaunchError(message: "活动轮次或额度中断续跑不符 \(batch.summary)，已切号 \(batch.switched)，余下任务 \(workspace.jobs.count)，发送 \(exists("sent-one"))/\(exists("sent-two")) " + (workspace.recoveryStatus["unit"] ?? "-"))
            }
            guard try RecoveryPlan.load("unit")?.options.switchWhileRunning == !forced else {
                throw LaunchError(message: "手动测试改变了自动切号设置")
            }
            let traces = try Journal.shared.recoverySnapshot().filter { $0["batch"] as? String == batch.id.uuidString }
            guard traces.last?["runningAtSwitch"] as? Int == 1,
                  (traces.last?["testSwitch"] as? Bool ?? false) == forced,
                  traces.last?["attempted"] as? Int == (resumed ? 1 : 2) else {
                throw LaunchError(message: "切号诊断未区分测试和真正尝试发送的轮次")
            }
            workspace.recoveryLog["unit"] = nil
            workspace.scheduleRecovery("unit")
            try await settled()
            guard try RecoveryBatch.read("unit").first?.id == batch.id else { throw LaunchError(message: "重放了已完成批次") }
            print("PASS active switch, forced=\(forced), natively resumed=\(resumed), reconnect=\(flags.contains("--restart"))")
            return
        }
        var parkedTest: UUID?
        if CommandLine.arguments.contains("--stale-test") {
            let desktop = try RecoveryDesktop(unit)
            let original = try JSONDecoder().decode(Account.self, from: Runtime.call(["native-account", "unit"],
                                                                                    input: JSONEncoder().encode(desktop)))
            let old = RecoveryTarget(id: "old", cwd: home.path, project: "old-project", turn: "old-turn",
                                     state: "running", sent: false, desktop: true, desktopContext: "old", policyContext: "old")
            var test = RecoveryBatch(previous: "spare", incoming: "original", entries: [.init(target: old)])
            test.started = Date().addingTimeInterval(-7200)
            test.switched = true
            test.testSwitch = true
            test.intent = try RecoveryIntent(unit, bundle: fixture.path, plan: plan, account: original, desktop: desktop)
            test.blockedBy = "confirmation_required"
            test.result = "测试尚未派发"
            var uncertain = test
            uncertain.entries[0].transition(to: .uncertain)
            try workspace.checkpoint("unit", uncertain)
            await workspace.recordQuotaBeforeClose(unit, bundle: fixture.path)
            guard try RecoveryBatch.read("unit").first?.unconfirmed == true else {
                throw LaunchError(message: "旧测试发送结果不确定，禁止替换")
            }
            try workspace.checkpoint("unit", test)
            workspace.recoveryDelay(unit, reason: "confirmation_required")
            guard workspace.pausedDesktop["unit"] == nil else { throw LaunchError(message: "旧测试暂停了整个实例") }
            try Data().write(to: home.appendingPathComponent("old-bridge"))
            if CommandLine.arguments.contains("--before-close") {
                await workspace.recordQuotaBeforeClose(unit, bundle: fixture.path)
            } else {
                workspace.scheduleRecovery("unit")
                for _ in 0..<150 where workspace.recoveryTasks["unit"] != nil {
                    try await Task.sleep(for: .milliseconds(100))
                }
            }
            let stored = try RecoveryBatch.read("unit")
            guard stored.count == 2, let head = stored.first, head.id != test.id, head.testSwitch != true,
                  head.pending.count == expectedCount, head.pending.allSatisfy({ $0.state == "quota" }),
                  stored.last?.id == test.id, stored.last?.canParkTest == true,
                  !exists("original-closed"), !exists("swapped"), !exists("sent-one") else {
                throw LaunchError(message: "旧测试阻塞了新额度中断或修改了桌面")
            }
            workspace = Workspace()
            workspace.state = try Runtime.read()
            try workspace.loadRecoveryLog("unit")
            workspace.restorePausedTest("unit", batch: test.id)
            guard workspace.recoveryLog["unit"]?.first?.id == head.id,
                  workspace.excludedRecoveryTurns("unit").contains(old.turn) else {
                throw LaunchError(message: "旧测试覆盖了新队列或参与日常派发")
            }
            parkedTest = test.id
            print("PASS pending test isolated from quota failure, old bridge, pre-close=\(CommandLine.arguments.contains("--before-close"))")
        } else {
            let busy = home.appendingPathComponent("other-running")
            try Data().write(to: busy)
            workspace.scheduleRecovery("unit")
            for _ in 0..<100 where workspace.recoveryTasks["unit"] != nil {
                try await Task.sleep(for: .milliseconds(100))
            }
            guard workspace.recoveryTasks["unit"] == nil, workspace.recoveryStatus["unit"]?.contains("其他任务仍在运行") == true,
                  !exists("verified-idle"), !exists("original-closed"), !exists("swapped"), !exists("start-desktop") else {
                throw LaunchError(message: "其他项目运行时未保留原窗口")
            }
            guard workspace.accounts["unit"]?.skydive?.trial?.remaining == 82,
                  workspace.accounts["original"]?.skydive?.trial?.remaining == 82, workspace.refresh.due(unit) else {
                throw LaunchError(message: "桌面检查覆盖了 Skydive 余额或推迟了完整刷新")
            }
            try fm.removeItem(at: busy)
        }
        prefs.set(0, forKey: "liveSeconds")
        let legacy = home.appendingPathComponent("old-bridge")
        try Data().write(to: legacy)
        func settle() async throws {
            for _ in 0..<120 where workspace.recoveryTasks["unit"] != nil || workspace.busy {
                try await Task.sleep(for: .milliseconds(100))
            }
            guard workspace.recoveryTasks["unit"] == nil else { throw LaunchError(message: "恢复状态未稳定") }
        }
        workspace.scheduleRecovery("unit")
        try await settle()
        guard let prior = try RecoveryBatch.read("unit").first, prior.pending.count == expectedCount,
              prior.blockedBy == "bridge_incompatible", !prior.switched, !exists("original-closed"),
              !exists("swapped"), !exists("sent-one") else {
            throw LaunchError(message: "旧版连接未保留队列或执行了修改 \(workspace.recoveryStatus["unit"] ?? "-")")
        }
        workspace.recoveryLog["unit"] = nil
        try fm.removeItem(at: legacy)
        func reload() throws {
            workspace.recoveryDelays["unit"]?.cancel()
            workspace = Workspace()
            workspace.state = try Runtime.read()
        }
        if CommandLine.arguments.contains("--disabled") {
            workspace.disableRecovery("unit")
            guard try RecoveryBatch.read("unit").first?.abandoned == true else {
                throw LaunchError(message: "关闭规则后仍有待续跑任务")
            }
            try RecoveryBatch.write([], for: "unit") // history rotation
            try plan.save("unit")
            try reload()
            workspace.scheduleRecovery("unit")
            try await settle()
            guard !exists("swapped"), !exists("original-closed"), try RecoveryBatch.read("unit").isEmpty,
                  workspace.cancelledTurns["unit"]?.count == expectedCount else {
                throw LaunchError(message: "工作台重启后重新派发了已取消的轮次")
            }
            print("PASS disabled queue stays cancelled after restart and history rotation")
            return
        }
        let outage = home.appendingPathComponent("offline")
        if CommandLine.arguments.contains("--restart") { try Data().write(to: outage) }
        let manual = CommandLine.arguments.contains("--manual")
        if manual {
            try Data().write(to: home.appendingPathComponent("swapped"))
            try Data().write(to: home.appendingPathComponent("start-desktop"))
        } else {
            workspace.scheduleRecovery("unit")
        }
        for _ in 0..<220 {
            if exists("start-desktop") || workspace.recoveryTasks["unit"] == nil { break }
            try await Task.sleep(for: .milliseconds(100))
        }
        guard exists("start-desktop"), exists("swapped"), !exists("sent-one"), !exists("sent-two") else {
            throw LaunchError(message: "桌面启动顺序错误 \(workspace.recoveryStatus["unit"] ?? "未启动")")
        }
        let config = NSWorkspace.OpenConfiguration()
        config.createsNewApplicationInstance = true
        config.activates = false
        let window = try await NSWorkspace.shared.openApplication(at: fixture, configuration: config)
        guard window.bundleIdentifier?.hasPrefix("io.github.saksk-it.CodexDock.windowtest.") == true,
              window.bundleURL?.standardizedFileURL == fixture.standardizedFileURL else {
            throw LaunchError(message: "测试窗口归属异常")
        }
        app = window
        try Data(String(window.processIdentifier).utf8).write(to: home.appendingPathComponent("window-pid"), options: .atomic)
        if exists("offline") {
            try await settle()
            guard let interrupted = try RecoveryBatch.read("unit").first,
                  interrupted.id == prior.id, interrupted.pending.count == expectedCount,
                  interrupted.blockedBy == "desktop_not_ready", interrupted.switched,
                  !exists("sent-one"), !exists("sent-two") else {
                throw LaunchError(message: "桌面未就绪时丢失了待恢复队列")
            }
            try fm.removeItem(at: outage)
            try reload()
            let preflight = home.appendingPathComponent("preflight")
            try Data().write(to: preflight)
            workspace.scheduleRecovery("unit")
            try await settle()
            guard let retry = try RecoveryBatch.read("unit").first, retry.id == prior.id,
                  retry.blockedBy == "dispatch_deferred", !retry.unconfirmed,
                  retry.pending.count == expectedCount, !exists("sent-one"), !exists("sent-two") else {
                throw LaunchError(message: "发送前查询超时被当作已发送")
            }
            try fm.removeItem(at: preflight)
            try reload()
            workspace.scheduleRecovery("unit")
            print("PASS restarted manager reloads switched batch after desktop startup and preflight timeouts")
        }
        if manual {
            workspace.state = try Runtime.read()
            guard let bound = workspace.active.first else { throw LaunchError(message: "缺少切换后的实例") }
            workspace.noteManualSwitch(bound)
            workspace.recoveryLog["unit"] = nil
            workspace.scheduleRecovery("unit")
            try await settle()
            guard workspace.recoveryLog["unit"]?.first?.blockedBy == "confirmation_required",
                  !exists("sent-one"), !exists("sent-two") else { throw LaunchError(message: "未确认便发送") }
            for flag in ["progressed", "claimed", "lose-receipt"] where CommandLine.arguments.contains("--" + flag) {
                try Data().write(to: home.appendingPathComponent(flag))
            }
            workspace.confirmRecovery(unit, batch: prior.id)
            guard workspace.recoveryTasks["unit"] == nil else {
                throw LaunchError(message: "沿用了旧桌面的换号确认")
            }
            workspace.confirmRecovery(bound, batch: prior.id)
            if exists("claimed") || exists("lose-receipt") {
                try await settle()
                try reload()
                workspace.scheduleRecovery("unit", confirming: prior.id)
                try await settle()
                let restored = try RecoveryBatch.read("unit").first
                guard restored?.blockedBy == "dispatch_unconfirmed", restored?.unconfirmed == true,
                      restored?.id == prior.id, exists("sent-one") == exists("lose-receipt"), !exists("sent-two") else {
                    throw LaunchError(message: "未确认的发送在重启后没有阻止重放")
                }
                print("PASS claimed turn or lost receipt blocks replay after restart")
                return
            }
            if exists("progressed") && mode == .single {
                try await settle()
                let restored = try RecoveryBatch.read("unit")
                guard restored.first?.entries.first?.progressed == true, restored.first?.intent == nil,
                      !exists("sent-one"), !exists("sent-two") else { throw LaunchError(message: "重复发送了已有进展的轮次") }
                print("PASS manual handoff skips a newer user turn")
                return
            }
        }
        func running() -> Bool {
            exists("sent-one") && exists("sent-two") == (mode == .multi) &&
                workspace.recoveryLog["unit"]?.first?.entries.filter({ $0.phase == .running }).count == expectedCount
        }
        for _ in 0..<100 {
            if running() || workspace.recoveryTasks["unit"] == nil { break }
            try await Task.sleep(for: .milliseconds(100))
        }
        guard running(), InstanceWindow.visible(window.processIdentifier) else {
            throw LaunchError(message: "\(mode.rawValue)执行状态异常 \(workspace.recoveryStatus["unit"] ?? "-")")
        }
        try Data().write(to: home.appendingPathComponent("complete"))
        for _ in 0..<100 where workspace.recoveryTasks["unit"] != nil || workspace.busy {
            try await Task.sleep(for: .milliseconds(100))
        }
        let stored = try RecoveryBatch.read("unit")
        guard workspace.accounts["unit"]?.loginKey == "spare", workspace.accounts["unit"]?.skydive?.trial == nil
        else { throw LaunchError(message: "换号后仍显示原账号的 Skydive 余额") }
        guard let batch = stored.first, batch.completed == expectedCount, batch.entries.count == expectedCount,
              batch.switched, batch.result != nil,
              batch.entries.allSatisfy({ $0.attempted == true && $0.steps?.suffix(5).map(\.phase) == [.checking, .sent, .accepted, .running, .done] }),
              workspace.jobs.isEmpty, workspace.recoveryTasks.isEmpty, workspace.pendingLogWrites.isEmpty else {
            throw LaunchError(message: "并发恢复完成后仍占用实例或日志异常")
        }
        guard batch.intent == nil, batch.id == prior.id else { throw LaunchError(message: "续跑丢失原批次标识") }
        let events = try Journal.shared.recoverySnapshot().filter { $0["batch"] as? String == prior.id.uuidString }
        guard events.contains(where: { $0["reason"] as? String == "quota_error_verified" }),
              events.contains(where: { $0["reason"] as? String == "bridge_incompatible" }),
              events.last?["stage"] as? String == "ended",
              events.last?["attempted"] as? Int == expectedCount else {
            throw LaunchError(message: "恢复诊断未关联原批次、额度错误和实际发送次数")
        }
        // A completed journal never supplies another pending queue.
        workspace.recoveryLog["unit"] = nil
        workspace.scheduleRecovery("unit")
        try await settle()
        guard try RecoveryBatch.read("unit").first?.id == prior.id, workspace.recoveryLog["unit"]?.first?.intent == nil
        else { throw LaunchError(message: "完成后重新派发了旧队列") }
        if let parkedTest {
            guard stored.count == 2, stored.last?.id == parkedTest,
                  stored.last?.intent?.automaticBinding == false, stored.last?.canParkTest == true else {
                throw LaunchError(message: "重启后丢失暂停的测试或沿用过期授权")
            }
            for _ in 0..<9 {
                var later = batch
                later.id = UUID()
                try workspace.checkpoint("unit", later)
            }
            let rotated = try RecoveryBatch.read("unit")
            guard rotated.count == 8, rotated.last?.id == parkedTest,
                  workspace.excludedRecoveryTurns("unit").contains("old-turn") else {
                throw LaunchError(message: "历史轮换丢失待核对的测试")
            }
            workspace.restorePausedTest("unit", batch: parkedTest)
            let restored = try RecoveryBatch.read("unit")
            guard restored.first?.id == parkedTest, restored.first?.blockedBy == "confirmation_required",
                  restored.dropFirst().first?.id == rotated.first?.id, restored.last?.completed == expectedCount,
                  workspace.recoveryTasks["unit"] == nil, !exists("sent-old") else {
                throw LaunchError(message: "取回旧测试时误发或覆盖新队列")
            }
            print("PASS quota handoff completed once and test history preserved across restart")
        }
        print("PASS Swift \(mode.rawValue), legacy bridge, \(manual ? "manual" : "automatic") switch, visible window and completed log")
    }

    static func verifyWindows() async throws {
        NSApp.activate()
        let fixture = Bundle.main.bundleURL.deletingLastPathComponent().appendingPathComponent("WindowTest.app")
        guard let identifier = Bundle(url: fixture)?.bundleIdentifier,
              identifier.hasPrefix("io.github.saksk-it.CodexDock.windowtest.") else {
            throw LaunchError(message: "找不到窗口测试应用")
        }
        var apps = [NSRunningApplication]()
        defer { for app in apps where !app.isTerminated { _ = app.forceTerminate() } }
        for args in [["--minimize", "--refuse-quit"], []] {
            let config = NSWorkspace.OpenConfiguration()
            config.createsNewApplicationInstance = true
            config.activates = args.isEmpty
            config.arguments = args.isEmpty ? ["--return-focus", String(getpid())] : args
            let app = try await NSWorkspace.shared.openApplication(at: fixture, configuration: config)
            guard app.bundleIdentifier == identifier, app.bundleURL?.standardizedFileURL == fixture.standardizedFileURL,
                  !apps.contains(app) else { throw LaunchError(message: "未收到独立测试进程") }
            apps.append(app)
            try await Task.sleep(for: .milliseconds(800))
        }
        let first = apps[0], second = apps[1]
        for _ in 0..<40 where InstanceWindow.visible(first.processIdentifier) || !InstanceWindow.visible(second.processIdentifier) {
            try await Task.sleep(for: .milliseconds(100))
        }
        guard !InstanceWindow.visible(first.processIdentifier), InstanceWindow.visible(second.processIdentifier) else {
            let windows = CGWindowListCopyWindowInfo(.optionAll, kCGNullWindowID) as? [[String: Any]] ?? []
            for app in apps {
                let pid = app.processIdentifier
                let rows = windows.filter { ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid }
                print("Test app: hidden \(app.isHidden) active \(app.isActive) terminated \(app.isTerminated) windows \(rows.count)")
                for row in rows where row[kCGWindowLayer as String] as? Int == 0 {
                    print("On screen \(row[kCGWindowIsOnscreen as String] ?? false) bounds \(row[kCGWindowBounds as String] ?? "-")")
                }
            }
            throw LaunchError(message: "测试窗口最小化状态异常，目标可见 \(InstanceWindow.visible(first.processIdentifier))，同级可见 \(InstanceWindow.visible(second.processIdentifier))")
        }
        NSApp.activate()
        for _ in 0..<30 where !NSApp.isActive { try await Task.sleep(for: .milliseconds(100)) }
        guard NSApp.isActive else { throw LaunchError(message: "定位测试前，测试窗口未获得焦点") }
        do {
            try await InstanceWindow.locate(first)
        } catch {
            print("Window test failed. Active \(first.isActive), visible \(InstanceWindow.visible(first.processIdentifier)), hidden \(first.isHidden), peer active \(second.isActive)")
            throw error
        }
        guard first.isActive, !second.isActive, InstanceWindow.visible(first.processIdentifier) else {
            throw LaunchError(message: "定位到了另一个实例")
        }
        try await DesktopClients.stop([first], id: "window-test", force: true)
        for _ in 0..<20 where !second.isTerminated && !InstanceWindow.visible(second.processIdentifier) {
            try await Task.sleep(for: .milliseconds(100))
        }
        guard first.isTerminated, !second.isTerminated, InstanceWindow.visible(second.processIdentifier) else {
            print("After quit, target terminated \(first.isTerminated), peer terminated \(second.isTerminated), peer visible \(InstanceWindow.visible(second.processIdentifier))")
            throw LaunchError(message: "超时退出影响了另一个实例")
        }
        try await DesktopClients.stop([second], id: "window-test", force: false)
        print("Verified minimized window, forced quit, peer isolation and graceful quit")
    }

    static func verifySwitcher(_ workspace: Workspace, live: Instance, idle: Instance, linked: Instance, spare: Instance) async throws {
        let previous = workspace.state, accounts = workspace.accounts
        defer { workspace.state = previous; workspace.accounts = accounts }
        let size = NSSize(width: 750, height: 640)
        let now = Date().timeIntervalSince1970
        let scope = DesktopClients(desktop: .init(pid: 1234, started: 100), skydive: [.init(pid: 4567, started: 101)])
        let reused = DesktopClients(desktop: .init(pid: 1234, started: 102), skydive: [])
        let foreign = DesktopClients(desktop: nil, skydive: [.init(pid: 4568, started: 101)])
        let request = SwitchRequest(target: live, account: spare, clients: scope, bundle: previous?.desktop, restart: true)
        guard var snapshot = previous, scope.matches(live), !scope.matches(idle),
              scope.includes(DesktopClients(desktop: nil, skydive: scope.skydive)),
              !scope.includes(foreign), !scope.includes(reused), !reused.matches(live),
              workspace.readyForSwitch(live), workspace.readyForSwitch(idle),
              (try? request.resolve(in: snapshot)) != nil else { throw LaunchError(message: "运行中切换或进程归属检查失败") }
        snapshot.library[1].ownerId = idle.id
        guard (try? request.resolve(in: snapshot)) == nil else { throw LaunchError(message: "误用已绑定账号") }

        func candidate(_ id: String, _ name: String, _ h: Double, _ w: Double, flagged: Bool = false,
                       age: Double = 20, reset: Double = 6800, login: Bool = true) -> Instance {
            let email = id + "@example.invalid"
            let item = Instance(id: id, name: name, project: nil, home: "/" + id, workdir: "/" + id, pid: nil,
                                options: Options(group: "设计", tags: ["测试"], flagged: flagged), hasLogin: login,
                                isAccount: true, email: email, binding: login ? id : nil)
            let quota = Limits(short: h, week: w, shortReset: now + reset, weekReset: now + 283400,
                               allowed: true, credits: nil, expiry: nil)
            workspace.accounts[id] = Account(email: email, plan: "Plus", workspace: nil, updated: now - age, limits: quota,
                warning: nil, message: nil, reply: nil, daily: nil, binding: id, loginKey: id)
            return item
        }
        let first = candidate("primary", "项目协作", 90, 78)
        let next = candidate("work", "日常开发", 78, 98)
        let flagged = candidate("review", "复核账号", 100, 100, flagged: true)
        let old = candidate("stale", "上次使用", 97, 98, age: 601)
        let spent = candidate("zero", "今日已用尽", 0, 87)
        let reset = candidate("reset", "等待刷新", 99, 99, reset: -1)
        let threshold = candidate("threshold", "周额度偏低", 100, 10)
        let unauthorized = candidate("missing", "未登录", 100, 100, login: false)
        guard let low = workspace.accounts[threshold.id]?.limits,
              SharedCore.lowAlert(low, threshold: 10), !SharedCore.lowAlert(low, threshold: 0),
              SharedCore.bindingIssue(flagged, busy: false) == nil,
              !SharedCore.recoveryAvailable(flagged, relatedFlag: false, busy: false),
              !SharedCore.recoveryAvailable(first, relatedFlag: true, busy: false),
              SharedCore.recoveryAvailable(first, relatedFlag: false, busy: false),
              !SharedCore.recoveryAvailable(snapshot.library[1], relatedFlag: false, busy: false),
              LibraryScope(status: 3).matches(threshold, info: workspace.accounts[threshold.id], failed: false),
              LibraryScope(quality: 1, status: 2).matches(flagged, info: workspace.accounts[flagged.id], failed: false),
              !LibraryScope(quality: 2).matches(flagged, info: nil, failed: false),
              LibraryScope(status: 5).matches(unauthorized, info: nil, failed: false)
        else { throw LaunchError(message: "账号绑定、自动选择或筛选不一致") }
        print("PASS shared catalog selection, low quota threshold and automatic binding guards")
        workspace.state?.library = [linked, spare, flagged, next, old, spent, reset, threshold, first, unauthorized]
        let rows = workspace.choices(for: live, rule: SwitchRule(), now: Date())
        let fit = Dictionary(uniqueKeysWithValues: rows.map { ($0.id, $0.fit) })
        guard rows.prefix(3).map(\.id) == [first.id, next.id, spare.id], rows[0].matches("测试"),
              fit[linked.id] == nil, fit[flagged.id] == .flagged, fit[old.id] == .manual, fit[reset.id] == .manual,
              fit[threshold.id] == .manual, fit[spent.id] == .spent, fit[unauthorized.id] == .unavailable,
              !rows.contains(where: { ($0.id == spent.id || $0.id == unauthorized.id) && $0.selectable }),
              !workspace.choices(for: live, rule: SwitchRule(short: 90), now: Date()).contains(where: { $0.fit == .ready })
        else { throw LaunchError(message: "推荐排序、阈值、授权或过期状态异常") }
        workspace.jobs[first.id] = "任务中"
        let best = workspace.choices(for: live, rule: SwitchRule(), now: Date()).first?.id
        workspace.jobs[first.id] = nil
        guard best == next.id else { throw LaunchError(message: "任务中的账号不能被推荐") }
        try await panel(BindingSheet(workspace: workspace, unit: live), page: "switch", size: size)
        try await panel(BindingSheet(workspace: workspace, unit: idle), page: "bind", size: size)
        try await panel(BindingSheet(workspace: workspace, account: spare), page: "choose-instance", size: size)
        workspace.state?.library = [linked, flagged, candidate("secondary", "备用账号", 95, 81, flagged: true)]
        let manual = workspace.choices(for: live, rule: SwitchRule(), now: Date())
        guard manual.count == 2, manual.allSatisfy({ $0.fit == .flagged && $0.selectable }) else {
            throw LaunchError(message: "全部标记降智时仍错误推荐")
        }
        try await panel(BindingSheet(workspace: workspace, unit: live), page: "switch-flagged", size: size)
    }

    // Closing the scene cancels its SwiftUI tasks. Run the test once at app scope.
    private static var started = false
    static func start(_ workspace: Workspace, openWindow: OpenWindowAction) {
        guard !started else { return }
        started = true
        Task { await run(workspace, openWindow: openWindow) }
    }

    static func reopenWorkspace() async throws {
        let app = try await NSWorkspace.shared.openApplication(at: Bundle.main.bundleURL, configuration: .init())
        guard app.processIdentifier == getpid() else { throw LaunchError(message: "重复启动了工作台进程") }
    }

    static func verifyBackground(_ workspace: Workspace, openWindow: OpenWindowAction) async throws {
        let home = try testHome()
        let helper = home.appendingPathComponent("simulate-recovery.py")
        let menu = UserDefaults.standard.bool(forKey: "showMenuBar")
        try await Task.sleep(for: .milliseconds(350))
        guard let window = NSApp.windows.first(where: { $0.isVisible && $0.frame.width >= 800 }),
              NSApp.delegate?.applicationShouldTerminateAfterLastWindowClosed?(NSApp) == false else {
            throw LaunchError(message: "关闭最后一个窗口会退出应用")
        }
        window.performClose(nil)
        try FileManager.default.copyItem(at: home.deletingLastPathComponent().appendingPathComponent("macos-recovery.py"), to: helper)
        defer { try? FileManager.default.removeItem(at: helper) }
        for _ in 0..<100 where workspace.accounts["spare"] == nil {
            try await Task.sleep(for: .milliseconds(50))
        }
        guard !window.isVisible, workspace.accounts["spare"]?.limits?.week == 100 else {
            throw LaunchError(message: "关闭工作台后未继续定时刷新额度")
        }
        if menu {
            openWindow(id: "workspace")
            NSApp.activate()
        } else {
            try await reopenWorkspace()
        }
        try await Task.sleep(for: .milliseconds(550))
        guard NSApp.windows.filter({ $0.isVisible && $0.frame.width >= 800 }).count == 1,
              workspace.accounts["spare"]?.loginKey == "spare" else {
            throw LaunchError(message: "重新打开工作台后窗口或账号状态异常")
        }
        print("PASS background quota refresh and reopen, menu bar \(menu)")
    }

    static func run(_ workspace: Workspace, openWindow: OpenWindowAction) async {
        do {
            guard !Updates.version.isEmpty,
                  let url = Bundle.main.url(forResource: "CodexDock", withExtension: "icns"),
                  let icon = NSImage(contentsOf: url) else {
                throw LaunchError(message: "无法读取安装包版本或图标")
            }
            NSApp.applicationIconImage = icon
            if CommandLine.arguments.contains("--test-background") {
                try await verifyBackground(workspace, openWindow: openWindow)
                NSApp.terminate(nil)
                return
            }
            if CommandLine.arguments.contains("--test-recovery") {
                try await verifyDesktopBeforeSending(CommandLine.arguments.contains("--single") ? .single : .multi)
                exit(0)
            }
            if CommandLine.arguments.contains("--test-windows") {
                try await Task.sleep(for: .milliseconds(500))
                guard let window = NSApp.windows.first(where: { $0.contentView != nil && $0.frame.width > 600 }) else {
                    throw LaunchError(message: "测试窗口不可用")
                }
                try await verifyRemoval(workspace, in: window)
                try await verifyWindows()
                exit(0)
            }
            let base = "/Library/Application Support/CodexDock/instances/"
            let app = "/Applications/ChatGPT.app"
            let a = Instance(id: "a", name: "codex", project: nil, home: base + "47a67bc0-cc00-4000-8000-bc30f7000000",
                workdir: "/Applications", pid: 1234, options: Options(group: "开发", tags: ["工作"]), hasLogin: true,
                accountId: "first", binding: "proof", started: 100)
            let b = Instance(id: "b", name: "文档项目", project: nil, home: base + "b",
                workdir: "/Applications", pid: nil, options: Options(flagged: true), hasLogin: false)
            let waiting = Session(id: "1", title: "", cwd: nil, status: "active", updated: nil, waiting: true)
            let running = Session(id: "2", title: "", cwd: nil, status: "active", updated: nil)
            let idle = Session(id: "3", title: "", cwd: nil, status: "notLoaded", updated: nil)
            let counts = SessionCounts(pid: 1234, page: History(threads: [waiting, waiting, running, idle], cursor: nil))
            guard counts.waiting == 1, counts.running == 1, counts.applies(to: a), !counts.applies(to: b),
                  !counts.applies(to: a, now: counts.date.addingTimeInterval(120))
            else { throw LaunchError(message: "菜单栏会话去重或过期处理异常") }
            let linked = Instance(id: "first", name: "个人账号", project: nil, home: a.home, workdir: a.home, pid: 1234,
                                  options: Options(group: "开发", favorite: true), hasLogin: true, isAccount: true,
                                  ownerId: a.id, email: "example@example.invalid", binding: "proof")
            let spare = Instance(id: "second", name: "long-account-for-layout+sample@example.invalid", project: nil,
                                 home: "/example", workdir: "/example", pid: nil, options: Options(tags: ["工作"]),
                                 hasLogin: true, isAccount: true, email: "long-account-for-layout+sample@example.invalid",
                                 binding: "proof")
            workspace.state = Snapshot(instances: [a, b], desktop: app, desktopError: nil,
                cli: app + "/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
                cliError: nil, models: [], efforts: ["medium"], library: [linked, spare])
            if CommandLine.arguments.contains("--test-workbench") {
                try await Task.sleep(for: .milliseconds(500))
                guard let window = NSApp.windows.first(where: { $0.contentView != nil && $0.frame.width > 600 }) else {
                    throw LaunchError(message: "未找到工作台窗口")
                }
                window.setContentSize(NSSize(width: 1280, height: 800))
                window.makeKeyAndOrderFront(nil)
                NSApp.activate()
                guard var view = window.contentView else { throw LaunchError(message: "未找到工作台视图") }
                while let parent = view.superview { view = parent }
                try await verifyTour(workspace, in: window, view: view)
                try await verifyWorkbenchLayouts(workspace, in: window)
                try await verifyAccessGuide()
                exit(0)
            }
            try await verifyDrawings()
            try await verifyCallbacks()
            try verifyManagement(live: a, idle: b, state: workspace.state)
            let samples: [[Int?]?] = [[nil, nil, nil, nil, nil, 15, nil], [nil, nil, nil, nil, nil, 1, 0], nil]
            let todayReport = SharedCore.usageReport(samples, fullWeek: false)
            let weekReport = SharedCore.usageReport(samples, fullWeek: true)
            guard todayReport.total == 0, todayReport.rows.map(\.index) == [1, 0, 2],
                todayReport.rows[1].amount == nil, weekReport.total == 16, weekReport.trend?[5] == 16,
                weekReport.rows.first?.index == 0, SharedCore.usageShare(18600, total: 70000) == 26.6,
                SharedCore.usageVisible(1, bound: true), !SharedCore.usageVisible(1, bound: false),
                SharedCore.taskMatches(3, active: true, failed: true, replied: true)
            else { throw LaunchError(message: "任务筛选或用量统计的原生接口返回异常") }
            guard workspace.active.map(\.id) == ["a","b"], workspace.pool.map(\.id) == ["second"],
                  workspace.refreshTargets.map(\.id) == ["a","second"], workspace.related(linked)?.id == a.id,
                  Draft.account().email != nil, Draft().email == nil, Draft(spare).email == spare.email,
                  (try? workspace.bindingInput(b, account: linked)) == nil,
                  (try? workspace.bindingInput(b, account: spare)) != nil
            else { throw LaunchError(message: "账号库与实例归属或绑定范围异常") }
            let now = Date().timeIntervalSince1970
            let limits = Limits(short: 72.5, week: 48, shortReset: now + 9000, weekReset: now + 325000,
                                allowed: true, credits: 1, expiry: nil)
            let target = RecoveryTarget(id: "first", cwd: "/example", project: "A", turn: "t1", state: "quota", sent: false, desktop: true)
            let moved = RecoveryTarget(id: "first", cwd: "/example", project: "B", turn: "t2", state: "quota", sent: false, desktop: true)
            let sent = RecoveryTarget(id: "first", cwd: "/example", project: "A", turn: "t3", state: "quota", sent: true, desktop: true)
            let rule = RecoveryPlan(targets: [target], backups: ["backup"], logins: ["a", "b"], short: 5, week: 10,
                                    prompt: "继续", quitDesktop: false)
            let low = Limits(short: 0, week: 90, shortReset: nil, weekReset: nil, allowed: false, credits: nil, expiry: nil)
            func sample(_ key: String, _ quota: Limits) -> Account {
                Account(email: key + "@example.invalid", plan: nil, workspace: nil, updated: now, limits: quota,
                        warning: nil, message: nil, reply: nil, daily: nil, binding: "proof", loginKey: key)
            }
            let depleted = sample("a", low)
            let ready = sample("b", limits)
            guard SharedCore.classify(ready, rule: SwitchRule(), now: now, flagged: false, warning: false).0 == .ready,
                  SharedCore.classify(ready, rule: SwitchRule(), now: now, flagged: false, warning: true).0 == .verify,
                  SharedCore.classify(depleted, rule: SwitchRule(), now: now, flagged: true, warning: false).0 == .spent,
                  SharedCore.classify(nil, rule: SwitchRule(), now: now, flagged: false, warning: false).0 == .manual,
                  SharedCore.fresh(now - 600, now: now), !SharedCore.fresh(now + 1, now: now),
                  SharedCore.fresh(now + 1, now: now, skew: 1), !SharedCore.current(limits, now: now + 9000),
                  [1, 2, 3, 6].map(SharedCore.retryDelay) == [60, 300, 900, 1800]
            else { throw LaunchError(message: "共享额度规则或本机调用结果异常") }
            guard rule.depleted(depleted), !rule.depleted(sample("c", low)),
                  rule.score(sample("a", limits), excluding: depleted) == nil,
                  rule.score(sample("b", low), excluding: depleted) == nil,
                  rule.score(sample("c", limits), excluding: depleted) == nil,
                  rule.score(sample("b", limits), excluding: depleted) == 48,
                  rule.pending([moved, target, sent]).map(\.turn) == ["t1"]
            else { throw LaunchError(message: "自动续跑范围或额度异常") }
            workspace.accounts[a.id] = Account(email: "example@example.invalid", plan: "Plus",
                workspace: "开发", updated: now, limits: limits, warning: nil, message: nil, reply: nil,
                daily: [10200, 14800, 21600, 12100, 16400, 25500, 18600].enumerated().map { offset, tokens in
                    let day = Calendar.current.date(byAdding: .day, value: offset - 6, to: Date())!
                    return UsageDay(date: day.formatted(Date.ISO8601FormatStyle(timeZone: .current).year().month().day()), tokens: tokens)
                }, binding: "proof")
            let snapshot = #"{"endsAt":\#(now+900000),"trial":{"remaining":82,"exhausted":false,"minutes":49,"resetAt":\#(now+287400),"willReset":true}}"#
            let sky = try JSONDecoder().decode(SkydiveQuota.self, from: Data(snapshot.utf8))
            var active = workspace.accounts[a.id]
            active?.skydive = sky
            workspace.setInfo(active, for: linked)
            let pending = SkydiveQuota.Trial(remaining: 100, exhausted: false, minutes: 60, resetAt: nil, willReset: true)
            let roundedTrial = SkydiveQuota.Trial(remaining: 0, exhausted: false, minutes: 0, resetAt: nil, willReset: false)
            workspace.accounts[spare.id] = Account(email: spare.name, plan: "Plus", workspace: nil, updated: now,
                limits: limits, warning: nil, message: nil, reply: nil, daily: nil, binding: "proof",
                skydive: SkydiveQuota(endsAt: now+900000, trial: pending))
            guard workspace.quotaInfo(a)?.skydive?.trial?.remaining == 82,
                  SharedCore.skydiveStatus(sky, now: Date(timeIntervalSince1970: now)) == nil,
                  SharedCore.skydiveStatus(sky, now: Date(timeIntervalSince1970: now + 287400)) == "待刷新",
                  SharedCore.skydiveStatus(sky, now: Date(timeIntervalSince1970: sky.endsAt)) == "试用已结束",
                  roundedTrial.percentage == "<1%", roundedTrial.estimate == "不足 1 分钟",
                  workspace.quotaInfo(linked)?.skydive?.trial?.estimate == "约 49 分钟",
                  workspace.quotaInfo(spare)?.skydive?.trial?.resetText == "首次使用后 7 天重置",
                  workspace.quotaInfo(b)?.skydive == nil, workspace.quotaInfo(a)?.limits?.week == 48
            else { throw LaunchError(message: "Skydive 试用额度与账号或实例不符") }
            workspace.setInfo(nil, for: a)
            guard workspace.quotaInfo(linked) == nil, workspace.quotaInfo(spare)?.skydive?.trial?.remaining == 100
            else { throw LaunchError(message: "清除绑定时试用额度归属异常") }
            workspace.setInfo(active, for: a)
            try verifyRegression(workspace, a, b)
            try await verifyQueue(sample("a", limits))
            try await verifyUpdater()
            workspace.selection = a.id
            try await Task.sleep(for: .milliseconds(650))
            guard let window = NSApp.windows.first(where: { $0.contentView != nil && $0.frame.width > 600 }) else {
                throw LaunchError(message: "未找到工作台窗口")
            }
            try await clickActivities(workspace, in: window, instance: a)
            workspace.selection = a.id
            workspace.busy = true
            workspace.desktopProgress[a.id] = .closingForRestart
            guard workspace.occupied(a), workspace.occupied(linked), !workspace.occupied(b) else {
                throw LaunchError(message: "重启期间的实例占用范围异常")
            }
            try await Task.sleep(for: .milliseconds(350))
            guard var content = window.contentView, frames["desktop-progress"] != nil else {
                throw LaunchError(message: "没有显示桌面重启进度")
            }
            while let parent = content.superview { content = parent }
            try capture(content, page: "restart")
            guard let spinner = toolbarProgress, spinner.window === window, spinner.bounds.width >= 24,
                  spinner.convert(spinner.bounds, to: nil).minX > window.frame.width - 180 else {
                throw LaunchError(message: "进度指示器未靠右或左侧空间不足")
            }
            workspace.busy = false
            workspace.desktopProgress[a.id] = nil
            var libraryTitle: CGRect?
            for (page, tab, width, height) in [("unit-recovery", 2, 940, 620), ("unit-recovery-small", 2, 800, 540), ("account", 0, 800, 540),
                                               ("unbound", 0, 940, 620), ("empty-threads", 1, 800, 540),
                                               ("overview", 0, 800, 540), ("recovery-hub", 0, 800, 540),
                                               ("activities", 0, 940, 620), ("library-wide", 0, 940, 620),
                                               ("library", 0, 800, 540), ("routes", 0, 940, 620), ("sessions", 0, 800, 540)] {
                workspace.refreshSummary = page == "library-wide" ? RefreshProgress(total: 8, completed: 5, failed: 1) : nil
                switch page {
                case "recovery-hub": workspace.selection = "recovery"
                case "unbound", "empty-threads": workspace.selection = b.id
                case "library-wide": workspace.selection = "library"
                default: workspace.selection = tab == 2 || page == "account" ? a.id : page
                }
                workspace.detailTab = tab
                workspace.layoutDark = page == "library"
                NSApp.appearance = NSAppearance(named: page == "library" ? .darkAqua : .aqua)
                window.appearance = NSApp.appearance
                window.setContentSize(NSSize(width: width, height: height))
                try await Task.sleep(for: .milliseconds(420))
                guard var view = window.contentView else { throw LaunchError(message: "窗口内容为空") }
                while let parent = view.superview { view = parent }
                try capture(view, page: page)
                if page == "library" {libraryTitle = frames["library-title"]}
                if page == "sessions" {
                    guard let library = libraryTitle, let sessions = frames["sessions-title"],
                          abs(library.minX - sessions.minX) <= 1, abs(library.minY - sessions.minY) <= 4 else {
                        throw LaunchError(message: "会话总览与账号库的标题未对齐 \(String(describing: libraryTitle)) / \(String(describing: frames["sessions-title"]))")
                    }
                }
            }
            guard let cli = Activity.terminal(["terminal", a.id], in: workspace.state) else {
                throw LaunchError(message: "未生成启动记录")
            }
            workspace.record(Activity(name: linked.name, title: "账号测智", message: "已完成", reply: "示例回复", accountID: linked.id))
            workspace.record(cli)
            workspace.selection = "activities"
            try await Task.sleep(for: .milliseconds(350))
            try capture(content, page: "activities-filled")
            let run = UUID()
            for index in 1...12 {
                workspace.record(Activity(name: "测试 \(index)", title: "账号测智", message: "已完成",
                    reply: "示例回复", details: "示例模型 · 自定义测智", runID: run, ordinal: index, total: 12))
            }
            workspace.showTests = true
            try await Task.sleep(for: .milliseconds(350))
            try capture(content, page: "test-runs")
            try await verifyWidths(workspace, in: window, item: a)
            try await verifyWorkbenchLayouts(workspace, in: window)
            if let snapshot = workspace.state {
                for folders in [true, false] {
                    try await panel(
                        InstancePaths(state: snapshot, item: a, folders: folders).padding(26),
                        page: folders ? "paths" : "client", size: NSSize(width: 680, height: 400))
                }
                try verifyPaths()
                let prefs = UserDefaults.standard
                let previous = prefs.object(forKey: "menuSessions")
                let visible = prefs.object(forKey: "showMenuBar")
                let oldCounts = workspace.menuCounts
                defer {
                    prefs.set(previous, forKey: "menuSessions")
                    prefs.set(visible, forKey: "showMenuBar")
                    workspace.menuCounts = oldCounts
                }
                prefs.set(true, forKey: "showMenuBar")
                prefs.set(true, forKey: "menuSessions")
                workspace.menuCounts[a.id] = SessionCounts(pid: 1234, page: History(threads: [waiting, running], cursor: nil))
                guard workspace.sessionBadge == "待处理 1 · 进行中 1", workspace.counts(for: b) == nil else {
                    throw LaunchError(message: "菜单栏未按实例展示会话状态")
                }
                let menu = DockMenu(workspace: workspace)
                try await panel(menu, page: "menu-bar", size: NSSize(width: 344, height: 514))
                try await panel(menu.instanceCommands(a, 1), page: "menu-instance", size: NSSize(width: 264, height: 278))
                print("PASS menu session counts, instance menu and account usage")
            }
            try await verifyAccessGuide()
            try await panel(VStack(spacing: 20) { UpdateSettings(workspace: workspace, autoCheck: .constant(false), autoInstall: .constant(false)) }, page: "about", size: NSSize(width: 580, height: 550))
            try await panel(ClientSettings(workspace: workspace), page: "settings", size: NSSize(width: 550, height: 535))
            try await panel(InstanceEditor(draft: Draft(), workspace: workspace), page: "new-instance", size: NSSize(width: 600, height: 590))
            try await panel(EmailImportView(workspace: workspace, imported: {}), page: "contacts",
                            size: NSSize(width: 470, height: 365))
            try await panel(AccountEditor(draft: .account(), workspace: workspace), page: "new-account", size: NSSize(width: 600, height: 590))
            try await verifySwitcher(workspace, live: a, idle: b, linked: linked, spare: spare)
            try await panel(AccountDetails(workspace: workspace, id: linked.id), page: "account-details", size: NSSize(width: 570, height: 524))
            try await panel(BatchEditor(workspace: workspace, items: [linked, spare], saved: {}), page: "batch",
                            size: NSSize(width: 460, height: 250))
            try await panel(LoginPage(panel: LoginPanel(item: b, owner: workspace)), page: "login",
                            size: NSSize(width: 760, height: 550))
            try await panel(NodeManager(), page: "nodes", size: NSSize(width: 610, height: 464))
            let example = Session(id: "first", title: "继续处理项目文档", cwd: "/example", status: "idle", updated: now)
            try await panel(RecoverySettings(workspace: workspace, item: a, selected: [example]), page: "recovery",
                            size: NSSize(width: 570, height: 620))
            try await verifyRecovery(workspace, item: a, in: window)
            try await verifyDesktopBeforeSending()
            // The two foreground cases are available separately via --test-windows.
            if CommandLine.arguments.contains("--test-layout") {
                print("PASS layout-only suite, excluding foreground window tests")
                exit(0)
            }
            try await verifyRemoval(workspace, in: window)
            try await verifyWindows()
            exit(0)
        } catch {
            print(error.localizedDescription)
            exit(1)
        }
    }
}
