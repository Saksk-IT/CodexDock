import Foundation

// Never store argv, stdin, user-facing error strings, replies, URLs or account names.
// The export and the on-disk ring use the same closed vocabulary.
final class Journal: @unchecked Sendable {
    struct Event: Codable {
        let time: Date
        let session: UUID?
        let operation, status: String
        let elapsedMs: Int?
        let reason: String?
        let request: UUID?
        let batch: UUID?
        let profile: Int?
    }

    static let shared = Journal()
    static let capacity = 2000
    private static let operations: Set<String> = [
        "list","node-run","node-probe","node-import","node-config","route","configure","edit","create",
        "binding-status","remove-instance","bind","classify","save-account","batch","import","contacts","export","swap",
        "check-proxy","proxy-ip","web-login","authorize","redeem","test","wake","account","threads",
        "turns","inspect","preview-turn","watch-turn","open-thread","native-ready","native-account","quit-idle","continue-turn","desktop","terminal","terminal-login","terminal-logout",
        "terminal-resume","terminal-resume-here","overview","library","routes","activities","sessions",
        "recovery","instance","startup","ui","update-check","update-download","update-install","permissions",
        "client-update","proxy-engine","task","queue","archive","clear-history","clear-log","diagnostics",
        "node-status","node-start","node-stop","node-remove","node-install","node-download","node-check",
        "login-panel","login-embedded","login-browser","login-callback","login-copy","desktop-force-quit",
        "batch-summary","batch-copy","access-guide","task-cancel",
        "desktop-clients","switch-plan","desktop-bound","切换账号","定位窗口","skydive-close",
        "启动桌面版","重启桌面版","退出桌面版","显示窗口","启动 CLI","恢复会话","终端登录","终端退出登录",
        "浏览器授权","刷新额度","账号测智","唤醒","使用重置卡","互换并恢复","跨项目恢复","账号绑定","自动换号续跑"
    ]
    private static let statuses: Set<String> = ["start","ok","failed","cancelled","queued","warning","open"]
    private static let classes: [(String, [String])] = [
        ("terminal_busy", ["终端或后台客户端","终端客户端"]),
        ("desktop_pid_alive", ["PID "]), ("foreign_or_invalid_lock", ["其他主机","占用标记格式"]),
        ("socket_without_owner", ["缺少对应进程"]), ("socket_unverified", ["通信路径","通信端点","通信仍有监听"]),
        ("permission", ["权限","无权","不允许","permission"]), ("operation_busy", ["后台操作","正在执行","排队中"]),
        ("http_502", ["502"]), ("http_429", ["429"]), ("http_403", ["403"]),
        ("clipboard", ["剪贴板","粘贴板","复制"]), ("keychain", ["钥匙串"]),
        ("callback", ["回调"]), ("desktop_busy", ["桌面","Skydive"]),
        ("timeout", ["超时","timed out"]), ("signature", ["签名","摘要","校验"]),
        ("offline", ["网络","离线","offline"]), ("proxy", ["代理","节点"]), ("quota", ["额度"]),
        ("identity", ["身份","登录已变化","不匹配"]), ("login", ["授权","登录"]),
        ("project", ["项目"]), ("session", ["会话"]), ("client", ["CLI","客户端"]),
        ("storage", ["目录","文件"]), ("cancelled", ["取消"]), ("decode", ["解码","格式"])
    ]

    private let queue = DispatchQueue(label: "CodexDock.diagnostics", qos: .utility)
    private let session = UUID()
    private var events = [Event]()
    private var profiles = [UUID: Int]()
    private let directory: URL?
    private var file: URL? { directory?.appendingPathComponent("events.json") }

