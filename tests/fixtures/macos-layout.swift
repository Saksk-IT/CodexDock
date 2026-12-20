// The layout host has its own bundle identifier and no account helper.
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
    static var frames = [String: CGRect]()
    static weak var activitiesRow: NSView?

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

    static func verifyManagement(live: Instance, idle: Instance, state: Snapshot?) throws {
        let cache = SettingsKeys()
        var reads = 0
        for _ in 1...12 {
            _ = try cache.access(.recovery) { reads += 1; return SymmetricKey(size: .bits256) }
            _ = try? cache.access(.nodes) { reads += 1; throw CancellationError() }
        }
        guard reads == 2 else { throw LaunchError(message: "同一设置密钥重复请求授权") }
        cache.allowRetry()
        _ = try cache.access(.nodes) { reads += 1; return SymmetricKey(size: .bits256) }
        _ = try cache.access(.recovery) { throw CancellationError() }
        guard reads == 3 else { throw LaunchError(message: "钥匙串重试没有生效") }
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

    static func verifyUpdater() throws {
        let key = Curve25519.Signing.PrivateKey()
        let signer = key.publicKey.rawRepresentation
        let bytes = Data([80, 75, 3, 4, 12, 10, 54])
        let hash = SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
        let message = Data("CodexDock-macos-arm64\n1.2.3\n7\n\(hash)\n".utf8)
        let signature = try key.signature(for: message)
        func accepts(_ target: String = "1.2.3", _ current: String = "1.2.2", zip: Data? = nil,
                     sig: Data? = nil, publicKey: Data? = nil) -> Bool {
            let checksum = Data("\(hash)  CodexDock-macos-arm64-\(target).zip\n".utf8)
            return (try? MacUpdate(version: target, current: current, zip: zip ?? bytes, checksum: checksum,
                                   signature: sig ?? signature, key: publicKey ?? signer)) != nil
        }
        guard accepts(), !accepts("1.2.4"), !accepts("1.2.3","1.2.3"), !accepts("1.2.3","1.2.10"),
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
        guard let envelope, envelope.contains("default-src 'none'"), envelope.contains("svg{width:100%}"),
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
        progress.finish(failed: true)
        progress.finish(cancelled: true)
        progress.finish()
        var scope = LibraryScope()
        scope.quality = 1
        guard grouped.count == 3, grouped[0].total == 12, grouped[0].replies == 11, grouped[0].failed == 1,
              progress.finished, progress.failed == 1, progress.cancelled == 1,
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
        try log.clear()
        guard try log.snapshot().isEmpty else { throw LaunchError(message: "日志清空失败") }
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
              abs(divider.minX - 220) <= 1, divider.width <= 1,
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
        if page == "drawing" {
            func webView(in view: NSView) -> WKWebView? {
                if let web = view as? WKWebView { return web }
                for child in view.subviews {
                    if let web = webView(in: child) { return web }
                }
                return nil
            }
            guard let web = webView(in: content) else { throw LaunchError(message: "没有创建预览窗口") }
            for _ in 0..<30 {
                try await Task.sleep(for: .milliseconds(100))
                guard !web.isLoading, let image = try? await web.takeSnapshot(configuration: nil),
                      let tiff = image.tiffRepresentation, let bitmap = NSBitmapImageRep(data: tiff),
                      let color = bitmap.colorAt(x: bitmap.pixelsWide / 2, y: bitmap.pixelsHigh / 2)?.usingColorSpace(.sRGB),
                      color.blueComponent > 0.65, color.redComponent < 0.3 else { continue }
                try bitmap.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "target/layout/drawing-web.png"))
                return
            }
            throw LaunchError(message: "绘图预览没有实际显示 HTML 内的蓝色图形")
        }
    }

    static func verifyWindows() async throws {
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
            config.activates = false
            config.arguments = args
            let app = try await NSWorkspace.shared.openApplication(at: fixture, configuration: config)
            guard app.bundleIdentifier == identifier, app.bundleURL?.standardizedFileURL == fixture.standardizedFileURL,
                  !apps.contains(app) else { throw LaunchError(message: "未收到独立测试进程") }
            apps.append(app)
            try await Task.sleep(for: .milliseconds(800))
        }
        let first = apps[0], second = apps[1]
        guard !InstanceWindow.visible(first.processIdentifier), InstanceWindow.visible(second.processIdentifier) else {
            throw LaunchError(message: "测试窗口最小化状态异常")
        }
        NSApp.activate()
        try await Task.sleep(for: .milliseconds(250))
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
        let size = NSSize(width: 684, height: 516)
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

    static func run(_ workspace: Workspace) async {
        do {
            guard !Updates.version.isEmpty,
                  let url = Bundle.main.url(forResource: "CodexDock", withExtension: "icns"),
                  let icon = NSImage(contentsOf: url) else {
                throw LaunchError(message: "无法读取安装包版本或图标")
            }
            NSApp.applicationIconImage = icon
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
            try await verifyDrawings()
            try await verifyCallbacks()
            try verifyManagement(live: a, idle: b, state: workspace.state)
            guard workspace.active.map(\.id) == ["a","b"], workspace.pool.map(\.id) == ["second"],
                  workspace.refreshTargets.map(\.id) == ["a","second"], workspace.related(linked)?.id == a.id,
                  Draft.account().email != nil, Draft().email == nil, Draft(spare).email == spare.email,
                  (try? workspace.bindingInput(b, account: linked)) == nil,
                  (try? workspace.bindingInput(b, account: spare)) != nil
            else { throw LaunchError(message: "账号库与实例归属或绑定范围异常") }
            let now = Date().timeIntervalSince1970
            let limits = Limits(short: 72.5, week: 48, shortReset: now + 9000, weekReset: now + 325000,
                                allowed: true, credits: 1, expiry: nil)
            let target = RecoveryTarget(id: "first", cwd: "/example", project: "A", turn: "t1", state: "quota", sent: false)
            let moved = RecoveryTarget(id: "first", cwd: "/example", project: "B", turn: "t2", state: "quota", sent: false)
            let sent = RecoveryTarget(id: "first", cwd: "/example", project: "A", turn: "t3", state: "quota", sent: true)
            let rule = RecoveryPlan(targets: [target], backups: ["backup"], logins: ["a", "b"], short: 5, week: 10,
                                    prompt: "继续", quitDesktop: false)
            let low = Limits(short: 0, week: 90, shortReset: nil, weekReset: nil, allowed: false, credits: nil, expiry: nil)
            func sample(_ key: String, _ quota: Limits) -> Account {
                Account(email: key + "@example.invalid", plan: nil, workspace: nil, updated: now, limits: quota,
                        warning: nil, message: nil, reply: nil, daily: nil, binding: "proof", loginKey: key)
            }
            let depleted = sample("a", low)
            guard rule.depleted(depleted), !rule.depleted(sample("c", low)),
                  rule.score(sample("a", limits), excluding: depleted) == nil,
                  rule.score(sample("b", low), excluding: depleted) == nil,
                  rule.score(sample("c", limits), excluding: depleted) == nil,
                  rule.score(sample("b", limits), excluding: depleted) == 48,
                  rule.pending([moved, target, sent]).map(\.turn) == ["t1"]
            else { throw LaunchError(message: "自动续跑范围或额度异常") }
            workspace.accounts[a.id] = Account(email: "example@example.invalid", plan: "Plus",
                workspace: "开发", updated: now, limits: limits, warning: nil, message: nil, reply: nil,
                daily: (10...23).map { UsageDay(date: "2026-01-\($0)", tokens: (($0 * 179) % 1400 + 200) * 100000) }, binding: "proof")
            workspace.accounts[linked.id] = workspace.accounts[a.id]
            workspace.accounts[spare.id] = Account(email: spare.name, plan: "Plus", workspace: nil, updated: now,
                limits: limits, warning: nil, message: nil, reply: nil, daily: nil, binding: "proof")
            try verifyRegression(workspace, a, b)
            try await verifyQueue(sample("a", limits))
            try verifyUpdater()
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
            workspace.busy = false
            workspace.desktopProgress[a.id] = nil
            for (page, tab, width, height) in [("paths", 2, 940, 620), ("paths-small", 2, 800, 540), ("account", 0, 800, 540),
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
                if tab == 2 { try verifyPaths() }
                if page == "sessions" {
                    guard let library = frames["library-title"], let sessions = frames["sessions-title"],
                          abs(library.minX - sessions.minX) <= 1, abs(library.minY - sessions.minY) <= 4 else {
                        throw LaunchError(message: "会话总览与账号库的标题未对齐")
                    }
                }
            }
            guard let cli = Activity.terminal(["terminal", a.id], in: workspace.state) else {
                throw LaunchError(message: "未生成启动记录")
            }
            workspace.record(Activity(name: b.name, title: "账号测智", message: "已完成", reply: "示例回复"))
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
            try await panel(AccessGuide(), page: "permissions", size: NSSize(width: 510, height: 510))
            try await panel(UpdateSettings(workspace: workspace), page: "about", size: NSSize(width: 550, height: 490))
            try await panel(ClientSettings(workspace: workspace), page: "settings", size: NSSize(width: 550, height: 535))
            try await panel(InstanceEditor(draft: Draft(), workspace: workspace), page: "new-instance", size: NSSize(width: 500, height: 474))
            try await panel(EmailImportView(workspace: workspace, imported: {}), page: "contacts",
                            size: NSSize(width: 470, height: 365))
            try await panel(AccountEditor(draft: .account(), workspace: workspace), page: "new-account", size: NSSize(width: 500, height: 418))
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
            try await verifyWindows()
            exit(0)
        } catch {
            print(error.localizedDescription)
            exit(1)
        }
    }
}
