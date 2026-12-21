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
        !exhausted && remaining < 1 ? "<1%" : percent(remaining)
    }

    var estimate: String {
        if exhausted { return "0 分钟" }
        return remaining < 100 / 60.0 ? "不足 1 分钟" : "约 \(minutes) 分钟"
    }

    var resetText: String {
        if let resetAt {
            let date = Date(timeIntervalSince1970: resetAt)
            return date.formatted(.dateTime.month(.twoDigits).day(.twoDigits).hour().minute()) + " 重置"
        }
        switch willReset {
        case true: return "首次使用后 7 天重置"
        case false: return "本期不再重置"
        case nil: return "重置时间未知"
        }
    }
}

private struct SkydiveMeter: View {
    let quota: SkydiveQuota

    var body: some View {
        TimelineView(.periodic(from: .now, by: 60)) { tick in
            let now = tick.date.timeIntervalSince1970
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 7) {
                    Text("Skydive 剩余").font(.callout).fixedSize()
                    if now >= quota.endsAt {
                        status("试用已结束")
                    } else if let trial = quota.trial {
                        if let reset = trial.resetAt, reset <= now {
                            status("待刷新")
                        } else {
                            Text(trial.percentage).font(.callout.bold()).fixedSize()
                            QuotaBar(value: trial.remaining)
                            Text(trial.estimate).fixedSize()
                        }
                    } else {
                        status("暂不可用")
                    }
                }
                if let trial = quota.trial, now < quota.endsAt, (trial.resetAt ?? .infinity) > now {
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

struct InstanceOverview: View {
    @ObservedObject var workspace: Workspace
    let create: () -> Void
    @State private var search = ""
    @State private var filter = 0
    @State private var binding: Instance?

    var body: some View {
        let all = workspace.active
        let bound = all.filter { $0.accountId != nil }
        let visible = all.filter { item in
            let name = workspace.related(item)?.name ?? ""
            let mail = workspace.quotaInfo(item)?.email ?? workspace.related(item)?.email ?? ""
            guard search.isEmpty || [item.name, name, mail].contains(where: { $0.localizedCaseInsensitiveContains(search) })
                else { return false }
            switch filter {
            case 1: return item.pid != nil
            case 2: return item.accountId == nil
            case 3: return workspace.quotaInfo(item)?.limits?.low == true
            default: return true
            }
        }
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("实例总览").font(.largeTitle.bold())
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "overview-title"))
                    #endif
                Text("\(all.count)").foregroundStyle(.secondary)
                Spacer()
                Button("刷新额度", systemImage: "arrow.clockwise") {
                    workspace.enqueue(all.filter { $0.hasLogin && !$0.options.archived })
                }.disabled(workspace.state?.cli == nil || !all.contains(where: \.hasLogin))
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "overview-refresh"))
                    #endif
                Button("新建实例", action: create).buttonStyle(.borderedProminent)
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "overview-create"))
                    #endif
            }
            if all.isEmpty {
                ContentUnavailableView("还没有实例", systemImage: "rectangle.stack",
                    description: Text("新建项目环境后，可以从账号库绑定账号。"))
            } else {
                HStack(spacing: 18) {
                    OverviewMetric(title: "运行中", icon: "macwindow", value: all.filter { $0.pid != nil }.count,
                                   total: all.count, color: .green)
                    Divider()
                    OverviewMetric(title: "已绑定", icon: "link", value: bound.count, total: all.count, color: .accentColor)
                    Divider()
                    let low = all.filter { workspace.quotaInfo($0)?.limits?.low == true }.count
                    OverviewMetric(title: "额度偏低", icon: "gauge.with.dots.needle.0percent", value: low,
                                   total: all.count, color: low > 0 ? .orange : .secondary)
                }
                .fixedSize(horizontal: false, vertical: true).padding(.horizontal, 18).padding(.vertical, 12)
                .background(.quaternary.opacity(0.55), in: RoundedRectangle(cornerRadius: 12))
                HStack {
                    TextField("搜索实例或绑定的账号", text: $search).textFieldStyle(.roundedBorder)
                    Picker("筛选实例", selection: $filter) {
                        Text("全部").tag(0)
                        Text("运行中").tag(1)
                        Text("未绑定").tag(2)
                        Text("低额度").tag(3)
                    }.pickerStyle(.segmented).labelsHidden().fixedSize()
                }
                RefreshSummary(workspace: workspace)
                if visible.isEmpty {
                    ContentUnavailableView("没有匹配的实例", systemImage: "magnifyingglass")
                } else {
                    ScrollView {
                        LazyVStack(spacing: 10) {
                            ForEach(visible) { item in row(item) }
                        }
                    }
                }
            }
        }.padding(24).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .sheet(item: $binding) { BindingSheet(workspace: workspace, unit: $0) }
    }

    private func row(_ item: Instance) -> some View {
        let info = workspace.quotaInfo(item)
        let linked = workspace.related(item)
        let status = workspace.quotaStatus(item)
        return GroupBox {
            VStack(spacing: 10) {
                HStack(spacing: 14) {
                    Button { workspace.selection = item.id } label: {
                        VStack(alignment: .leading, spacing: 6) {
                            Text(item.name).font(.headline).lineLimit(1).truncationMode(.middle)
                            Text(info?.email ?? linked?.email ?? linked?.name ?? (item.hasLogin ? "登录待核对" : "未绑定账号"))
                                .lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary)
                                .help(info?.email ?? linked?.name ?? "")
                            HStack(spacing: 5) {
                                Circle().fill(item.pid == nil ? Color.secondary : Color.green).frame(width: 7, height: 7)
                                Text(workspace.desktopStatus(item)).help(workspace.desktopHint(item))
                                if !status.isEmpty && status != "未绑定" { Text("· " + status).lineLimit(1) }
                            }.font(.callout)
                        }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                    }.buttonStyle(.plain).help("查看实例详情")
                    if let limits = info?.limits { QuotaPair(limits: limits, skydive: info?.skydive) }
                }
                Divider()
                HStack(spacing: 8) {
                    Button(item.pid == nil ? "启动桌面版" : "定位窗口") { workspace.openDesktop(item) }
                        .disabled(workspace.state?.desktop == nil || workspace.launching.contains(item.id))
                    Button(item.accountId == nil ? "选择账号" : "切换账号") { binding = item }
                        .disabled(!workspace.readyForSwitch(item))
                    if item.hasLogin {
                        Button("恢复会话") { workspace.recoveryID = item.id; workspace.selection = "recovery" }
                    }
                    Spacer(minLength: 0)
                    if item.pid != nil { DesktopControls(workspace: workspace, item: item) }
                }.disabled(workspace.busy)
                if let operation = workspace.desktopProgress[item.id] {
                    HStack {
                        ProgressView().controlSize(.small)
                        Text(operation.rawValue).font(.callout)
                        Spacer()
                    }
                }
            }.padding(8)
        }
    }
}

extension Limits {
    var low: Bool { (short ?? 100) <= 10 || (week ?? 100) <= 10 || allowed == false }
}

struct RecoveryHub: View {
    @ObservedObject var workspace: Workspace
    @State private var automatic = true
    var body: some View {
        let choices = workspace.active.filter { !$0.options.archived }
        let item = choices.first { $0.id == workspace.recoveryID } ?? choices.first { $0.hasLogin } ?? choices.first
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("会话恢复").font(.largeTitle.bold())
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "restore-title"))
                    #endif
                Spacer()
                Picker("恢复方式", selection: $automatic) {
                    Text("自动恢复").tag(true)
                    Text("手动恢复").tag(false)
                }.pickerStyle(.segmented).labelsHidden().fixedSize()
            }
            if let item {
                if automatic {
                    RecoveryBoard(workspace: workspace, items: choices, item: item)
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
        }.padding(24).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .onAppear { automatic = workspace.recoveryID == nil }
        .onDisappear { workspace.recoveryID = nil }
    }
}
