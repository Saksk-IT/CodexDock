import Foundation
import CryptoKit

enum RecoveryMode: String, Codable, CaseIterable {
    case off = "关闭", notify = "仅提醒", single = "单会话恢复", multi = "多会话恢复"
    var sends: Bool { self == .single || self == .multi }
}

struct RecoveryPolicy: Codable, Equatable {
    var mode: RecoveryMode = .off
    var parallel = SharedCore.defaultParallel
    var serialDirectory = false
    // Legacy builds ignored allowInterrupt. Never infer consent from that field.
    var allowInterrupt = false
    var switchWhileRunning: Bool?
    var automaticPool = false
    var excluded = Set<String>()
    var discover = false

    func excludes(_ row: RecoveryTarget) -> Bool {
        excluded.contains(row.cwd) || excluded.contains(row.project)
    }
}

// New settings never touch Keychain. Old v1 settings are only read when
// the user explicitly chooses migration in Settings.
enum RecoveryVault {
    static func exists(_ key: String) -> Bool {
        LocalSecrets.store.contains(key) || UserDefaults.standard.data(forKey: key) != nil
    }

    static func load<T: Decodable>(_ type: T.Type, for key: String) throws -> T? {
        if let data = try LocalSecrets.store.get(key) { return try JSONDecoder().decode(T.self, from: data) }
        if UserDefaults.standard.data(forKey: key) != nil {
            throw LaunchError(message: "请在设置 → 常规中导入旧版恢复设置，或关闭此规则重新设置。")
        }
        return nil
    }

    static func save<T: Encodable>(_ value: T, for key: String) throws {
        try LocalSecrets.store.put(JSONEncoder().encode(value), name: key)
    }

    static func remove(_ key: String) throws {
        try LocalSecrets.store.put(nil, name: key)
        UserDefaults.standard.removeObject(forKey: key)
    }

    static func migrate(using secret: SymmetricKey) throws {
        let prefix = "recovery.v1."
        let preferences = UserDefaults.standard
        var count = 0
        for key in preferences.dictionaryRepresentation().keys where key.hasPrefix(prefix) {
            let id = String(key.dropFirst(prefix.count))
            guard UUID(uuidString: id) != nil, !LocalSecrets.store.contains(key),
                  let data = preferences.data(forKey: key) else { continue }
            let box = try AES.GCM.SealedBox(combined: data)
            let bytes = try AES.GCM.open(box, using: secret, authenticating: Data(id.utf8))
            _ = try JSONDecoder().decode(RecoveryPlan.self, from: bytes)
            try LocalSecrets.store.put(bytes, name: key, replace: false)
            count += 1
        }
        guard count > 0 else { throw LaunchError(message: "没有需要迁移的旧版恢复规则。") }
    }
}

// A process ID alone can be reused after a client restart. Carry both
// values from the verified snapshot through each job, including queued jobs.
struct RecoveryDesktop: Encodable, Equatable {
    let pid: Int32
    let started: UInt64

    init(_ item: Instance) throws {
        guard let pid = item.pid, let started = item.started, pid > 0, started > 0 else {
            throw LaunchError(message: "无法核对原桌面进程，请从工作台启动该实例。")
        }
        self.pid = pid
        self.started = started
    }

    func pin(_ fields: inout [String: Any]) {
        fields["pid"] = pid
        fields["started"] = started
    }
}

struct RecoveryTarget: Codable, Identifiable {
    let id, cwd, project, turn, state: String
    let sent: Bool
    var title: String?
    var desktop: Bool?
    var desktopContext, policyContext: String?
    var quotaSystemError: Bool?
    var switchInterrupted: Bool?
    var ended, updated: Double?

