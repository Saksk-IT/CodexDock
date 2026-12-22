import Foundation

struct RecoveryBatch: Identifiable, Codable {
    enum Phase: String, Codable {
        case queued = "排队", checking = "核验中", sent = "待确认", accepted = "已接收"
        case running = "执行中", waiting = "等待交互", done = "本轮完成", uncertain = "待核对", cancelled = "已取消"
        case failed = "本轮失败", interrupted = "本轮中断"
    }
    struct Step: Codable {
        let phase: Phase
        let date: Date
    }
    struct Entry: Identifiable, Codable {
        let target: RecoveryTarget
        var phase: Phase = .queued
        var detail = ""
        var started: Date?
        var steps: [Step]?
        var progressed, attempted: Bool?
        var label: String { progressed == true ? "已有新进展" : phase.rawValue }
        var id: String { target.id }

        mutating func transition(to next: Phase, now: Date = Date()) {
            guard next != phase else { return }
            if next == .checking { started = now }
            if [.sent, .accepted, .running, .waiting, .done, .failed, .interrupted].contains(next) {
                attempted = true
            }
            phase = next
            steps = Array(((steps ?? []) + [Step(phase: next, date: now)]).suffix(24))
        }
    }

    var id = UUID()
    var started = Date()
    let previous: String
    var incoming: String
    var entries: [Entry]
    var result: String?
    var switched = false
    var testSwitch: Bool?
    // Nil on legacy history. Only batches with explicit intent can cross a restart.
    var intent: RecoveryIntent?
    var abandoned: Bool?
    var blockedBy: String?

    var completed: Int { Int(totals.done) }
    var summary: String {
        let counts = Dictionary(grouping: entries.filter { $0.progressed != true }, by: \.phase)
        let progressed = entries.filter { $0.progressed == true }.count
        let phases: [Phase] = [.queued, .checking, .sent, .accepted, .running, .waiting, .done, .failed, .interrupted, .uncertain, .cancelled]
        var parts = phases.compactMap { phase in
            counts[phase].map { "\(phase.rawValue) \($0.count)" }
        }
        if progressed > 0 { parts.append("已有新进展 \(progressed)") }
        return parts.joined(separator: " · ")
    }
    mutating func close(_ message: String, interrupted: Bool = false) {
        for i in entries.indices {
            let next = entries[i].phase.onClose(interruptedAfterSwitch: interrupted && switched)
            entries[i].transition(to: next)
        }
        result = message
    }

    static func key(_ id: String) -> String { "recovery.log." + id }
    static func cancelledKey(_ id: String) -> String { "recovery.cancelled." + id }
    static func read(_ id: String) throws -> [Self] {
        let key = key(id)
        var log = try RecoveryVault.load([Self].self, for: key) ?? []
        for i in log.indices where log[i].result == nil {
            if log[i].intent != nil {
                for j in log[i].entries.indices where log[i].entries[j].phase.active {
                    let entry = log[i].entries[j]
                    // A fresh inspection checks the helper's durable claim.
                    let inspectAgain = entry.phase == .checking && entry.attempted != true
                    log[i].entries[j].transition(to: inspectAgain ? .queued : .uncertain)
                }
                log[i].result = "上次检查中断，将核对未派发的原轮次。"
            } else {
                log[i].close("上次工作台已退出，请先在原会话核对进度。", interrupted: true)
            }
        }
        return log
    }
    static func write(_ log: [Self], for id: String) throws {
        let key = key(id)
        try RecoveryVault.save(log, for: key)
    }

