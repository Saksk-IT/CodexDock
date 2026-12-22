import SwiftUI
import CodexDockCore
import UserNotifications

enum RecoveryTrigger {
    case rule
    #if RECOVERY_TEST
    case test
    #endif

    var isTest: Bool {
        #if RECOVERY_TEST
        return self == .test
        #else
        return false
        #endif
    }

    func triggered(_ plan: RecoveryPlan, by info: Account) -> Bool {
        if isTest {
            return plan.permits(info) && (info.limits?.short != nil || info.limits?.week != nil)
        }
        return plan.depleted(info)
    }
}

@MainActor
extension Workspace {
    #if RECOVERY_TEST
    func testRecovery(_ displayed: Instance) {
        let id = displayed.id
        guard !busy, let item = active.first(where: { $0.id == id }), !occupied(item),
              item.pid != nil, item.pid == displayed.pid, item.started == displayed.started,
              item.accountId == displayed.accountId, item.binding == displayed.binding,
              let rule = try? RecoveryPlan.load(id), rule.options.mode.sends else {
            recoveryStatus[id] = "桌面、账号或规则已变化，未测试。请核对实例设置。"
            return
        }
        scheduleRecovery(id, trigger: .test)
    }
    #endif

    func deferActiveSwitch(_ item: Instance) {
        guard activeCountdown.contains(item.id), let desktop = try? RecoveryDesktop(item) else { return }
        waitForIdle[item.id] = desktop
        recoveryTasks[item.id]?.cancel()
    }

    func cancelRecovery(_ id: String) {
        guard let task = recoveryTasks[id] else { return }
        if let batch = recoveryLog[id]?.first, batch.intent != nil {
            discardRecovery(id, batch: batch.id)
        }
        task.cancel()
        recoveryJobs[id]?.values.forEach { $0.cancel() }
        recoveryStatus[id] = "正在停止派发，已接收的任务由原桌面继续执行"
    }

    func disableRecovery(_ id: String, inherit: Bool = false) {
        do { try RecoveryPlan.remove(id, disable: !inherit) }
        catch { self.error = error.localizedDescription; return }
        recoveryChanged(id)
    }

    func recoveryChanged(_ scope: String) {
        recoveryRevision += 1
        for item in state?.instances ?? [] where item.id == scope || (scope == RecoveryPlan.global && !RecoveryPlan.override(item.id)) {
            cancelRecovery(item.id)
            // Re-enabling the same rule must not revive a disabled queue.
            do {
                try loadRecoveryLog(item.id)
                if let prior = recoveryLog[item.id]?.first, let intent = prior.intent {
                    let next = try RecoveryPlan.load(item.id)
                    if try next.map({ try RecoveryIntent.policy($0, id: item.id) }) != intent.rule {
                        discardRecovery(item.id, batch: prior.id)
                    }
                }
            } catch { self.error = error.localizedDescription }
            pausedDesktop[item.id] = nil
            waitForIdle[item.id] = nil
            recoveryDelays.removeValue(forKey: item.id)?.cancel()
            recoveryNotified.remove(item.id)
            nextRecovery[item.id] = .distantPast
            recoveryStatus[item.id] = RecoveryPlan.enabled(item.id) ? "已启用，等待检查" : "已关闭"
        }
    }

    func confirmRecovery(_ displayed: Instance, batch: UUID) {
        guard let current = active.first(where: { $0.id == displayed.id }),
              current.accountId == displayed.accountId, current.binding == displayed.binding,
              current.pid == displayed.pid, current.started == displayed.started else {
            recoveryStatus[displayed.id] = "桌面或账号已变化，请重新核对后确认。"
            return
        }
        scheduleRecovery(displayed.id, confirming: batch)
    }

