import SwiftUI
import UserNotifications

@MainActor
extension Workspace {
    func cancelRecovery(_ id: String) {
        guard let task = recoveryTasks[id] else { return }
        if let batch = recoveryLog[id]?.first, batch.result == nil {
            cancelledTurns[id, default: []].formUnion(batch.entries.map(\.target.turn))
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
        for item in active where item.id == scope || (scope == RecoveryPlan.global && !RecoveryPlan.override(item.id)) {
            cancelRecovery(item.id)
            recoveryNotified.remove(item.id)
            nextRecovery[item.id] = .distantPast
            recoveryStatus[item.id] = RecoveryPlan.enabled(item.id) ? "已启用，等待检查" : "已关闭"
        }
    }

    func scheduleRecovery(_ requested: String? = nil) {
        guard !busy else { return }
        for item in active where requested == nil || requested == item.id {
            let id = item.id
            guard RecoveryPlan.enabled(id), recoveryTasks[id] == nil,
                  requested != nil || Date() >= nextRecovery[id, default: .distantPast] else { continue }
            guard availableForRecovery(item) else {
                recoveryStatus[id] = "请检查登录、实例状态或等待其他任务结束"
                continue
            }
            if requested != nil { cancelledTurns[id] = nil }
            jobs[id] = "检查自动恢复"
            recoveryTasks[id] = Task { await self.recover(item) }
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
        throw LaunchError(message: "暂无身份匹配、空闲且额度充足的备用账号。")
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

    private func recoveryDesktop(_ item: Instance, account: String, bundle: String?) async throws -> RecoveryDesktop {
        let id = item.id
        let snapshot = try await Task.detached { try Runtime.read() }.value
        guard let bundle, snapshot.desktop == bundle,
              let target = snapshot.instances.first(where: { $0.id == id }), target.home == item.home,
              target.accountId == account, target.project == item.project, let stamp = target.binding,
              snapshot.library.contains(where: { $0.id == account && $0.ownerId == id }) else {
            throw LaunchError(message: "原实例、客户端或账号已变化，未自动打开。")
        }
        if target.pid == nil {
            let proof = try JSONSerialization.data(withJSONObject: [
                "account": account, "second": stamp, "automatic": true
            ] as [String: Any])
            _ = try await Task.detached { try Runtime.call(["desktop-bound", id], input: proof) }.value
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

    private func recover(_ item: Instance) async {
        let id = item.id
        var reserved: Instance?
        var exchanged = false
        var closed = false
        var logged = false
        var result = "未发现因额度中断的新轮次"
        var failure = false
        let bundle = state?.desktop
        func status(_ text: String) { jobs[id] = text; recoveryStatus[id] = text }
        defer {
            desktopProgress[id] = nil
            jobs[id] = nil
            if let reserved { jobs[reserved.id] = nil }
            recoveryTasks[id] = nil
            recoveryJobs[id] = nil
            nextRecovery[id] = Date().addingTimeInterval(exchanged || failure ? 180 : 60)
            if Task.isCancelled && !failure { result = "已停止派发，已接收的任务由原桌面继续执行。" }
            if exchanged {
                let count = recoveryLog[id]?.first?.completed ?? 0
                result = "已切换账号，完成 \(count) 条。\(result)"
            }
            if logged { updateBatch(id) { $0.close(result) } }
            recoveryStatus[id] = result
            if logged || failure || Task.isCancelled {
                record(Activity(name: item.name, title: "自动换号续跑", message: result, failed: failure))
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
            let originalDesktop = try RecoveryDesktop(item)
            let original = try await readForRecovery(id, desktop: originalDesktop)
            guard plan.depleted(original) else {
                recoveryNotified.remove(id)
                result = plan.permits(original) ? "当前额度未到阈值或尚未确认" : "请刷新并核对登录与额度"
                return
            }
            let since = policy.discover ? originalDesktop.started : nil
            let selections = plan.targets.map(\.selection)
            let rows = try await RecoveryTarget.inspect(id, selections, desktop: originalDesktop, since: since)
            try plan.checkActivity(rows)
            let cancelled = cancelledTurns[id] ?? []
            let intended = plan.pending(rows, skipping: cancelled)
            guard !intended.isEmpty else {
                if !cancelled.isDisjoint(with: rows.map(\.turn)) {
                    result = "本批已停止派发。可在实例菜单中选择“立即检查并按规则恢复”。"
                }
                return
            }
            try loadRecoveryLog(id)
            status("核验备用账号")
            let (backup, chosen) = try await candidate(plan, item: item, excluding: original)
            jobs[backup.id] = "保留备用登录"
            reserved = backup
            let batch = RecoveryBatch(previous: currentID, incoming: backup.id,
                                      entries: intended.map { .init(target: $0) })
            let log = [batch] + (recoveryLog[id] ?? []).prefix(7)
            try RecoveryBatch.write(Array(log), for: id)
            recoveryLog[id] = Array(log)
            logged = true
            for seconds in (1...SharedCore.switchCountdown).reversed() {
                status("\(seconds) 秒后切换账号，可停止派发")
                try await Task.sleep(for: .seconds(1))
            }
            status("核对登录与会话")
            let first = try await readForRecovery(id, desktop: originalDesktop)
            let second = try await readForRecovery(backup.id)
            guard first.loginKey == original.loginKey, second.loginKey == chosen.loginKey,
                  plan.depleted(first), plan.score(second, excluding: first) != nil,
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
                                                            since: since, beforeQuit: true)
            try plan.checkActivity(verified)
            let final = plan.pending(verified, skipping: cancelled)
            guard final.count == intended.count, intended.allSatisfy({ old in
                final.contains { old.matches($0) }
            }) else { throw LaunchError(message: "倒计时期间任务已变化，保留窗口。") }
            // Ask the original desktop to check all loaded threads again at
            // the moment of quitting. No fallback termination on a lost link.
            var fields: [String: Any] = first.identity
            originalDesktop.pin(&fields)
            fields["loginKey"] = first.loginKey
            fields["binding"] = a
            fields["targets"] = final.map(\.verification)
            let quit = try JSONSerialization.data(withJSONObject: fields)
            desktopProgress[id] = .stopping
            try Task.checkCancellation()
            try await Task { @MainActor in
                try await scope.close(id, bundle: bundle, force: false, nativeQuit: quit)
            }.value
            closed = true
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
            _ = try await Task.detached { try Runtime.call(["bind", id], input: binding) }.value
            exchanged = true
            resetLoginCache([id, backup.id, currentID])
            updateBatch(id) { $0.switched = true }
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
            _ = try await Task.detached {
                try Runtime.call(["native-ready", id], input: JSONEncoder().encode(desktop))
            }.value
            let fresh = try await readForRecovery(id, desktop: desktop)
            guard fresh.identity == second.identity, fresh.loginKey == second.loginKey,
                  plan.score(fresh, excluding: first) != nil else {
                throw LaunchError(message: "新登录或额度未通过核验，已停止。")
            }
            await dispatch(final, id: id, plan: plan, account: fresh, desktop: desktop)
            failure = !Task.isCancelled && recoveryLog[id]?.first?.completed != final.count
            result = failure ? "部分任务待核对，请查看上次恢复。" : "请在原会话查看结果。"
        } catch {
            failure = !Task.isCancelled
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