    // Older helpers reported a pre-claim fingerprint mismatch as uncertain.
    // Only reopen that exact history for inspection. The persisted claim and
    // stop receipt still have to be checked by the helper before dispatch.
    mutating func reopenInspectionOnly() -> Bool {
        guard switched, intent?.automaticBinding == true, abandoned != true,
              blockedBy == "dispatch_unconfirmed",
              entries.contains(where: { $0.phase == .uncertain }),
              entries.allSatisfy({ entry in
                  guard entry.attempted != true, entry.progressed != true, !entry.target.sent else { return false }
                  if entry.phase == .queued { return true }
                  return entry.phase == .uncertain && entry.target.state == "running" && entry.target.desktop == true &&
                      entry.target.desktopContext?.isEmpty == false && entry.target.policyContext?.isEmpty == false &&
                      entry.steps?.map(\.phase) == [.checking, .uncertain] &&
                      entry.detail == "原会话或项目已变化，请在原桌面核对"
              }) else { return false }
        for i in entries.indices where entries[i].phase == .uncertain {
            entries[i].transition(to: .queued)
            entries[i].detail = ""
        }
        result = nil
        blockedBy = nil
        return true
    }
}

@MainActor
extension Workspace {
    func loadRecoveryLog(_ id: String) throws {
        if recoveryLog[id] == nil {
            let restored = try RecoveryBatch.read(id)
            let cancelled = try RecoveryVault.load(Set<String>.self, for: RecoveryBatch.cancelledKey(id)) ?? []
            cancelledTurns[id, default: []].formUnion(cancelled)
            recoveryLog[id] = restored
            for batch in restored where batch.abandoned == true {
                cancelledTurns[id, default: []].formUnion(batch.entries.map(\.target.turn))
            }
        }
    }

    func updateBatch(_ id: String, _ edit: (inout RecoveryBatch) -> Void) {
        guard var log = recoveryLog[id], !log.isEmpty else { return }
        let switched = log[0].switched
        edit(&log[0])
        recoveryLog[id] = log
        if log[0].result != nil || switched != log[0].switched {
            pendingLogWrites.removeValue(forKey: id)?.cancel()
            saveRecoveryLog(id)
        } else if pendingLogWrites[id] == nil {
            // Coalesce simultaneous events. The helper claims each turn on
            // disk before launch, independently of this display history.
            pendingLogWrites[id] = Task { [weak self] in
                do { try await Task.sleep(for: .seconds(2)) } catch { return }
                self?.pendingLogWrites[id] = nil
                self?.saveRecoveryLog(id)
            }
        }
    }

    private func saveRecoveryLog(_ id: String) {
        guard let log = recoveryLog[id] else { return }
        do { try RecoveryBatch.write(log, for: id) }
        catch { self.error = "无法保存恢复日志，请在退出前核对本批结果。" }
    }

    func progress(_ id: String, thread: String, phase: RecoveryBatch.Phase, detail: String = "") {
        guard let batch = recoveryLog[id]?.first, batch.result == nil,
              let index = batch.entries.firstIndex(where: { $0.id == thread }),
              batch.entries[index].phase.active || batch.entries[index].phase == .queued else { return }
        updateBatch(id) { batch in
            batch.entries[index].transition(to: phase)
            batch.entries[index].detail = detail
        }
        if let current = recoveryLog[id]?.first {
            if phase == .sent { Journal.shared.trace(current, .sending) }
            if phase == .accepted { Journal.shared.trace(current, .accepted) }
        }
        showRecoveryProgress(id)
    }

    func showRecoveryProgress(_ id: String) {
        guard let batch = recoveryLog[id]?.first, batch.switched, batch.result == nil,
              batch.entries.contains(where: { $0.started != nil }) else { return }
        let elapsed = Int(max(0, -batch.started.timeIntervalSinceNow))
        let message = "\(batch.summary) · \(elapsed / 60) 分 \(elapsed % 60) 秒"
        jobs[id] = message
        recoveryStatus[id] = message
    }