    var canSend: Bool { SharedCore.review(self, selected: true, excluded: false, cancelled: false) == .resume }
    var selection: [String: String] { ["id": id, "cwd": cwd] }
    // Both quit and dispatch must refer to the same reviewed desktop turn.
    var verification: [String: Any] {
        var fields: [String: Any] = ["id": id, "cwd": cwd, "project": project, "turn": turn]
        fields["desktop"] = desktop
        fields["desktopContext"] = desktopContext
        fields["policyContext"] = policyContext
        if state == "running" { fields["running"] = true }
        return fields
    }
    var session: Session {
        Session(id: id, title: title ?? String(id.prefix(8)), cwd: cwd, status: nil, updated: updated)
    }
    var label: String {
        if sent { return "已尝试 · 不重发" }
        switch state {
        case "quota": return "额度中断"
        case "running": return "执行中"
        case "waiting": return "等待交互"
        case "completed": return "已完成"
        case "interrupted": return "已停止"
        case "stopped": return "其他中断"
        case "previous": return "较早轮次"
        default: return "待核对"
        }
    }

    func matches(_ other: Self) -> Bool {
        id == other.id && turn == other.turn && project == other.project && cwd == other.cwd &&
            desktopContext == other.desktopContext && policyContext == other.policyContext &&
            (desktop != true || other.desktop == true)
    }

    static func inspect(_ id: String, _ rows: [[String: String]], desktop: RecoveryDesktop,
                        since: UInt64? = nil, beforeQuit: Bool = false, handoff: Bool = false,
                        activeQuit: Bool = false, switchID: UUID? = nil) async throws -> [Self] {
        var request: [String: Any] = ["items": rows, "beforeQuit": beforeQuit]
        request["since"] = since
        if handoff { request["handoff"] = true }
        if activeQuit { request["activeQuit"] = true }
        request["switchID"] = switchID?.uuidString
        desktop.pin(&request)
        return try await read("watch-turn", id, request)
    }

    // Only for previewing a rule without a connected desktop. This result
    // cannot be used to decide whether an open window can be closed.
    static func preview(_ id: String, _ rows: [[String: String]], since: UInt64? = nil) async throws -> [Self] {
        var request: [String: Any] = ["items": rows]
        request["since"] = since
        return try await read("preview-turn", id, request)
    }

    private static func read(_ verb: String, _ id: String, _ request: [String: Any]) async throws -> [Self] {
        try Task.checkCancellation()
        let data = try JSONSerialization.data(withJSONObject: request)
        let result = try await Task.detached {
            try JSONDecoder().decode([Self].self, from: Runtime.call([verb, id], input: data))
        }.value
        try Task.checkCancellation()
        return result
    }
}

struct RecoveryPlan: Codable {
    static let global = "global"
    static let standardPrompt = "请检查上次已完成的工作，从中断处继续，避免重复已完成的操作。"
    let targets: [RecoveryTarget]
    let backups: [String]
    let logins: Set<String>
    let short, week: Int
    let prompt: String
    let quitDesktop: Bool
    var policy: RecoveryPolicy?

    // A migrated rule always retains exactly the approved logins and targets.
    var options: RecoveryPolicy {
        policy ?? RecoveryPolicy(mode: .multi, parallel: 1, serialDirectory: true)
    }
    var limit: Int { options.mode == .multi ? SharedCore.parallel(options.parallel) : 1 }
    var thresholds: SwitchRule { SwitchRule(short: short, week: week) }
    private static func key(_ id: String) -> String { "recovery.v1." + id }
    private static func disabled(_ id: String) -> String { "recovery.off." + id }
    static func override(_ id: String) -> Bool {
        RecoveryVault.exists(key(id)) || UserDefaults.standard.bool(forKey: disabled(id))
    }
    static func scope(_ id: String) -> String { override(id) ? id : global }
    static func enabled(_ id: String) -> Bool {
        RecoveryVault.exists(key(scope(id)))
    }
    static func remove(_ id: String, disable: Bool = false) throws {
        try RecoveryVault.remove(key(id))
        if disable && id != global { UserDefaults.standard.set(true, forKey: disabled(id)) }
        else { UserDefaults.standard.removeObject(forKey: disabled(id)) }
    }

