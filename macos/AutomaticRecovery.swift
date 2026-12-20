import SwiftUI
import CryptoKit

struct RecoveryTarget: Codable, Identifiable {
    let id, cwd, project, turn, state: String
    let sent: Bool

    var canSend: Bool { state == "quota" && !sent }
    var selection: [String: String] { ["id": id, "cwd": cwd] }

    static func inspect(_ id: String, _ rows: [[String: String]], beforeQuit: Bool = false) async throws -> [Self] {
        try await Task.detached {
            let data = try JSONSerialization.data(withJSONObject: ["items": rows, "beforeQuit": beforeQuit] as [String: Any])
            return try JSONDecoder().decode([Self].self, from: Runtime.call(["watch-turn", id], input: data))
        }.value
    }
}

// Bind consent to both the instance pool and the actual logins in it. A new
// login in a previously allowed slot cannot participate without confirmation.
struct RecoveryPlan: Codable {
    let targets: [RecoveryTarget]
    let backups: [String]
    let logins: Set<String>
    let short, week: Int
    let prompt: String
    let quitDesktop: Bool

    private static func key(_ id: String) -> String { "recovery.v1." + id }
    static func enabled(_ id: String) -> Bool { UserDefaults.standard.data(forKey: key(id)) != nil }
    static func remove(_ id: String) { UserDefaults.standard.removeObject(forKey: key(id)) }

    static func load(_ id: String) throws -> Self? {
        guard let data = UserDefaults.standard.data(forKey: key(id)) else { return nil }
        let box = try AES.GCM.SealedBox(combined: data)
        let bytes = try AES.GCM.open(box, using: LocalSecrets.key("recovery-v1", create: false), authenticating: Data(id.utf8))
        return try JSONDecoder().decode(Self.self, from: bytes)
    }

    func save(_ id: String) throws {
        let box = try AES.GCM.seal(JSONEncoder().encode(self), using: LocalSecrets.key("recovery-v1", create: true),
                                   authenticating: Data(id.utf8))
        guard let data = box.combined else { throw LaunchError(message: "无法加密续跑设置。") }
        UserDefaults.standard.set(data, forKey: Self.key(id))
    }

    func permits(_ info: Account) -> Bool {
        guard let key = info.loginKey, info.binding != nil else { return false }
        return logins.contains(key)
    }

    func depleted(_ info: Account) -> Bool {
        guard permits(info), let limits = info.limits else { return false }
        return limits.allowed == false || limits.short.map { $0 <= Double(short) } == true ||
            limits.week.map { $0 <= Double(week) } == true
    }

    func score(_ info: Account, excluding original: Account) -> Double? {
        guard permits(info), info.loginKey != original.loginKey,
              let limits = info.limits, limits.allowed != false, let h = limits.short, let w = limits.week,
              h > Double(short), w > Double(week), h <= 100, w <= 100 else { return nil }
        return min(h, w)
    }

    func pending(_ rows: [RecoveryTarget]) -> [RecoveryTarget] {
        rows.filter { row in
            row.canSend && targets.contains { $0.id == row.id && $0.cwd == row.cwd && $0.project == row.project }
        }
    }
}

@MainActor
extension Workspace {
    func disableRecovery(_ id: String) {
        RecoveryPlan.remove(id)
        recoveryTasks[id]?.cancel()
        recoveryJobs[id]?.cancel()
        recoveryStatus[id] = recoveryTasks[id] == nil ? "已停用" : "正在停止，已发送的指令无法撤回"
    }

    func scheduleRecovery(_ requested: String? = nil) {
        guard !busy, state?.cli != nil else { return }
        for item in active where requested == nil || requested == item.id {
            let id = item.id
            guard RecoveryPlan.enabled(id), recoveryTasks[id] == nil,
                  requested != nil || Date() >= nextRecovery[id, default: .distantPast] else { continue }
            guard availableForRecovery(item) else {
                recoveryStatus[id] = "请检查登录、实例状态或等待其他任务结束"
                continue
            }
            jobs[id] = "检查自动续跑"
            recoveryTasks[id] = Task { await self.recover(item) }
        }
    }

