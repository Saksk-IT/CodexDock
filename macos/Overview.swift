import SwiftUI

extension Workspace {
    func quotaInfo(_ item: Instance) -> Account? {
        accounts[item.id] ?? item.linkedID.flatMap { accounts[$0] }
    }

    func quotaStatus(_ item: Instance) -> String {
        let ids = [item.id, item.linkedID].compactMap { $0 }
        if let job = ids.compactMap({ jobs[$0] }).first { return job }
        if batch.contains(where: { ids.contains($0.id) }) { return "排队中" }
        if ids.contains(where: { issues[$0] != nil }) { return "刷新异常" }
        if item.options.archived { return "已归档" }
        if !item.hasLogin { return item.isAccount == true ? "待授权" : "未绑定" }
        if quotaInfo(item)?.limits?.allowed == false { return "额度受限" }
        if quotaInfo(item)?.limits == nil { return "待刷新" }
        return ""
    }

    var menuInstances: [Instance] {
        active.filter { $0.hasLogin && !$0.options.archived }
    }

    func menuText(_ item: Instance, week: Bool) -> String {
        let limits = quotaInfo(item)?.limits
        let label = limits == nil ? quotaStatus(item) :
            (week ? "5h \(percent(limits?.short)) · 周 \(percent(limits?.week))" : "5h \(percent(limits?.short))")
        return item.name + "  " + label
    }
}

private struct QuotaBar: View {
    let value: Double
    var body: some View {
        GeometryReader { rect in
            Capsule().fill(.secondary.opacity(0.19))
            Capsule().fill(value <= 10 ? Color.orange : Color.accentColor)
                .frame(width: rect.size.width * CGFloat(min(100, max(0, value))) / 100)
        }.frame(height: 6).accessibilityHidden(true)
    }
}

struct QuotaPair: View {
    let limits: Limits
    var skydive: SkydiveQuota?

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 14) {
                column("5 小时剩余", value: limits.short, reset: limits.shortReset)
                column("本周剩余", value: limits.week, reset: limits.weekReset)
            }
            if let skydive {
                Divider()
                SkydiveMeter(quota: skydive)
            }
        }
        .frame(width: 230)
    }

    private func column(_ title: String, value: Double?, reset: Double?) -> some View {
        let low = (value ?? 100) <= 10
        return VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 4) {
                Text(title).font(.callout)
                Spacer(minLength: 0)
                if low { Text("偏低").font(.caption.bold()).foregroundStyle(.orange) }
            }
            HStack(spacing: 7) {
                Text(percent(value)).font(.system(size: 15, weight: .semibold)).monospacedDigit()
                    .fixedSize()
                QuotaBar(value: value ?? 0)
            }
            TimelineView(.periodic(from: .now, by: 60)) { tick in
                let time = countdown(reset, now: tick.date)
                Text(time.isEmpty ? "重置时间未知" : (time == "待刷新" ? time : time + "后"))
                    .font(.caption).monospacedDigit().lineLimit(1).minimumScaleFactor(0.85)
            }
        }
        .frame(width: 108, alignment: .leading)
        .accessibilityElement(children: .combine)
        .help(reset.map { "重置于 " + Date(timeIntervalSince1970: $0).formatted(date: .abbreviated, time: .standard) } ?? "未提供重置时间")
    }
}

extension SkydiveQuota.Trial {
    var percentage: String {
        let hint = SharedCore.skydiveHints(self).percent
        return hint.isEmpty ? percent(remaining) : hint
    }

    var estimate: String {
        let hint = SharedCore.skydiveHints(self).estimate
        return hint.isEmpty ? "约 \(minutes) 分钟" : hint
    }

    var resetText: String {
        if let resetAt {
            let date = Date(timeIntervalSince1970: resetAt)
            return date.formatted(.dateTime.month(.twoDigits).day(.twoDigits).hour().minute()) + " 重置"
        }
        return SharedCore.skydiveHints(self).reset
    }
}

