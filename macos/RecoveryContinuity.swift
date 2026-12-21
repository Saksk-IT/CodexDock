import Foundation
import CryptoKit
import CodexDockCore

struct RecoveryBridge: Decodable {
    let helperVersion: String
    let protocolVersion, adapterRevision: Int
    let helperStarted: UInt64
}

// Stored only in the private batch file. Never export identities, the prompt,
// paths or local turn stamps. A saved batch grants no access to a new login.
struct RecoveryIntent: Codable {
    let instance, home, bundle, originalLogin, originalIdentity, rule: String
    let project: String?
    let launched: UInt64
    var expectedLogin: String?
    var expectedIdentity: String?
    var automaticBinding = false

    static func digest(_ value: Any) throws -> String {
        let bytes = try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])
        return SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
    }

    static func policy(_ plan: RecoveryPlan, id: String) throws -> String {
        let policy = plan.options
        // Set iteration has no stable order across launches.
        var fields: [Any] = [RecoveryPlan.scope(id), policy.mode.rawValue, policy.parallel,
                           policy.serialDirectory, policy.automaticPool, policy.discover,
                           policy.excluded.sorted(), plan.logins.sorted(), plan.backups.sorted(),
                           plan.targets.map { [$0.id, $0.cwd, $0.project] },
                           plan.short, plan.week, plan.prompt, plan.quitDesktop]
        // Preserve the hash of every existing quota-only rule.
        if policy.switchWhileRunning == true { fields.append("switchWhileRunning") }
        return try digest(fields)
    }

    init(_ item: Instance, bundle: String, plan: RecoveryPlan, account: Account, desktop: RecoveryDesktop) throws {
        guard let login = account.loginKey else { throw LaunchError(message: "无法确认原账号") }
        instance = item.id
        home = item.home
        project = item.project
        originalLogin = login
        originalIdentity = try Self.digest(account.identity)
        self.bundle = bundle
        launched = desktop.started
        rule = try Self.policy(plan, id: item.id)
    }

    func matches(_ item: Instance, bundle: String, plan: RecoveryPlan) throws -> Bool {
        let actual = try Self.policy(plan, id: item.id)
        return instance == item.id && home == item.home && project == item.project &&
               self.bundle == bundle && rule == actual && launched > 0
    }
}

extension RecoveryBatch {
    var pending: [RecoveryTarget] { entries.filter { $0.phase == .queued }.map(\.target) }
    var activeSwitch: Bool { entries.contains { $0.target.state == "running" } }
    var unconfirmed: Bool { entries.contains { $0.phase.active || $0.phase == .uncertain } }

    // A test that stopped before dispatch may wait in history while a
    // newer quota failure is handled. Never set aside an ambiguous send.
    var canParkTest: Bool {
        cd_can_park_test(CDQueueHead(
            test: testSwitch == true, switched: switched, has_intent: intent != nil, abandoned: abandoned == true,
            all_queued: !entries.isEmpty && entries.allSatisfy { $0.phase == .queued },
            delivery_possible: blockedBy == "dispatch_unconfirmed" || entries.contains {
                $0.target.sent || $0.attempted == true || $0.progressed == true
            }))
    }

    func next(_ item: Instance, bundle: String, plan: RecoveryPlan, info: Account, confirmed: Bool) throws -> CDNext {
        guard let intent, let login = info.loginKey, let current = item.accountId else { return CDHaltRecovery }
        let same = current == previous
        let scope = try intent.matches(item, bundle: bundle, plan: plan)
        let identity = try RecoveryIntent.digest(info.identity)
        let eligible = info.limits.flatMap { SharedCore.score($0, rule: plan.thresholds,
                                                              now: Date().timeIntervalSince1970) } != nil
        let expected = intent.automaticBinding && incoming == current &&
            intent.expectedLogin == login && intent.expectedIdentity == identity
        return cd_handoff(CDHandoff(
            authorized: scope && abandoned != true && plan.permits(info) &&
                (same == (intent.originalLogin == login)) && (!same || intent.originalIdentity == identity) &&
                (plan.options.automaticPool || plan.backups.contains(current)),
            pending: !pending.isEmpty, uncertain: unconfirmed, original: same,
            switched: switched, expected: expected,
            confirmed: confirmed, compatible: info.bridgeCompatible == true &&
                (!activeSwitch || info.activeQuitCompatible == true), sufficient: eligible))
    }

    // Recheck only the original pending set. Never add other threads seen
    // after relaunch, even if discovery is enabled in the current rule.
    mutating func reconcile(_ rows: [RecoveryTarget], plan: RecoveryPlan, skipping: Set<String>) throws {
        let selected = plan.pending(rows, skipping: skipping)
        for i in entries.indices where entries[i].phase == .queued {
            let target = entries[i].target
            guard let row = rows.first(where: { $0.id == target.id }) else {
                throw LaunchError(message: "[turn_changed] 无法核对原会话和项目，已保留任务。")
            }
            let context = row.desktop == true && row.cwd == target.cwd && row.project == target.project &&
                row.desktopContext != nil && row.desktopContext == target.desktopContext
            let active = target.state == "running"
            let policy = row.policyContext != nil && row.policyContext == target.policyContext
            let decision: CDRecheckResult
            if active {
                let facts = CDStoppedTurn(same_turn: row.turn == target.turn, same_context: context,
                    permitted: policy && !skipping.contains(row.turn) && !plan.options.excludes(row),
                    claimed: row.sent, verified: row.switchInterrupted == true, unrelated: row.switchInterrupted == false)
                var state = row.state
                decision = state.withUTF8 { cd_recheck_stopped_turn(facts, $0.baseAddress, UInt($0.count)) }
            } else {
                let eligible = policy && selected.contains(where: { $0.id == target.id })
                decision = cd_recheck_turn(row.turn == target.turn, context, eligible, row.sent && row.turn == target.turn)
            }
            switch decision {
            case CDTurnReady: break
            case CDProgressed:
                entries[i].progressed = true
                entries[i].transition(to: .cancelled)
                entries[i].detail = active ? "任务已变化或不属于本次中断，未发送。" : "原会话已有新进展，未重复发送。"
            case CDAlreadyClaimed:
                entries[i].attempted = true
                entries[i].transition(to: .uncertain)
                entries[i].detail = "已尝试发送，请在原会话核对。"
            default:
                throw LaunchError(message: "[turn_changed] 项目、权限或原轮次状态变化，请核对原会话。")
            }
        }
    }
}

