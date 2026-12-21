import SwiftUI

// The view reads existing batch snapshots. A switched account is not a receipt
// for a thread, and an attempted delivery is not proof that it was accepted.
struct RecoveryDisplay {
    enum Tone {
        case neutral, working, success, attention, failure
        var color: Color {
            switch self {
            case .neutral: return .secondary
            case .working: return .accentColor
            case .success: return .green
            case .attention: return .orange
            case .failure: return .red
            }
        }
        var icon: String {
            switch self {
            case .neutral: return "circle.dotted"
            case .working: return "arrow.triangle.2.circlepath"
            case .success: return "checkmark.circle"
            case .attention: return "exclamationmark.circle"
            case .failure: return "xmark.circle"
            }
        }
    }

    let tone: Tone
    let title: String
    let detail: String
    var count = ""

    init(_ tone: Tone, _ title: String, _ detail: String, count: String = "") {
        self.tone = tone
        self.title = title
        self.detail = detail
        self.count = count
    }

    static func entry(_ entry: RecoveryBatch.Entry, dispatchFailed: Bool = false) -> Self {
        if entry.progressed == true { return Self(.neutral, "已有新进展", "已跳过") }
        switch entry.phase {
        case .queued where entry.attempted == true || entry.target.sent:
            return Self(.attention, "发送结果待核对", "不重发")
        case .queued where !entry.detail.isEmpty:
            return Self(.failure, "核验失败", "未发送")
        case .queued: return Self(.neutral, "排队中", "未发送")
        case .checking: return Self(.working, "核验原会话", "发送前检查")
        case .sent: return Self(.working, "等待回执", "已提交")
        case .accepted: return Self(.success, "原会话已接收", "已发送 1 次")
        case .running: return Self(.success, "已恢复 · 执行中", "已发送 1 次")
        case .waiting: return Self(.attention, "等待审批或输入", "已发送 1 次")
        case .done: return Self(.success, "已恢复 · 本轮完成", "已发送 1 次")
        case .failed: return Self(.failure, "本轮执行失败", "不重发")
        case .interrupted: return Self(.failure, "本轮再次中断", "不重发")
        case .uncertain: return Self(.attention, "发送结果待核对", "不重发")
        case .cancelled:
            if dispatchFailed && entry.attempted != true && !entry.target.sent {
                return Self(.failure, "恢复失败", "未发送")
            }
            return Self(.neutral, "已停止", entry.attempted == true || entry.target.sent ? "不重发" : "未发送")
        }
    }

    // Split a batch into disjoint display groups, including old logs where
    // attempted, progressed, intent and step history may be absent.
    struct Counts {
        var total = 0, resumed = 0, pending = 0, uncertain = 0, failed = 0
        var stopped = 0, skipped = 0, waiting = 0, running = 0
        mutating func add(_ batch: RecoveryBatch, dispatchFailed: Bool = false) {
            for entry in batch.entries {
                total += 1
                if entry.progressed == true { skipped += 1; continue }
                switch entry.phase {
                case .done: resumed += 1
                case .running, .accepted: resumed += 1; running += 1
                case .waiting: waiting += 1
                case .failed, .interrupted: failed += 1
                case .uncertain: uncertain += 1
                case .cancelled:
                    if RecoveryDisplay.entry(entry, dispatchFailed: dispatchFailed).tone == .failure { failed += 1 }
                    else { stopped += 1 }
                case .queued:
                    switch RecoveryDisplay.entry(entry).tone {
                    case .failure: failed += 1
                    case .attention: uncertain += 1
                    default: pending += 1
                    }
                case .checking, .sent: pending += 1
                }
            }
        }
        var summary: String {
            let values = [(total, "条会话"), (resumed, "已恢复"), (pending, "待恢复"), (waiting, "待交互"),
                          (uncertain, "待核对"), (failed, "失败"), (stopped, "已停止"), (skipped, "已跳过")]
            return values.compactMap { $0.0 > 0 ? "\($0.0) \($0.1)" : nil }.joined(separator: " · ")
        }
    }

