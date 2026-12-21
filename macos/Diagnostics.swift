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

    enum RecoveryStage: String, Codable {
        case inspect, prepared, verified, closing, binding, bound, ready, recheck, sending, accepted, manual, blocked, ended, abandoned
    }
    struct RecoveryEvent: Codable {
        let time: Date
        let batch: UUID
        let stage: RecoveryStage
        let helper: String?
        let protocolVersion, adapterRevision: Int?
        let helperStarted: UInt64?
        let compatible: Bool?
        let count: Int
        let runningAtSwitch: Int?
        let testSwitch: Bool?
        let switched: Bool
        let attempted: Int
        let reason: String?

        var safe: Bool {
            (helper.map { $0.count <= 32 && $0.allSatisfy { $0.isNumber || $0 == "." } } ?? true) &&
                (reason.map(SharedCore.knownJournalReason) ?? true)
        }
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
        "浏览器授权","刷新额度","账号测智","唤醒","使用重置卡","互换并恢复","跨项目恢复","账号绑定","自动换号续跑","切号续跑测试"
    ]
    private static let statuses: Set<String> = ["start","ok","failed","cancelled","queued","warning","open"]
    private let queue = DispatchQueue(label: "CodexDock.diagnostics", qos: .utility)
    private let session = UUID()
    private var events = [Event]()
    private var recovery = [RecoveryEvent]()
    private var recoveryFile: URL? { directory?.appendingPathComponent("recovery.json") }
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
        if let directory, Self.regular(directory, directory: true), let recoveryFile, Self.regular(recoveryFile),
           let data = try? Data(contentsOf: recoveryFile), let saved = try? JSONDecoder().decode([RecoveryEvent].self, from: data) {
            recovery = saved.suffix(Self.capacity).filter(\.safe)
        }
        guard let file, let directory, Self.regular(directory, directory: true), Self.regular(file),
              let bytes = try? Data(contentsOf: file), let old = try? JSONDecoder().decode([Event].self, from: bytes)
        else { return }
        events = old.suffix(Self.capacity).filter { event in
            Self.operations.contains(event.operation) && Self.statuses.contains(event.status) &&
                (event.reason.map(SharedCore.knownJournalReason) ?? true)
        }
    }

    private static func regular(_ path: URL, directory: Bool = false) -> Bool {
        guard let attrs = try? FileManager.default.attributesOfItem(atPath: path.path),
              let type = attrs[.type] as? FileAttributeType else { return false }
        if directory { return type == .typeDirectory }
        return type == .typeRegular && (attrs[.referenceCount] as? NSNumber)?.intValue == 1 &&
            (attrs[.size] as? NSNumber)?.intValue ?? Int.max <= 2 * 1024 * 1024
    }

    private func save(recoveryOnly: Bool = false) {
        guard let directory, let file = recoveryOnly ? recoveryFile : file else { return }
        do {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true,
                                                    attributes: [.posixPermissions: 0o700])
            guard Self.regular(directory, directory: true) else { return }
            if FileManager.default.fileExists(atPath: file.path), !Self.regular(file) { return }
            let data = try recoveryOnly ? JSONEncoder().encode(recovery) : JSONEncoder().encode(events)
            try data.write(to: file, options: .atomic)
            try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
        } catch { /* Keep the in-memory events available even on read-only volumes. */ }
    }

    static func operation(_ name: String) -> String { operations.contains(name) ? name : "task" }

    func add(_ operation: String, _ status: String = "ok", error: String? = nil,
             request: UUID? = nil, profile: String? = nil, batch: UUID? = nil, elapsed: TimeInterval? = nil) {
        let now = Date()
        let reason = error.map(SharedCore.journalCategory)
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

    func trace(_ batch: RecoveryBatch, _ stage: RecoveryStage, account: Account? = nil, reason: String? = nil) {
        let event = RecoveryEvent(time: Date(), batch: batch.id, stage: stage, helper: account?.bridge?.helperVersion,
            protocolVersion: account?.bridge?.protocolVersion, adapterRevision: account?.bridge?.adapterRevision,
            helperStarted: account?.bridge?.helperStarted,
            compatible: batch.activeSwitch ? account?.activeQuitCompatible : account?.bridgeCompatible,
            count: batch.entries.count, runningAtSwitch: batch.entries.filter { $0.target.state == "running" }.count,
            testSwitch: batch.testSwitch, switched: batch.switched,
            attempted: batch.entries.filter { $0.attempted == true }.count, reason: reason)
        guard event.safe else { return }
        queue.async {
            self.recovery.append(event)
            if self.recovery.count > Self.capacity { self.recovery.removeFirst() }
            self.save(recoveryOnly: true)
        }
    }

    func recoveryEvents(for id: UUID) -> [RecoveryEvent] {
        queue.sync { recovery.filter { $0.batch == id } }
    }

    func recoverySnapshot() throws -> [[String: Any]] {
        let entries = queue.sync { recovery }
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        return try JSONSerialization.jsonObject(with: encoder.encode(entries)) as? [[String: Any]] ?? []
    }

    func measure<T>(_ operation: String, profile: String? = nil, _ work: () throws -> T) rethrows -> T {
        let key = UUID(), start = ProcessInfo.processInfo.systemUptime
        add(operation, "start", request: key, profile: profile)
        do {
            let result = try work()
            add(operation, request: key, profile: profile, elapsed: ProcessInfo.processInfo.systemUptime - start)
            return result
        } catch {
            add(operation, error is CancellationError ? "cancelled" : "failed", error: (error as? LaunchError)?.message ?? error.localizedDescription, request: key, profile: profile,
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
            for file in [file, recoveryFile].compactMap({ $0 }) where FileManager.default.fileExists(atPath: file.path) {
                guard let directory, Self.regular(directory, directory: true) else { throw CocoaError(.fileWriteNoPermission) }
                guard Self.regular(file) else { throw CocoaError(.fileWriteNoPermission) }
                try FileManager.default.removeItem(at: file)
            }
            recovery.removeAll()
            events.removeAll()
            profiles.removeAll()
        }
    }
}