    func scheduleRecovery(_ requested: String? = nil, confirming: UUID? = nil, trigger: RecoveryTrigger = .rule) {
        guard !awaitingPermissions, !busy else { return }
        guard !trigger.isTest || (requested != nil && confirming == nil) else { return }
        for item in active where requested == nil || requested == item.id {
            let id = item.id
            guard RecoveryPlan.enabled(id), recoveryTasks[id] == nil,
                  requested != nil || (Date() >= nextRecovery[id, default: .distantPast] &&
                    (pausedDesktop[id] == nil || pausedDesktop[id] != (try? RecoveryDesktop(item)))) else { continue }
            guard availableForRecovery(item) else {
                recoveryStatus[id] = "请检查登录、实例状态或等待其他任务结束"
                continue
            }
            if requested != nil { pausedDesktop[id] = nil }
            recoveryDelays.removeValue(forKey: id)?.cancel()
            jobs[id] = "检查自动恢复"
            recoveryTasks[id] = Task { await self.recover(item, confirming: confirming, trigger: trigger) }
        }
    }

    private func availableForRecovery(_ item: Instance) -> Bool {
        SharedCore.recoveryAvailable(item, relatedFlag: related(item)?.options.flagged == true,
                                     busy: occupied(item) || loginWindows[item.id] != nil)
    }

    private func readForRecovery(_ id: String, desktop: RecoveryDesktop? = nil) async throws -> Account {
        try Task.checkCancellation()
        var info = try await Task.detached {
            if let desktop {
                let input = try JSONEncoder().encode(desktop)
                return try JSONDecoder().decode(Account.self, from: Runtime.call(["native-account", id], input: input))
            }
            // Notifications and spare accounts have no desktop attached.
            return try JSONDecoder().decode(Account.self, from: Runtime.call(["account", id]))
        }.value
        try Task.checkCancellation()
        // Desktop checks omit both usage sources. Only carry a trial forward
        // for the same verified user and workspace while still eligible.
        if desktop != nil, let key = info.loginKey, let cached = accounts[id], cached.loginKey == key {
            info.daily = cached.daily
            if info.skydive != nil, info.identity == cached.identity, let quota = cached.skydive {
                info.skydive = quota
            }
        }
        if let item = records.first(where: { $0.id == id }) { setInfo(info, for: item) }
        // A periodic desktop check must not postpone the next full refresh.
        if desktop == nil { refresh.finish(id, failed: info.limits == nil) }
        return info
    }

    // Save only quota failures already verified by the original desktop.
    // After a restart its discovery window begins at a different timestamp.
    private func snapshotQuota(_ item: Instance, bundle: String, plan: RecoveryPlan, desktop: RecoveryDesktop,
                               account: Account, prior: RecoveryBatch?) async throws -> RecoveryBatch? {
        let id = item.id
        guard let current = item.accountId, account.binding == item.binding, plan.permits(account),
              plan.options.automaticPool || plan.backups.contains(current),
              prior == nil || prior?.canParkTest == true else { return nil }
        let rows = try await RecoveryTarget.inspect(id, plan.targets.map(\.selection), desktop: desktop,
                                                    since: plan.options.discover ? desktop.started : nil)
        let eligible = rows.filter { row in
            guard row.state == "quota", row.sent == false, row.desktop == true,
                  row.desktopContext != nil, row.policyContext != nil else { return false }
            guard let prior else { return true }
            return (row.ended ?? 0) > prior.started.timeIntervalSince1970 &&
                !prior.entries.contains(where: { $0.target.turn == row.turn })
        }
        let targets = plan.pending(eligible, skipping: excludedRecoveryTurns(id))
        guard !targets.isEmpty else { return nil }
        var saved = RecoveryBatch(previous: current, incoming: "", entries: targets.map { .init(target: $0) })
        saved.intent = try RecoveryIntent(item, bundle: bundle, plan: plan, account: account, desktop: desktop)
        saved.result = "已记录原桌面额度中断，等待重新核验。"
        try Task.checkCancellation()
        guard let rule = try RecoveryPlan.load(id),
              try saved.intent?.matches(item, bundle: bundle, plan: rule) == true,
              recoveryLog[id]?.first.flatMap({ $0.intent == nil ? nil : $0.id }) == prior?.id else { return nil }
        try checkpoint(id, saved)
        Journal.shared.trace(saved, .prepared, account: account,
                             reason: targets.contains { $0.quotaSystemError == true } ? "quota_error_verified" : nil)
        return saved
    }