@MainActor
extension Workspace {
    // Never pick up a parked test as an ordinary quota failure. Only the
    // head is allowed to participate in a confirmed handoff.
    func excludedRecoveryTurns(_ id: String) -> Set<String> {
        var excluded = cancelledTurns[id] ?? []
        for batch in (recoveryLog[id] ?? []).dropFirst() where batch.canParkTest {
            excluded.formUnion(batch.entries.map(\.target.turn))
        }
        return excluded
    }

    // A durable checkpoint must precede each new side effect. Display
    // progress may be coalesced, but checkpoints must never be coalesced.
    func checkpoint(_ id: String, _ batch: RecoveryBatch) throws {
        pendingLogWrites.removeValue(forKey: id)?.cancel()
        var history = (recoveryLog[id] ?? []).filter { $0.id != batch.id }
        if batch.testSwitch != true, history.first?.canParkTest == true {
            // The queue and its previous head must move in a single private write.
            history[0].intent?.automaticBinding = false
            history[0].blockedBy = "confirmation_required"
            history[0].result = "已优先保留新发生的额度中断。此测试暂停，未自动发送。"
        }
        // Rotate completed history, never an unsent test awaiting review.
        while history.count > 7, let i = history.lastIndex(where: { !$0.canParkTest }) {
            history.remove(at: i)
        }
        let log = [batch] + history
        do { try RecoveryBatch.write(log, for: id) }
        catch { throw LaunchError(message: "[storage_failed] 无法保存恢复进度，已停止自动操作。") }
        recoveryLog[id] = log
    }

    func restorePausedTest(_ id: String, batch: UUID) {
        guard !busy, recoveryTasks[id] == nil, let log = recoveryLog[id], log.first?.intent == nil,
              let saved = log.dropFirst().first(where: { $0.id == batch && $0.canParkTest }),
              saved.intent?.automaticBinding == false else { return }
        do {
            try checkpoint(id, saved)
            recoveryStatus[id] = "测试已放回队列。请核对原会话，再确认是否继续。"
        } catch { self.error = error.localizedDescription }
    }

    func discardRecovery(_ id: String, batch: UUID) {
        guard var first = recoveryLog[id]?.first, first.id == batch, first.intent != nil else { return }
        first.intent = nil
        first.abandoned = true
        first.blockedBy = nil
        first.close("已放弃未发送的队列。已接收的任务仍由原桌面执行。")
        cancelledTurns[id, default: []].formUnion(first.entries.map(\.target.turn))
        do {
            try checkpoint(id, first)
            // Retain only opaque turn stamps beyond the eight visible batches.
            try RecoveryVault.save(cancelledTurns[id, default: []], for: RecoveryBatch.cancelledKey(id))
            Journal.shared.trace(first, .abandoned)
            recoveryStatus[id] = first.result
            pausedDesktop[id] = nil
            nextRecovery[id] = .distantPast
        } catch { self.error = error.localizedDescription }
    }

    func recoveryDelay(_ item: Instance, reason: String) {
        let id = item.id
        recoveryDelays.removeValue(forKey: id)?.cancel()
        let failures = recoveryFailures[id, default: 0]
        var code = reason
        let canPark = recoveryLog[id]?.first?.canParkTest == true
        let seconds = code.withUTF8 { cd_discovery_delay($0.baseAddress, UInt($0.count), failures, canPark) }
        recoveryFailures[id] = seconds <= 30 && seconds > 0 ? min(failures + 1, 3) : 0
        pausedDesktop[id] = seconds == 0 ? try? RecoveryDesktop(item) : nil
        nextRecovery[id] = Date().addingTimeInterval(TimeInterval(seconds))
        guard seconds > 0 && seconds < 30 else { return }
        recoveryDelays[id] = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
            self?.recoveryDelays[id] = nil
            self?.scheduleRecovery()
        }
    }

    func noteManualSwitch(_ item: Instance) {
        let id = item.id
        pausedDesktop[id] = nil
        nextRecovery[id] = .distantPast
        do {
            try loadRecoveryLog(id)
            guard var batch = recoveryLog[id]?.first, batch.intent != nil, !batch.pending.isEmpty else { return }
            batch.intent?.automaticBinding = false
            batch.switched = true
            batch.blockedBy = "confirmation_required"
            batch.result = "账号已切换，保留了 \(batch.pending.count) 条未发送的任务。请在会话恢复中核验。"
            try checkpoint(id, batch)
            Journal.shared.trace(batch, .manual, reason: batch.blockedBy)
            recoveryStatus[id] = batch.result
        } catch { self.error = "已换号，请在原会话核对未完成的任务。" }
    }
}