    private func send(_ row: RecoveryTarget, id: String, plan: RecoveryPlan, info: Account, desktop: RecoveryDesktop) async throws -> RecoveryBatch.Phase {
        try Task.checkCancellation()
        var fields = row.verification
        if row.state == "running" {
            guard let batch = recoveryLog[id]?.first, batch.switched, batch.intent != nil,
                  batch.entries.contains(where: { $0.phase == .checking && $0.target.state == "running" && $0.target.matches(row) }) else {
                throw LaunchError(message: "本次切号记录已变化，未续跑。")
            }
            fields["switchID"] = batch.id.uuidString
        }
        for (key, value) in info.identity { fields[key] = value }
        desktop.pin(&fields)
        fields["loginKey"] = info.loginKey
        fields["binding"] = info.binding
        fields["short"] = plan.short
        fields["week"] = plan.week
        fields["prompt"] = plan.prompt
        fields["reveal"] = plan.options.mode == .single
        fields["progress"] = true
        let input = try JSONSerialization.data(withJSONObject: fields)
        let job = JobControl()
        recoveryJobs[id, default: [:]][row.id] = job
        defer { recoveryJobs[id]?[row.id] = nil }
        let data = try await Task.detached { [weak self] in
            try Runtime.call(["continue-turn", id], input: input, control: job, progress: { event in
                let stages: [String: RecoveryBatch.Phase] = [
                    "sent": .sent, "accepted": .accepted, "running": .running, "waiting": .waiting
                ]
                if let phase = stages[event] {
                    Task { @MainActor [weak self] in
                        guard let self, self.recoveryJobs[id]?[row.id] === job else { return }
                        self.progress(id, thread: row.id, phase: phase)
                    }
                }
            })
        }.value
        struct Result: Decodable { let id: String; let completed: Bool; let state: String? }
        let result = try JSONDecoder().decode(Result.self, from: data)
        guard result.id == row.id else { throw LaunchError(message: "请在原会话核对进度。") }
        if result.completed { return .done }
        if result.state == "failed" { return .failed }
        if result.state == "interrupted" { return .interrupted }
        throw LaunchError(message: "原桌面未确认本轮结果，请核对原会话。")
    }

    func dispatch(_ rows: [RecoveryTarget], id: String, plan: RecoveryPlan, account: Account, desktop: RecoveryDesktop) async throws {
        let batchID = recoveryLog[id]?.first?.id
        defer { if let batchID { pausedDispatch.remove(batchID) } }
        var queue = RecoveryQueue(rows, plan: plan)
        var paused = false
        var deferred: LaunchError?
        await withTaskGroup(of: (String, LaunchError?).self) { group in
            while !Task.isCancelled {
                // A user pause only gates future sends. Never clear a hold due
                // to a deferred check or a missing receipt on user resume.
                while !paused, !Task.isCancelled, queue.hasPending, queue.idle, let batchID, pausedDispatch.contains(batchID) {
                    try? await Task.sleep(for: .milliseconds(200))
                }
                let held = batchID.map(pausedDispatch.contains) == true
                while !paused, !held, !Task.isCancelled, let target = queue.take() {
                    progress(id, thread: target.id, phase: .checking)
                    group.addTask { @MainActor in
                        do {
                            let phase = try await self.send(target, id: id, plan: plan, info: account, desktop: desktop)
                            self.progress(id, thread: target.id, phase: phase)
                        } catch let error as LaunchError where
                            ["dispatch_deferred", "turn_changed", "policy_changed"].contains(error.reason) &&
                            self.recoveryLog[id]?.first?.entries.first(where: { $0.id == target.id })?.phase == .checking {
                            self.progress(id, thread: target.id, phase: .queued, detail: error.localizedDescription)
                            return (target.id, error)
                        } catch {
                            self.progress(id, thread: target.id, phase: .uncertain, detail: error.localizedDescription)
                        }
                        return (target.id, nil)
                    }
                }
                guard let (finished, delay) = await group.next() else { break }
                if let delay { paused = true; deferred = delay }
                // A missing receipt must not free a concurrency slot for a
                // second send. Keep observing the other acknowledged turns.
                if recoveryLog[id]?.first?.entries.contains(where: { $0.phase == .uncertain }) == true { paused = true }
                queue.finish(finished)
            }
        }
        if let deferred, recoveryLog[id]?.first?.unconfirmed == false { throw deferred }
    }
}