    // A manual restart remains available when the old connection cannot
    // be inspected. Never manufacture an interrupted turn or send here.
    func recordQuotaBeforeClose(_ item: Instance, bundle: String) async {
        let id = item.id
        guard !awaitingPermissions, recoveryTasks[id] == nil, item.pid != nil,
              item.binding != nil, !item.options.archived, !item.options.flagged,
              let plan = try? RecoveryPlan.load(id), plan.options.mode.sends, plan.quitDesktop else { return }
        do {
            try loadRecoveryLog(id)
            let prior = recoveryLog[id]?.first.flatMap { $0.intent == nil ? nil : $0 }
            guard prior == nil || prior?.canParkTest == true else { return }
            let desktop = try RecoveryDesktop(item)
            let account = try await readForRecovery(id, desktop: desktop)
            if try await snapshotQuota(item, bundle: bundle, plan: plan, desktop: desktop,
                                       account: account, prior: prior) != nil {
                pausedDesktop[id] = nil
                nextRecovery[id] = .distantPast
                recoveryStatus[id] = "已保存本次额度中断，重开后将核验原轮次。"
            }
        } catch {
            recoveryStatus[id] = "退出前无法核验额度中断，请检查原会话。"
            Journal.shared.add("recovery", "warning", error: error.localizedDescription, profile: id)
        }
    }

    private func candidate(_ plan: RecoveryPlan, item: Instance, excluding info: Account) async throws -> (Instance, Account) {
        // Use the same ranking as the manual picker. Verify every prospective
        // winner live, including accounts with no cached quota.
        let ordered = choices(for: item, rule: plan.thresholds, now: Date())
        for choice in ordered {
            let other = choice.item
            guard (plan.options.automaticPool || plan.backups.contains(other.id)),
                  other.pid == nil, other.binding != nil, availableForRecovery(other) else { continue }
            try Task.checkCancellation()
            jobs[other.id] = "检查备用账号"
            defer { jobs[other.id] = nil }
            guard let checked = try? await readForRecovery(other.id),
                  plan.score(checked, excluding: info) != nil else { continue }
            return (other, checked)
        }
        try Task.checkCancellation()
        throw LaunchError(message: "[no_spare] 暂无身份匹配、空闲且额度充足的备用账号。")
    }

    private func remind(_ item: Instance, info: Account) {
        guard recoveryNotified.insert(item.id).inserted else { return }
        let text = "5 小时剩余 \(percent(info.limits?.short))，本周剩余 \(percent(info.limits?.week))。请手动切换账号。"
        notice = "\(item.name) · " + text
        record(Activity(name: item.name, title: "额度提醒", message: text))
        let content = UNMutableNotificationContent()
        content.title = "CodexDock 恢复提醒"
        content.body = text
        let note = UNNotificationRequest(identifier: "recovery." + item.id, content: content, trigger: nil)
        Task { try? await UNUserNotificationCenter.current().add(note) }
    }

    private func recoveryDesktop(_ item: Instance, account: String, bundle: String?, allowLaunch: Bool = true) async throws -> RecoveryDesktop {
        let id = item.id
        let snapshot = try await Task.detached { try Runtime.read() }.value
        guard let bundle, snapshot.desktop == bundle,
              let target = snapshot.instances.first(where: { $0.id == id }), target.home == item.home,
              target.accountId == account, target.project == item.project, let stamp = target.binding,
              snapshot.library.contains(where: { $0.id == account && $0.ownerId == id }) else {
            throw LaunchError(message: "原实例、客户端或账号已变化，未自动打开。")
        }
        if target.pid == nil {
            guard allowLaunch else { throw LaunchError(message: "[desktop_not_ready] 请先启动原桌面实例。") }
            let proof = try JSONSerialization.data(withJSONObject: [
                "account": account, "second": stamp, "automatic": true
            ] as [String: Any])
            try await launchClient(id, binding: proof)
        }
        let fresh = try await Task.detached { try Runtime.read() }.value
        state = fresh
        guard fresh.desktop == bundle, let opened = fresh.instances.first(where: { $0.id == id }),
              opened.home == item.home, opened.project == item.project, opened.accountId == account,
              fresh.library.contains(where: { $0.id == account && $0.ownerId == id }), let pid = opened.pid else {
            throw LaunchError(message: "未能确认桌面启动，请检查原实例。")
        }
        for _ in 0..<10 where !InstanceWindow.visible(pid) {
            try await Task.sleep(for: .milliseconds(200))
        }
        if !InstanceWindow.visible(pid), let start = opened.started {
            let app = try DesktopClients.resolve(.init(pid: pid, started: start), bundle: bundle, companion: false)
            do { try await InstanceWindow.locate(app) }
            catch { if !InstanceWindow.visible(pid) { throw error } }
        }
        guard InstanceWindow.visible(pid) else { throw LaunchError(message: "未能确认原桌面窗口已显示，请手动定位。") }
        return try RecoveryDesktop(opened)
    }