    init(folder: URL? = nil) {
        #if LAYOUT_TEST
        directory = folder
        #else
        directory = folder ?? FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)
            .first?.appendingPathComponent("Logs/CodexDock", isDirectory: true)
        #endif
        guard let file, let directory, Self.regular(directory, directory: true), Self.regular(file),
              let bytes = try? Data(contentsOf: file), let old = try? JSONDecoder().decode([Event].self, from: bytes)
        else { return }
        events = old.suffix(Self.capacity).filter { event in
            Self.operations.contains(event.operation) && Self.statuses.contains(event.status) &&
                (event.reason == nil || event.reason == "unknown" || Self.classes.contains { $0.0 == event.reason })
        }
    }

    private static func regular(_ path: URL, directory: Bool = false) -> Bool {
        guard let attrs = try? FileManager.default.attributesOfItem(atPath: path.path),
              let type = attrs[.type] as? FileAttributeType else { return false }
        if directory { return type == .typeDirectory }
        return type == .typeRegular && (attrs[.referenceCount] as? NSNumber)?.intValue == 1 &&
            (attrs[.size] as? NSNumber)?.intValue ?? Int.max <= 2 * 1024 * 1024
    }

    private func save() {
        guard let directory, let file else { return }
        do {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true,
                                                    attributes: [.posixPermissions: 0o700])
            guard Self.regular(directory, directory: true) else { return }
            if FileManager.default.fileExists(atPath: file.path), !Self.regular(file) { return }
            let data = try JSONEncoder().encode(events)
            try data.write(to: file, options: .atomic)
            try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
        } catch { /* Keep the in-memory events available even on read-only volumes. */ }
    }

    static func operation(_ name: String) -> String { operations.contains(name) ? name : "task" }

    func add(_ operation: String, _ status: String = "ok", error: String? = nil,
             request: UUID? = nil, profile: String? = nil, batch: UUID? = nil, elapsed: TimeInterval? = nil) {
        let now = Date()
        let reason = error.map { text in
            Self.classes.first(where: { $0.1.contains(where: { text.localizedCaseInsensitiveContains($0) }) })?.0 ?? "unknown"
        }
        let id = profile.flatMap(UUID.init(uuidString:))
        queue.async {
            if let id, self.profiles[id] == nil { self.profiles[id] = self.profiles.count + 1 }
            let event = Event(time: now, session: self.session, operation: Self.operation(operation),
                              status: Self.statuses.contains(status) ? status : "warning",
                              elapsedMs: elapsed.map { Int(max(0, $0 * 1000)) }, reason: reason,
                              request: request, batch: batch, profile: id.flatMap { self.profiles[$0] })
            self.events.append(event)
            if self.events.count > Self.capacity { self.events.removeFirst(self.events.count - Self.capacity) }
            if status != "start" && status != "queued" { self.save() }
        }
    }

    func measure<T>(_ operation: String, profile: String? = nil, _ work: () throws -> T) rethrows -> T {
        let key = UUID(), start = ProcessInfo.processInfo.systemUptime
        add(operation, "start", request: key, profile: profile)
        do {
            let result = try work()
            add(operation, request: key, profile: profile, elapsed: ProcessInfo.processInfo.systemUptime - start)
            return result
        } catch {
            add(operation, error is CancellationError ? "cancelled" : "failed", error: error.localizedDescription, request: key, profile: profile,
                elapsed: ProcessInfo.processInfo.systemUptime - start)
            throw error
        }
    }

    func flush() {
        queue.sync { if !events.isEmpty { save() } }
    }

    func snapshot() throws -> [[String: Any]] {
        let entries = queue.sync { events }
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        return try JSONSerialization.jsonObject(with: encoder.encode(entries)) as? [[String: Any]] ?? []
    }

    func clear() throws {
        try queue.sync {
            if let directory, let file, Self.regular(directory, directory: true), FileManager.default.fileExists(atPath: file.path) {
                guard Self.regular(file) else { throw CocoaError(.fileWriteNoPermission) }
                try FileManager.default.removeItem(at: file)
            }
            events.removeAll()
            profiles.removeAll()
        }
    }
}