struct SkydiveMeter: View {
    let quota: SkydiveQuota

    var body: some View {
        TimelineView(.periodic(from: .now, by: 60)) { tick in
            let message = SharedCore.skydiveStatus(quota, now: tick.date)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 7) {
                    Text("Skydive 剩余").font(.callout).fixedSize()
                    if let message {
                        status(message)
                    } else if let trial = quota.trial {
                        Text(trial.percentage).font(.callout.bold()).fixedSize()
                        QuotaBar(value: trial.remaining)
                        Text(trial.estimate).fixedSize()
                    }
                }
                if message == nil, let trial = quota.trial {
                    HStack(spacing: 4) {
                        Text(trial.resetText)
                        Spacer(minLength: 0)
                        if let reset = trial.resetAt { Text(countdown(reset, now: tick.date) + "后") }
                    }.foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.85)
                }
            }.font(.caption).monospacedDigit()
        }
        .accessibilityElement(children: .combine)
        .help("Skydive 试用额度独立计算，剩余时间按每周 60 分钟估算。")
    }

    @ViewBuilder private func status(_ text: String) -> some View {
        Spacer(minLength: 0)
        Text(text).foregroundStyle(.secondary)
    }
}

extension Limits {
    var low: Bool { SharedCore.depleted(self, rule: SwitchRule(short: 10, week: 10)) }
}

struct RecoveryHub: View {
    @ObservedObject var workspace: Workspace
    @State private var automatic = true
    var body: some View {
        let choices = workspace.active.filter { !$0.options.archived }
        let item = choices.first { $0.id == workspace.recoveryID } ?? choices.first { $0.hasLogin } ?? choices.first
        VStack(alignment: .leading, spacing: 14) {
            if !automatic || item == nil {
                HStack {
                    Text("会话恢复").font(.system(size: 26, weight: .bold)).frame(height: 35)
                        #if LAYOUT_TEST
                        .background(LayoutProbe(name: "restore-title"))
                        #endif
                    Spacer()
                    Button("自动恢复", systemImage: "arrow.counterclockwise") { automatic = true }
                        .buttonStyle(DockButton()).disabled(item == nil)
                }
            }
            if let item {
                if automatic {
                    RecoveryBoard(workspace: workspace, items: choices, item: item, openManual: { automatic = false })
                } else {
                    HStack(spacing: 10) {
                        Picker("实例", selection: Binding(get: { item.id }, set: { workspace.recoveryID = $0 })) {
                            ForEach(choices) { row in Text(row.name).tag(row.id) }
                        }.labelsHidden()
                        #if LAYOUT_TEST
                        .background(LayoutProbe(name: "restore-instance"))
                        #endif
                        .frame(maxWidth: 160, alignment: .leading)
                        Text(workspace.related(item)?.name ?? (item.hasLogin ? "登录待核对" : "未绑定账号"))
                            .lineLimit(1).truncationMode(.middle)
                        Spacer(minLength: 0)
                        if let limits = workspace.quotaInfo(item)?.limits {
                            Text("5 小时 \(percent(limits.short)) · 本周 \(percent(limits.week))")
                                .font(.callout).foregroundStyle(.secondary).monospacedDigit().fixedSize()
                        }
                        Button("查看实例") { workspace.selection = item.id }
                    }
                    Divider()
                    if workspace.state?.cli == nil {
                        ContentUnavailableView("未找到 Codex CLI", systemImage: "terminal",
                            description: Text("在设置的常规页选择桌面版或独立 CLI。"))
                    } else {
                        SessionView(workspace: workspace, item: item).id(item.id)
                    }
                }
            } else {
                ContentUnavailableView("没有可恢复的实例", systemImage: "bubble.left.and.bubble.right",
                    description: Text("请先新建实例或从侧栏恢复已归档的实例。"))
            }
        }.pageInset()
        .onAppear { automatic = workspace.recoveryID == nil }
        .onDisappear { workspace.recoveryID = nil }
    }
}