    private func availableForRecovery(_ item: Instance) -> Bool {
        !item.options.archived && !item.options.flagged && related(item)?.options.flagged != true &&
        item.hasLogin && !occupied(item) && loginWindows[item.id] == nil
    }

    private func readForRecovery(_ id: String) async throws -> Account {
        try Task.checkCancellation()
        let info = try await Task.detached {
            try JSONDecoder().decode(Account.self, from: Runtime.call(["account", id]))
        }.value
        try Task.checkCancellation()
        accounts[id] = info
        issues[id] = info.warning
        refresh.finish(id, failed: info.limits == nil)
        return info
    }

    private func candidate(_ plan: RecoveryPlan, excluding info: Account) async throws -> (Instance, Account) {
        var best: (Instance, Account, Double)?
        for other in pool where plan.backups.contains(other.id) && other.pid == nil && availableForRecovery(other) {
            try Task.checkCancellation()
            jobs[other.id] = "检查备用账号"
            defer { jobs[other.id] = nil }
            guard let checked = try? await readForRecovery(other.id), let score = plan.score(checked, excluding: info),
                  score > (best?.2 ?? 0) else { continue }
            best = (other, checked, score)
        }
        try Task.checkCancellation()
        guard let best, availableForRecovery(best.0) else {
            throw LaunchError(message: "暂无身份匹配、空闲且额度充足的备用账号。")
        }
        return (best.0, best.1)
    }

    private func quitForRecovery(_ id: String, pid: Int32, snapshot: Snapshot) async throws {
        try Task.checkCancellation()
        guard let app = NSRunningApplication(processIdentifier: pid), app.bundleIdentifier == "com.openai.codex",
              app.bundleURL?.resolvingSymlinksInPath().path == snapshot.desktop,
              snapshot.instances.contains(where: { $0.id == id && $0.pid == pid }), app.terminate()
        else { throw LaunchError(message: "无法核实或退出桌面窗口，请手动退出。") }
        for _ in 0..<40 where !app.isTerminated { try await Task.sleep(for: .milliseconds(250)) }
        guard app.isTerminated else { throw LaunchError(message: "请处理桌面版的退出提示，未强制关闭。") }
    }

    private func send(_ row: RecoveryTarget, id: String, plan: RecoveryPlan, info: Account) async throws {
        try Task.checkCancellation()
        var fields: [String: Any] = info.identity
        fields["loginKey"] = info.loginKey
        fields["binding"] = info.binding
        fields["id"] = row.id
        fields["cwd"] = row.cwd
        fields["project"] = row.project
        fields["turn"] = row.turn
        fields["short"] = plan.short
        fields["week"] = plan.week
        fields["prompt"] = plan.prompt
        let input = try JSONSerialization.data(withJSONObject: fields)
        let job = JobControl()
        recoveryJobs[id] = job
        defer { recoveryJobs[id] = nil }
        _ = try await Task.detached {
            try Runtime.call(["continue-turn", id], input: input, control: job)
        }.value
    }