    static func load(_ id: String) throws -> Self? {
        let resolved = scope(id)
        return try RecoveryVault.load(Self.self, for: key(resolved))
    }

    func save(_ id: String) throws {
        guard options.mode != .off else { try Self.remove(id, disable: true); return }
        try RecoveryVault.save(self, for: Self.key(id))
        UserDefaults.standard.removeObject(forKey: Self.disabled(id))
    }

    func permits(_ info: Account) -> Bool {
        let now = Date().timeIntervalSince1970
        guard let key = info.loginKey, info.binding != nil, info.warning == nil,
              SharedCore.fresh(info.updated, now: now, skew: 2),
              SharedCore.current(info.limits, now: now)
        else { return false }
        return options.automaticPool || logins.contains(key)
    }

    func depleted(_ info: Account) -> Bool {
        guard permits(info), let limits = info.limits else { return false }
        return SharedCore.depleted(limits, rule: thresholds)
    }

    func score(_ info: Account, excluding original: Account) -> Double? {
        guard permits(info), info.loginKey != original.loginKey, let limits = info.limits else { return nil }
        return SharedCore.score(limits, rule: thresholds, now: Date().timeIntervalSince1970)
    }

    private func decision(_ row: RecoveryTarget, cancelled: Bool = false, canPause: Bool = false) -> SharedCore.RecoveryDecision {
        let scope = options
        let selected = scope.discover || targets.contains { $0.id == row.id && $0.cwd == row.cwd && $0.project == row.project }
        return SharedCore.review(row, selected: scope.mode.sends && selected, excluded: scope.excludes(row),
                                 cancelled: cancelled, canPause: canPause)
    }

    func pending(_ rows: [RecoveryTarget], skipping cancelled: Set<String> = [], canPause: Bool = false) -> [RecoveryTarget] {
        var running = [RecoveryTarget](), failed = [RecoveryTarget]()
        for row in rows {
            switch decision(row, cancelled: cancelled.contains(row.turn), canPause: canPause) {
            case .pause: running.append(row)
            case .resume: failed.append(row)
            default: break
            }
        }
        // A single-session rule may never close two running sessions.
        let eligible = running + failed
        return options.mode == .single ? Array(eligible.prefix(1)) : eligible
    }

    func checkActivity(_ rows: [RecoveryTarget], allowing targets: [RecoveryTarget] = []) throws {
        var blocked = false
        for row in rows {
            let authorized = targets.contains { $0.state == "running" && $0.matches(row) }
            switch decision(row, canPause: authorized) {
            case .needsAttention:
                throw LaunchError(message: "[turn_waiting] 有会话等待审批、输入或核对，保留桌面窗口。")
            case .running: blocked = true
            case .skip, .resume, .pause: break
            }
        }
        if blocked { throw LaunchError(message: "[turn_running] 其他任务仍在运行，结束后再检查。") }
    }
}

// Give each project one slot before starting a second session in any of them.
struct RecoveryQueue {
    private var rows: [RecoveryTarget]
    private var active = [String: String]()
    private let limit: Int
    private let serial: Bool

    init(_ targets: [RecoveryTarget], plan: RecoveryPlan) {
        limit = plan.limit
        serial = plan.options.serialDirectory
        var seen = Set<String>()
        let unique = targets.filter { seen.insert($0.id).inserted }
        rows = SharedCore.recoveryOrder(unique.map(\.project)).map { unique[$0] }
    }
    var idle: Bool { active.isEmpty }
    var hasPending: Bool { !rows.isEmpty }
    mutating func take() -> RecoveryTarget? {
        guard SharedCore.canStart(busy: active.count, limit: limit, directoryBusy: false),
              let index = rows.firstIndex(where: { row in
            SharedCore.canStart(busy: active.count, limit: limit, directoryBusy: serial && active.values.contains(row.project))
        }) else { return nil }
        let row = rows.remove(at: index)
        active[row.id] = row.project
        return row
    }
    mutating func finish(_ id: String) { active[id] = nil }
}