    private func waitForService(_ id: String, _ desktop: RecoveryDesktop) async throws {
        try Task.checkCancellation()
        _ = try await Task.detached {
            try Runtime.call(["native-ready", id], input: JSONEncoder().encode(desktop))
        }.value
        try Task.checkCancellation()
    }

    private func recover(_ item: Instance, confirming: UUID?, trigger: RecoveryTrigger) async {
        let id = item.id
        var reserved: Instance?
        var exchanged = false
        var closed = false
        var logged = false
        var freshAttempt = false
        var terminal = false
        var reason = "idle"
        var result = "未发现因额度中断的新轮次"
        var failure = false
        let bundle = state?.desktop
        func status(_ text: String) { jobs[id] = text; recoveryStatus[id] = text }
        defer {
            let deferred = activeCountdown.remove(id) != nil && waitForIdle[id] != nil
            desktopProgress[id] = nil
            jobs[id] = nil
            if let reserved { jobs[reserved.id] = nil }
            if let batch = recoveryLog[id]?.first { pausedDispatch.remove(batch.id) }
            recoveryTasks[id] = nil
            recoveryJobs[id] = nil
            if Task.isCancelled {
                terminal = true
                if deferred {
                    reason = "turn_running"
                    result = "已暂缓切号，任务结束后按原规则检查。"
                } else if !failure { result = "已停止派发，已接收的任务由原桌面继续执行。" }
            }
            if exchanged {
                let count = recoveryLog[id]?.first?.completed ?? 0
                result = "已切换账号，完成 \(count) 条。\(result)"
            }
            if logged {
                // A stopped countdown or a test attempt never gives a later
                // scheduler permission to close a desktop without re-scanning.
                if freshAttempt, !exchanged, let head = recoveryLog[id]?.first,
                   (head.activeSwitch || trigger.isTest) { terminal = true }
                updateBatch(id) { batch in
                    if terminal || batch.abandoned == true {
                        batch.intent = nil
                        batch.blockedBy = nil
                        batch.close(result)
                    } else {
                        batch.blockedBy = reason
                        batch.result = result
                    }
                }
                if let batch = recoveryLog[id]?.first {
                    Journal.shared.trace(batch, terminal ? .ended : .blocked,
                                         reason: SharedCore.knownJournalReason(reason) ? reason : nil)
                }
            }
            recoveryDelay(item, reason: reason)
            recoveryStatus[id] = result
            if (logged && terminal) || failure || Task.isCancelled {
                record(Activity(name: item.name, title: trigger.isTest ? "切号续跑测试" : "自动换号续跑", message: result, failed: failure,
                                runID: logged ? recoveryLog[id]?.first?.id : nil, wasCancelled: Task.isCancelled))
            }
            if exchanged || closed { run() }
        }
        do {
            guard let plan = try await Task.detached(operation: { try RecoveryPlan.load(id) }).value else { return }
            let policy = plan.options
            guard policy.mode != .off, let currentID = item.accountId,
                  policy.automaticPool || plan.backups.contains(currentID) else {
                result = "请绑定账号并重新确认恢复设置"
                return
            }
            if policy.mode == .notify {
                let info = try await readForRecovery(id)
                if plan.depleted(info) {
                    remind(item, info: info)
                    result = "额度达到阈值，请手动切换账号"
                } else {
                    recoveryNotified.remove(id)
                    result = "当前额度未到阈值或尚未确认"
                }
                return
            }
            guard policy.mode.sends, let bundle, item.pid != nil else {
                result = "等待从工作台启动原桌面实例"
                return
            }
            guard plan.quitDesktop else {
                result = "旧规则未允许重开桌面，请重新确认恢复设置。"
                return
            }
            try loadRecoveryLog(id)
            var prior = recoveryLog[id]?.first.flatMap { $0.intent == nil ? nil : $0 }
            guard !trigger.isTest || prior == nil else {
                result = "请先核对上次未完成的队列，再开始新的切号测试。"
                return
            }
            guard confirming == nil || prior?.id == confirming else {
                result = "恢复批次已变化，请重新检查。"
                return
            }
            let originalDesktop = try RecoveryDesktop(item)
            if waitForIdle[id] != originalDesktop || trigger.isTest { waitForIdle[id] = nil }
            let canPause = (trigger.isTest || policy.switchWhileRunning == true) && waitForIdle[id] == nil
            let original = try await readForRecovery(id, desktop: originalDesktop)
            guard confirming == nil || original.binding == item.binding else {
                throw LaunchError(message: "[binding_changed] 所确认的登录已变化，请刷新后重新核对。")
            }
            let cancelled = excludedRecoveryTurns(id)
            func recheck(_ batch: inout RecoveryBatch, on desktop: RecoveryDesktop, account: Account) async throws -> Bool {
                if batch.activeSwitch {
                    status("等待 Codex 自行恢复并核对原轮次")
                    try await Task.sleep(for: .seconds(3))
                }
                let rows = try await RecoveryTarget.inspect(id, batch.pending.map(\.selection), desktop: desktop,
                                                           handoff: true, switchID: batch.activeSwitch ? batch.id : nil)
                try Task.checkCancellation()
                try batch.reconcile(rows, plan: plan, skipping: cancelled)
                try checkpoint(id, batch)
                Journal.shared.trace(batch, .recheck, account: account)
                if batch.unconfirmed {
                    reason = "dispatch_unconfirmed"
                    result = "已尝试发送，请核对原会话。未重复派发。"
                    return false
                }
                if batch.pending.isEmpty {
                    terminal = true
                    reason = "already_progressed"
                    result = "原会话已有新进展，未重复派发。"
                    return false
                }
                if !batch.activeSwitch {
                    try plan.checkActivity(rows)
                } else if policy.serialDirectory {
                    // Do not let a natively resumed task compete for the
                    // same directory with a still-pending turn.
                    let projects = Set(batch.pending.map(\.project))
                    try plan.checkActivity(rows.filter { projects.contains($0.project) })
                }
                return true
            }
            var batch: RecoveryBatch
            let selections: [[String: String]]
            let since: UInt64?
            if var previous = prior, previous.reopenInspectionOnly() {
                try checkpoint(id, previous)
                prior = previous
            }
            if confirming == nil, prior?.canParkTest == true, plan.depleted(original),
               let newer = try await snapshotQuota(item, bundle: bundle, plan: plan, desktop: originalDesktop,
                                                   account: original, prior: prior) {
                prior = newer
            }
            if var saved = prior {
                logged = true
                Journal.shared.trace(saved, .inspect, account: original)
                if (saved.activeSwitch || saved.testSwitch == true) && !saved.switched && saved.previous == currentID {
                    terminal = true
                    result = "上次切号未完成，已清除旧的运行记录，下次会重新检查。"
                    return
                }
                if saved.pending.isEmpty && !saved.unconfirmed {
                    terminal = true
                    result = "已核对原队列，没有未发送的任务。"
                    return
                }
                let decision = try saved.next(item, bundle: bundle, plan: plan, info: original, confirmed: confirming == saved.id)
                switch decision {
                case CDCheckReceipt:
                    reason = "dispatch_unconfirmed"
                    result = "上次发送结果待核对，请查看原会话。未自动重发。"
                    return
                case CDUpdateBridge:
                    reason = "bridge_incompatible"
                    result = "旧版桌面连接，任务已保留。请保存工作后重启此实例。"
                    return
                case CDWaitQuota:
                    reason = "quota"
                    result = "当前账号可用额度不足，已保留待恢复任务。"
                    return
                case CDAskHandoff:
                    reason = "confirmation_required"
                    result = "登录已变化，请确认使用当前账号核验并继续未发送的任务。"
                    return
                case CDPrepareSwitch, CDRecheck: break
                default:
                    reason = "policy_changed"
                    result = "实例、登录或恢复规则已变化。请核对后放弃旧队列或恢复原设置。"
                    return
                }
                if decision == CDRecheck {
                    // An observed manual switch does not grant permission to
                    // close a window, launch a new instance or select a spare.
                    let desktop = try await recoveryDesktop(item, account: currentID, bundle: bundle, allowLaunch: false)
                    guard desktop.pid == originalDesktop.pid, desktop.started == originalDesktop.started else {
                        throw LaunchError(message: "[binding_changed] 核验期间桌面已变化。")
                    }
                    try await waitForService(id, desktop)
                    let fresh = try await readForRecovery(id, desktop: desktop)
                    guard fresh.identity == original.identity, fresh.loginKey == original.loginKey,
                          try saved.next(item, bundle: bundle, plan: plan, info: fresh, confirmed: confirming == saved.id) == CDRecheck
                    else { throw LaunchError(message: "[binding_changed] 新登录或可用额度已变化，未发送。") }
                    guard try await recheck(&saved, on: desktop, account: fresh) else { return }
                    saved.switched = true
                    saved.incoming = currentID
                    saved.result = nil
                    saved.blockedBy = nil
                    try checkpoint(id, saved)
                    try Task.checkCancellation()
                    try await dispatch(saved.pending, id: id, plan: plan, account: fresh, desktop: desktop)
                    let latest = recoveryLog[id]?.first
                    terminal = latest?.unconfirmed == false
                    failure = !Task.isCancelled && (latest?.entries.contains { $0.phase != .done && $0.progressed != true } ?? true)
                    reason = terminal ? "idle" : "dispatch_unconfirmed"
                    result = failure ? "部分任务待核对，请查看上次恢复。" : "已核验待恢复队列，请在原会话查看结果。"
                    return
                }
                guard try await recheck(&saved, on: originalDesktop, account: original) else { return }
                selections = saved.pending.map(\.selection)
                since = nil
                guard plan.depleted(original) else {
                    result = "原账号额度已恢复，已暂停换号。可打开会话核对或放弃队列。"
                    return
                }
                batch = saved
            } else {
                guard trigger.triggered(plan, by: original) else {
                    recoveryNotified.remove(id)
                    waitForIdle[id] = nil
                    result = plan.permits(original) ? "当前额度未到阈值或尚未确认" : "请刷新并核对登录与额度"
                    if original.bridgeCompatible != true { result = "桌面连接版本过旧，建议保存工作后重启实例。" }
                    return
                }
                since = policy.discover ? originalDesktop.started : nil
                selections = plan.targets.map(\.selection)
                let rows = try await RecoveryTarget.inspect(id, selections, desktop: originalDesktop, since: since)
                if !rows.contains(where: { $0.state == "running" || $0.state == "waiting" }) { waitForIdle[id] = nil }
                let intended = plan.pending(rows, skipping: cancelled, canPause: canPause)
                guard !intended.isEmpty else {
                    try plan.checkActivity(rows)
                    if trigger.isTest { result = "没有可测试的任务。请在恢复范围内启动任务，或选择因额度中断的会话。" }
                    if !cancelled.isDisjoint(with: rows.map(\.turn)) { result = "已停止派发此轮次。" }
                    return
                }
                batch = RecoveryBatch(previous: currentID, incoming: "", entries: intended.map { .init(target: $0) })
                if trigger.isTest { batch.testSwitch = true }
                if batch.activeSwitch {
                    try plan.checkActivity(rows, allowing: intended)
                    guard original.activeQuitCompatible == true else {
                        reason = "bridge_incompatible"
                        result = "此连接不支持运行中切号。请保存工作，等任务结束后从此工作台重启实例。"
                        return
                    }
                }
                batch.intent = try RecoveryIntent(item, bundle: bundle, plan: plan, account: original, desktop: originalDesktop)
                try checkpoint(id, batch)
                logged = true
                freshAttempt = true
                Journal.shared.trace(batch, .prepared, account: original,
                                     reason: intended.contains { $0.quotaSystemError == true } ? "quota_error_verified" : nil)
                if !batch.activeSwitch { try plan.checkActivity(rows) }
            }
            guard original.bridgeCompatible == true else {
                reason = "bridge_incompatible"
                result = "旧版桌面连接，已保存待恢复会话。请在任务结束后重启此实例。"
                return
            }
            let intended = batch.pending
            status("核验备用账号")
            let (backup, chosen) = try await candidate(plan, item: item, excluding: original)
            jobs[backup.id] = "保留备用登录"
            reserved = backup
            batch.incoming = backup.id
            batch.intent?.expectedLogin = chosen.loginKey
            batch.intent?.expectedIdentity = try RecoveryIntent.digest(chosen.identity)
            batch.result = nil
            batch.blockedBy = nil
            try checkpoint(id, batch)
            if batch.activeSwitch { activeCountdown.insert(id) }
            for seconds in (1...SharedCore.switchCountdown).reversed() {
                status(batch.activeSwitch ? "\(seconds) 秒后切号，将中断 \(intended.filter { $0.state == "running" }.count) 条运行中的任务" :
                        "\(seconds) 秒后切换账号，可停止派发")
                try await Task.sleep(for: .seconds(1))
            }
            activeCountdown.remove(id)
            status("核对登录与会话")
            let first = try await readForRecovery(id, desktop: originalDesktop)
            let second = try await readForRecovery(backup.id)
            guard first.bridgeCompatible == true, first.loginKey == original.loginKey, second.loginKey == chosen.loginKey,
                  first.identity == original.identity, second.identity == chosen.identity,
                  !batch.activeSwitch || first.activeQuitCompatible == true,
                  trigger.triggered(plan, by: first), plan.score(second, excluding: first) != nil,
                  let a = first.binding, let b = second.binding else {
                throw LaunchError(message: "登录或额度已变更，未切换。")
            }
            let request = SwitchRequest(target: item, account: backup, clients: .init(desktop: nil, skydive: []),
                                        bundle: bundle, restart: true)
            let snapshot = try await Task.detached { try Runtime.read() }.value
            let (current, incoming) = try request.resolve(in: snapshot)
            guard current.pid == item.pid, current.started == item.started, current.binding == a, incoming.binding == b,
                  desktopProgress[id] == nil else { throw LaunchError(message: "桌面或登录状态已变化，未切换。") }
            desktopProgress[id] = .verifying
            let input = try JSONSerialization.data(withJSONObject: ["first": a, "second": b, "account": backup.id, "automatic": true] as [String: Any])
            let scope = try await DesktopClients.inspect(id, binding: input)
            guard scope.matches(current), scope.desktop != nil else {
                throw LaunchError(message: "实例进程已变化，自动换号已停止。")
            }
            let verified = try await RecoveryTarget.inspect(id, selections, desktop: originalDesktop,
                                                            since: since, beforeQuit: true, handoff: prior != nil,
                                                            activeQuit: batch.activeSwitch)
            try plan.checkActivity(verified, allowing: intended)
            let final = plan.pending(verified, skipping: cancelled, canPause: batch.activeSwitch)
            guard final.count == intended.count, intended.allSatisfy({ old in
                final.contains { old.state == $0.state && old.matches($0) }
            }) else { throw LaunchError(message: "倒计时期间任务已变化，保留窗口。") }
            Journal.shared.trace(batch, .verified, account: first,
                                 reason: final.contains { $0.quotaSystemError == true } ? "quota_error_verified" : nil)
            // Ask the original desktop to check all loaded threads again at
            // the moment of quitting. No fallback termination on a lost link.
            var fields: [String: Any] = first.identity
            originalDesktop.pin(&fields)
            fields["loginKey"] = first.loginKey
            fields["binding"] = a
            fields["targets"] = final.map(\.verification)
            if batch.activeSwitch {
                fields["activeQuit"] = true
                fields["switchID"] = batch.id.uuidString
                fields["short"] = plan.short
                fields["week"] = plan.week
                #if RECOVERY_TEST
                if trigger.isTest { fields["testSwitch"] = true }
                #endif
            }
            let quit = try JSONSerialization.data(withJSONObject: fields)
            desktopProgress[id] = .stopping
            try Task.checkCancellation()
            Journal.shared.trace(batch, .closing)
            let recorded = try await Task { @MainActor in
                try await scope.close(id, bundle: bundle, force: false, nativeQuit: quit)
            }.value
            closed = true
            guard !batch.activeSwitch || recorded else {
                throw LaunchError(message: "[storage_failed] 未能保存本次中断记录，保留原账号，未发送。")
            }
            desktopProgress[id] = .switching
            let stopped = try await Task.detached { try Runtime.read() }.value
            let (unit, spare) = try request.resolve(in: stopped)
            guard unit.pid == nil, spare.binding == b, let stamp = unit.binding else {
                throw LaunchError(message: "客户端仍在运行或登录已变化，未切换。")
            }
            let binding = try JSONSerialization.data(withJSONObject: [
                "first": stamp, "second": b, "account": backup.id, "automatic": true
            ] as [String: Any])
            try Task.checkCancellation()
            Journal.shared.trace(batch, .binding)
            _ = try await Task.detached { try Runtime.call(["bind", id], input: binding) }.value
            exchanged = true
            resetLoginCache([id, backup.id, currentID])
            batch.switched = true
            batch.intent?.automaticBinding = true
            if !Task.isCancelled { try checkpoint(id, batch) }
            Journal.shared.trace(batch, .bound)
            let changed = try await Task.detached { try Runtime.read() }.value
            state = changed
            guard changed.instances.contains(where: { $0.id == id && $0.home == item.home && $0.accountId == backup.id && $0.binding == b }),
                  changed.library.contains(where: { $0.id == backup.id && $0.ownerId == id }) else {
                throw LaunchError(message: "无法确认新账号归属，请检查绑定关系。")
            }
            status("正在重开原桌面")
            desktopProgress[id] = .opening
            let desktop = try await Task { @MainActor in
                try await recoveryDesktop(item, account: backup.id, bundle: bundle)
            }.value
            closed = false
            desktopProgress[id] = nil
            try Task.checkCancellation()
            status("正在连接原桌面会话服务")
            try await waitForService(id, desktop)
            let fresh = try await readForRecovery(id, desktop: desktop)
            guard fresh.bridgeCompatible == true, !batch.activeSwitch || fresh.activeQuitCompatible == true else {
                throw LaunchError(message: "[bridge_incompatible] 连接版本过旧，请保存工作后重启此实例。")
            }
            guard fresh.identity == second.identity, fresh.loginKey == second.loginKey,
                  plan.score(fresh, excluding: first) != nil else {
                throw LaunchError(message: "新登录或额度未通过核验，已停止。")
            }
            try Task.checkCancellation()
            Journal.shared.trace(batch, .ready, account: fresh)
            guard try await recheck(&batch, on: desktop, account: fresh) else { return }
            try Task.checkCancellation()
            try await dispatch(batch.pending, id: id, plan: plan, account: fresh, desktop: desktop)
            failure = !Task.isCancelled && recoveryLog[id]?.first?.completed != batch.pending.count
            terminal = recoveryLog[id]?.first?.unconfirmed == false
            reason = terminal ? "switched" : "dispatch_unconfirmed"
            result = failure ? "部分任务待核对，请查看上次恢复。" : "请在原会话查看结果。"
        } catch {
            reason = (error as? LaunchError)?.reason ?? SharedCore.journalCategory(error.localizedDescription)
            failure = !Task.isCancelled && !["turn_running", "turn_waiting", "no_spare", "bridge_incompatible", "dispatch_deferred"].contains(reason)
            result = error.localizedDescription
            if closed && !exchanged, let account = item.accountId {
                do {
                    _ = try await Task { @MainActor in
                        try await recoveryDesktop(item, account: account, bundle: bundle)
                    }.value
                } catch {
                    failure = true
                    result = "本批已停止，请核对后手动启动原桌面。"
                }
            } else if closed {
                failure = true
                result += " 请手动核对新绑定和桌面窗口。"
            }
        }
    }
}