    private func recover(_ item: Instance) async {
        let id = item.id
        var reserved: Instance?
        var exchanged = false
        var reopen = false
        var completed = 0
        var result = "未发现因额度中断的新轮次"
        var failure = false
        defer {
            jobs[id] = nil
            if let reserved { jobs[reserved.id] = nil }
            recoveryTasks[id] = nil
            nextRecovery[id] = Date().addingTimeInterval(exchanged || failure ? 180 : 60)
            if Task.isCancelled { result = "已停用，请在原会话确认已发送的任务" }
            if exchanged { result = "已切换账号，已完成 \(completed) 条。\(result)" }
            recoveryStatus[id] = result
            if exchanged || failure || Task.isCancelled {
                record(Activity(name: item.name, title: "自动换号续跑", message: result, failed: failure))
            }
            if reopen { launchDesktop(item) }
            else if exchanged { run() }
        }
        do {
            guard let plan = try RecoveryPlan.load(id) else { return }
            guard let currentID = item.accountId, plan.backups.contains(currentID) else {
                result = "请重新选择备用账号并确认续跑设置"
                return
            }
            let selections = plan.targets.map(\.selection)
            let rows = try await RecoveryTarget.inspect(id, selections)
            let pending = plan.pending(rows)
            guard !pending.isEmpty else {
                if rows.count != selections.count { result = "跳过进行中、已归档或无法核实的会话" }
                return
            }
            let original = try await readForRecovery(id)
            guard plan.depleted(original) else {
                result = plan.permits(original) ? "当前额度未到阈值或尚未确认" : "登录已改变，请重新配置"
                return
            }
            let snapshot = try await Task.detached { try Runtime.read() }.value
            guard let current = snapshot.instances.first(where: { $0.id == id }), current.pid == nil || plan.quitDesktop else {
                result = "等待退出桌面版和 Skydive"
                return
            }
            let (backup, chosen) = try await candidate(plan, excluding: original)
            jobs[backup.id] = "保留备用登录"
            reserved = backup
            for seconds in (1...8).reversed() {
                let message = "\(seconds) 秒后切换到「\(backup.name)」，可停用取消"
                recoveryStatus[id] = message
                jobs[id] = message
                try await Task.sleep(for: .seconds(1))
            }
            jobs[id] = "核对登录与会话"
            let verified = try await RecoveryTarget.inspect(id, selections, beforeQuit: current.pid != nil)
            let ready = plan.pending(verified).filter { row in pending.contains { $0.turn == row.turn } }
            guard !ready.isEmpty else { return }
            let first = try await readForRecovery(id)
            let second = try await readForRecovery(backup.id)
            guard first.loginKey == original.loginKey, second.loginKey == chosen.loginKey,
                  plan.depleted(first), plan.score(second, excluding: first) != nil,
                  let a = first.binding, let b = second.binding else {
                throw LaunchError(message: "登录或额度已变更，未切换。")
            }
            let input = try JSONSerialization.data(withJSONObject: ["first": a, "second": b, "account": backup.id, "automatic": true] as [String: Any])
            if let pid = current.pid {
                let latest = try await Task.detached { try Runtime.read() }.value
                try await quitForRecovery(id, pid: pid, snapshot: latest)
                reopen = true
            }
            let fresh = try await RecoveryTarget.inspect(id, selections)
            let final = plan.pending(fresh).filter { row in ready.contains { $0.turn == row.turn } }
            guard !final.isEmpty else { return }
            try Task.checkCancellation()
            _ = try await Task.detached {
                try Runtime.call(["bind", id], input: input)
            }.value
            exchanged = true
            accounts[id] = nil
            accounts[backup.id] = nil
            accounts[currentID] = nil
            state = try await Task.detached { try Runtime.read() }.value
            guard state?.instances.first(where: { $0.id == id })?.accountId == backup.id else {
                throw LaunchError(message: "绑定关系已变化，请重新检查账号。")
            }
            for target in final {
                jobs[id] = "正在续跑 \(completed + 1)/\(final.count)"
                recoveryStatus[id] = jobs[id]
                let active = try await readForRecovery(id)
                guard active.identity == second.identity, active.loginKey == second.loginKey,
                      plan.score(active, excluding: first) != nil else {
                    throw LaunchError(message: "新登录或额度未通过核验，已停止。")
                }
                try await send(target, id: id, plan: plan, info: active)
                completed += 1
            }
            result = "请在原会话查看结果。"
        } catch {
            failure = !Task.isCancelled
            result = error.localizedDescription
        }
    }
}