    static func batch(_ batch: RecoveryBatch, live: Bool, status: String? = nil, dispatchFailed: Bool = false) -> Self {
        var c = Counts()
        c.add(batch, dispatchFailed: dispatchFailed)
        let prefix = batch.switched ? "切号成功 · " : ""
        let count = c.total > 0 ? "\(c.resumed) / \(c.total) 已恢复" : ""
        let message = batch.result ?? status ?? "请核对原会话"
        if c.uncertain > 0 || batch.blockedBy == "dispatch_unconfirmed" {
            let reason = batch.entries.first { !$0.detail.isEmpty && $0.phase == .uncertain }?.detail
            return Self(.attention, "待核对", prefix + (reason ?? "未确认发送结果，未重发"), count: count)
        }
        if c.failed > 0 {
            let failed = batch.entries.first { entry($0).tone == .failure }
            if failed == nil && dispatchFailed { return Self(.failure, "恢复失败", message, count: count) }
            let cause = failed.flatMap { $0.detail.isEmpty ? nil : $0.detail } ??
                (failed?.phase == .interrupted ? "原会话再次中断" : "原会话执行失败，请查看原会话")
            return Self(.failure, c.failed == c.total ? "恢复失败" : "\(c.failed) 条失败", prefix + cause, count: count)
        }
        if live && batch.result == nil && !batch.switched {
            return Self(.working, "切号中", status ?? "正在核验原桌面", count: count)
        }
        if batch.intent != nil && !live && c.pending > 0 {
            let title: String
            switch batch.blockedBy {
            case "confirmation_required": title = "待确认账号"
            case "bridge_incompatible": title = "连接需更新"
            case "quota", "no_spare", "turn_running", "turn_waiting": title = "暂缓恢复"
            case nil: title = "等待核验"
            default: title = "恢复受阻"
            }
            return Self(.attention, title, message, count: count)
        }
        if c.waiting > 0 {
            return Self(.attention, "等待交互", prefix + "请在原会话审批或输入", count: count)
        }
        if c.pending > 0 {
            let current = batch.entries.first { $0.phase == .sent || $0.phase == .checking }
            let action = current.map { entry($0).title } ?? (c.running > 0 ? "等待空闲名额" : (status ?? "正在核验原会话"))
            return Self(live ? .working : .attention, live ? "恢复中" : "待核对",
                        live ? prefix + action : message, count: count)
        }
        if c.stopped > 0 || batch.abandoned == true {
            return Self(.neutral, "已停止", batch.result ?? "已停止派发", count: count)
        }
        if c.skipped > 0 {
            return Self(.neutral, "已跳过 \(c.skipped) 条", "原轮次已有变化，未重复发送", count: count)
        }
        if c.total > 0 && c.resumed == c.total {
            let result = c.running > 0 ? "原会话已接收，正在执行" : "本轮已完成"
            return Self(.success, "恢复成功", prefix + result, count: count)
        }
        return Self(.neutral, "暂无结果", message)
    }
}

extension RecoveryBatch {
    var needsReceiptCheck: Bool {
        unconfirmed || blockedBy == "dispatch_unconfirmed" || entries.contains {
            $0.phase == .queued && ($0.attempted == true || $0.target.sent)
        }
    }

    // Only label a re-check as a retry if every queued entry is clearly unsent.
    var retryCount: Int {
        guard intent != nil, abandoned != true, !needsReceiptCheck,
              !entries.contains(where: { $0.phase == .queued && $0.progressed == true })
        else { return 0 }
        return pending.count
    }
}

@MainActor
extension Workspace {
    // Closing a failed batch can mark the remaining unsent rows as cancelled.
    // The matching task, when present, distinguishes this from a user stop.
    func dispatchFailed(_ batch: RecoveryBatch) -> Bool {
        guard batch.abandoned != true, let event = activities.first(where: { $0.runID == batch.id }) else { return false }
        return event.failed && event.wasCancelled != true
    }

    func recoveryDisplay(_ item: Instance, rule: RecoveryPlan?, unreadable: Bool) -> RecoveryDisplay {
        let id = item.id
        let recent = recoveryLog[id]?.first
        let current = recoveryStatus[id]
        let busy = recoveryTasks[id] != nil
        if busy {
            let task = desktopProgress[id]?.rawValue ?? jobs[id] ?? current
            if let recent, recent.result == nil {
                if activeCountdown.contains(id) { return .init(.working, "即将切号", task ?? "正在倒计时") }
                return .batch(recent, live: true, status: task)
            }
            return .init(.working, "检查中", task ?? "正在检查自动恢复")
        }
        if unreadable { return .init(.attention, "规则读取失败", "请在设置的常规页迁移旧规则") }
        if let recent, recent.intent != nil || recent.needsReceiptCheck {
            return .batch(recent, live: false, dispatchFailed: dispatchFailed(recent))
        }
        if item.accountId == nil || !item.hasLogin {
            return .init(.neutral, item.accountId == nil ? "未绑定账号" : "未登录", "绑定已授权账号后才能自动恢复")
        }
        guard let rule, rule.options.mode != .off else { return .init(.neutral, "已关闭", "可在实例设置中开启") }
        if item.options.flagged || related(item)?.options.flagged == true {
            return .init(.attention, "暂停恢复", "账号已标记为降智")
        }
        if let desktop = desktopProgress[id] { return .init(.working, "桌面处理中", desktop.rawValue) }
        if loginWindows[id] != nil { return .init(.attention, "等待登录", "请完成账号授权") }
        if let recent, recent.result == current || current == nil || recent.result == nil {
            return .batch(recent, live: false, dispatchFailed: dispatchFailed(recent))
        }
        if rule.options.mode.sends && item.pid == nil { return .init(.neutral, "实例未启动", "请先从工作台打开桌面版") }
        if occupied(item) { return .init(.neutral, "等待空闲", jobs[id] ?? "其他任务正在使用此实例") }
        if let current, !current.isEmpty,
           current != "请检查登录、实例状态或等待其他任务结束",
           current != "当前额度未到阈值或尚未确认", current != "未发现因额度中断的新轮次",
           current != "已启用，等待检查" {
            return .init(.attention, "需要处理", current)
        }
        if let recent { return .batch(recent, live: false, dispatchFailed: dispatchFailed(recent)) }
        return .init(.neutral, rule.options.mode == .notify ? "仅提醒" : "监测中",
                     current == "当前额度未到阈值或尚未确认" ? "额度尚未触发恢复" : "等待新的中断会话")
    }
}
