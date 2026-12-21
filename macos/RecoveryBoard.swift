import SwiftUI

struct RecoveryBoard: View {
    @ObservedObject var workspace: Workspace
    let items: [Instance]
    let item: Instance
    @State private var settings: Instance?
    @State private var restart: Instance?
    #if RECOVERY_TEST
    @State private var testing: Instance?
    #endif
    @State private var global = false
    @State private var binding: Instance?
    @State private var report: RecoveryReport?
    @State private var intervals = false
    @State private var rules = [String: RecoveryPlan]()
    @State private var unreadable = Set<String>()
    @AppStorage("liveSeconds") private var live = 0
    @AppStorage("poolSeconds") private var pool = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            let plan = rules[RecoveryPlan.global]
            let mode = plan?.options.mode.rawValue ?? (unreadable.contains(RecoveryPlan.global) ? "待迁移" : "已关闭")
            HStack(spacing: 12) {
                Image(systemName: "arrow.triangle.2.circlepath").font(.title2.weight(.medium))
                    .foregroundStyle(Color.accentColor).frame(width: 36, height: 36)
                    .background(Color.accentColor.opacity(0.12), in: Circle())
                VStack(alignment: .leading, spacing: 4) {
                    Text("全局自动恢复 · \(mode)").font(.headline)
                    if let plan {
                        Text("触发条件    5 小时 ≤ \(plan.short)%    或    本周 ≤ \(plan.week)%")
                    } else {
                        Text("\(workspace.pool.count) 个未绑定账号 · 可单独设置每个实例")
                    }
                }.font(.callout).lineLimit(2)
                Spacer(minLength: 0)
                Button("全局设置") { global = true }
                    .buttonStyle(.borderedProminent)
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "recovery-settings"))
                    #endif
                MoreActions(title: "账号与额度刷新") {
                    Button("刷新额度") { workspace.enqueue(workspace.refreshTargets) }
                        .disabled(workspace.state?.cli == nil || workspace.refreshTargets.isEmpty)
                    Button("刷新频率…") { intervals = true }
                    Divider()
                    Button("前往账号库") { workspace.selection = "library" }
                }.popover(isPresented: $intervals) {
                    Form {
                        interval("桌面运行中", $live)
                        interval("其他账号", $pool)
                        Text("与设置中的后台刷新同步。自动恢复单独检查额度。").font(.callout).foregroundStyle(.secondary)
                    }.formStyle(.grouped).frame(width: 310, height: 180)
                }
            }
            .padding(14).background(Color.accentColor.opacity(0.065), in: RoundedRectangle(cornerRadius: 12))
            #if LAYOUT_TEST
            .background(LayoutProbe(name: "recovery-banner"))
            #endif
            RefreshSummary(workspace: workspace)
            HStack(spacing: 8) {
                Text("实例").font(.headline)
                Text("\(items.count)").foregroundStyle(.secondary)
                Spacer()
                Button("恢复日志") { report = RecoveryReport(items: items, history: true) }
                Button("检查全部") { report = RecoveryReport(items: items, history: false) }
                    .disabled(workspace.state?.cli == nil).help("只查看任务状态，不会换号或发送指令")
            }
            ScrollView {
                LazyVStack(spacing: 10) {
                    ForEach(items) { row in instance(row) }
                }
            }
        }
        .sheet(isPresented: $global) { RecoverySettings(workspace: workspace, item: item, selected: [], global: true) }
        .sheet(item: $settings) { row in RecoverySettings(workspace: workspace, item: row, selected: []) }
        .sheet(item: $binding) { row in BindingSheet(workspace: workspace, unit: row) }
        .sheet(item: $report) { RecoveryInspector(workspace: workspace, report: $0) }
        #if RECOVERY_TEST
        .alert("测试切号并续跑？", isPresented: Binding(
            get: { testing != nil }, set: { if !$0 { testing = nil } }
        ), presenting: testing) { row in
            Button("取消", role: .cancel) {}
            Button("开始测试") { workspace.testRecovery(row) }
        } message: { row in
            Text("「\(row.name)」将跳过当前账号的额度阈值。倒计时 \(SharedCore.switchCountdown) 秒后会真实切号，重开原桌面并续跑范围内的任务。新账号可访问原会话和项目，且会消耗额度。只对本次生效。")
        }
        #endif
        .confirmationDialog("重启此实例以更新连接？", isPresented: Binding(
            get: { restart != nil }, set: { if !$0 { restart = nil } }
        ), titleVisibility: .visible, presenting: restart) { row in
            Button("已保存工作，重启实例") {
                guard !workspace.occupied(row), workspace.recoveryTasks[row.id] == nil,
                      workspace.active.contains(where: { $0.id == row.id && $0.pid == row.pid && $0.started == row.started })
                else { return }
                workspace.openDesktop(row, action: .restart)
            }
            Button("取消", role: .cancel) {}
        } message: { row in
            Text("请确认「\(row.name)」的任务已结束并保存工作。重启后将使用新连接，已有队列会重新核验。")
        }
        .task(id: workspace.recoveryRevision) { load() }
        .onChange(of: items.map(\.id)) { load() }
    }

    private func load() {
        rules.removeAll()
        unreadable.removeAll()
        for id in Set(items.map { RecoveryPlan.scope($0.id) } + [RecoveryPlan.global]) where RecoveryPlan.enabled(id) {
            do { rules[id] = try RecoveryPlan.load(id) }
            catch { unreadable.insert(id) }
        }
        for row in items { try? workspace.loadRecoveryLog(row.id) }
    }

    private func interval(_ title: String, _ seconds: Binding<Int>) -> some View {
        Picker(title, selection: seconds) {
            Text("手动").tag(0)
            ForEach([30, 60, 120, 300, 600, 900, 1800, 3600], id: \.self) { n in Text("每 \(n) 秒").tag(n) }
        }.onChange(of: seconds.wrappedValue) { workspace.refreshIfDue() }
    }

    private func instance(_ row: Instance) -> some View {
        let id = row.id
        let scope = RecoveryPlan.scope(id)
        let rule = rules[scope]
        let busy = workspace.recoveryTasks[id] != nil
        let recent = workspace.recoveryLog[id]?.first
        let label = rule?.options.mode.rawValue ?? (unreadable.contains(scope) ? "待迁移" : "关闭")
        let spare = workspace.choices(for: row, rule: rule?.thresholds ?? SwitchRule(), now: Date()).filter {
            $0.fit == .ready && (rule?.options.automaticPool != false || rule?.backups.contains($0.id) == true)
        }
        return GroupBox {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    Circle().fill(row.pid == nil ? Color.secondary : .green).frame(width: 8, height: 8)
                        .accessibilityLabel(workspace.desktopStatus(row))
                    Text(row.name).font(.headline).lineLimit(1).help(row.name)
                    Text("\(scope == id ? "独立" : "全局") · \(label)").font(.caption.weight(.medium))
                        .foregroundStyle(rule == nil ? Color.secondary : .accentColor)
                        .padding(.vertical, 3).padding(.horizontal, 8)
                        .background((rule == nil ? Color.secondary : .accentColor).opacity(0.10), in: Capsule())
                        .fixedSize()
                    Spacer(minLength: 0)
                    if workspace.activeCountdown.contains(id) {
                        Button("等任务结束") { workspace.deferActiveSwitch(row) }
                        Button("取消切号") { workspace.cancelRecovery(id) }
                    } else if busy { Button("停止派发") { workspace.cancelRecovery(id) } }
                    #if RECOVERY_TEST
                    if !busy {
                        Button("测试") {
                            if rule?.options.mode.sends != true { settings = row }
                            else if row.pid == nil { workspace.recoveryStatus[id] = "请先从测试版工作台打开此实例，再启动要测试的任务。" }
                            else { testing = row }
                        }.disabled(workspace.busy || workspace.occupied(row))
                        .help("仅本次忽略当前账号的额度阈值，真实切号并续跑。请先保存单会话或多会话恢复规则。")
                        #if LAYOUT_TEST
                        .background(LayoutProbe(name: "recovery-test-" + id))
                        #endif
                    }
                    #endif
                    Button("实例设置") { settings = row }.disabled(busy)
                    MoreActions(title: "实例恢复操作") {
                        Button("查看实例") { workspace.selection = id }
                        Button(row.accountId == nil ? "绑定账号…" : "切换账号…") { binding = row }
                            .disabled(!workspace.readyForSwitch(row))
                        Divider()
                        Button("检查会话…") { report = RecoveryReport(items: [row], history: false) }
                        Button("立即检查并按规则恢复") { workspace.scheduleRecovery(id) }
                            .disabled(rule == nil || busy || workspace.busy)
                        if recent?.intent == nil, let test = workspace.recoveryLog[id]?.dropFirst().first(where: {
                            $0.canParkTest && $0.intent?.automaticBinding == false
                        }) {
                            Button("取回暂停的测试队列") { workspace.restorePausedTest(id, batch: test.id) }
                                .disabled(rule == nil || busy || workspace.busy)
                                .help("放回测试队列，确认前不会发送。")
                        }
                        Button("关闭此实例的自动恢复", role: .destructive) { workspace.disableRecovery(id) }
                            .disabled(!RecoveryPlan.enabled(id))
                    }
                }
                HStack(spacing: 14) {
                    VStack(alignment: .leading, spacing: 5) {
                        Text(workspace.related(row)?.name ?? (row.hasLogin ? "登录待核对" : "未绑定账号"))
                            .lineLimit(1).truncationMode(.middle)
                        if let rule, rule.options.mode.sends {
                            Text("可用备用 \(spare.count) 个 · 最多并行 \(rule.limit) 条" +
                                 (rule.options.switchWhileRunning == true ? " · 允许运行中切号" : ""))
                                .font(.callout).foregroundStyle(.secondary)
                        }
                        if let rule, scope == id {
                            Text("触发阈值 \(rule.short)% / \(rule.week)%" + (rule.options.serialDirectory ? " · 同目录串行" : ""))
                                .font(.callout).foregroundStyle(.secondary)
                        }
                        if let recent, recent.switched, let old = workspace.library.first(where: { $0.id == recent.previous }) {
                            Text("上次换出 · \(old.name)").lineLimit(1).font(.callout).foregroundStyle(.secondary)
                        }
                        if !busy && recent == nil && workspace.recoveryStatus[id] == nil && !unreadable.contains(scope) {
                            Text(workspace.desktopStatus(row)).font(.callout).foregroundStyle(.secondary)
                        }
                    }
                    Spacer(minLength: 0)
                    if let limits = workspace.quotaInfo(row)?.limits {
                        QuotaPair(limits: limits)
                    } else {
                        Text(row.hasLogin ? "额度待刷新" : "绑定后显示额度").font(.callout).foregroundStyle(.secondary)
                    }
                }
                if busy || recent != nil || workspace.recoveryStatus[id] != nil || unreadable.contains(scope) {
                    Divider()
                    if let recent { BatchProgress(batch: recent) }
                    if !busy && recent?.intent == nil && row.pid != nil &&
                        workspace.pausedDesktop[id] == (try? RecoveryDesktop(row)) && workspace.pausedDesktop[id] != nil &&
                        workspace.accounts[id]?.activeQuitCompatible != true {
                        Button("重启实例以更新连接…") { restart = row }.disabled(workspace.busy || workspace.occupied(row))
                    }
                    if !busy, let recent, recent.intent != nil {
                        HStack {
                            if recent.blockedBy == "bridge_incompatible" {
                                Button("重启实例以更新连接…") { restart = row }
                                    .disabled(workspace.busy || workspace.occupied(row) || row.pid == nil)
                                    .help("请先保存工作并等待任务结束。仅重启此实例，已保存的队列会重新核验。")
                            } else if row.accountId != recent.previous && !recent.unconfirmed {
                                Button("用当前账号核验并继续") {
                                    workspace.confirmRecovery(row, batch: recent.id)
                                }.disabled(rule == nil || workspace.busy || row.pid == nil || workspace.occupied(row))
                                    .help("只核验尚未发送的原轮次。续跑将使用当前账号的额度。")
                            }
                            Button("放弃未发送的队列", role: .destructive) {
                                workspace.discardRecovery(id, batch: recent.id)
                            }.disabled(workspace.busy)
                        }
                    }
                    HStack {
                        if busy { ProgressView().controlSize(.small) }
                        let message = workspace.recoveryStatus[id] ?? recent?.result ?? (unreadable.contains(scope) ?
                            "请在设置 → 常规中迁移旧版规则" : workspace.desktopStatus(row))
                        Text(message).font(.callout).foregroundStyle(.secondary).lineLimit(2)
                            .fixedSize(horizontal: false, vertical: true).help(message)
                        Spacer()
                        if recent != nil {
                            Button(busy ? "本批进度" : "上次恢复") {
                                report = RecoveryReport(items: [row], history: true)
                            }.buttonStyle(.link).fixedSize()
                        }
                    }
                }
            }.padding(8)
        }
    }
}

struct RecoveryReport: Identifiable {
    let id = UUID()
    let items: [Instance]
    let history: Bool
}

struct RecoveryInspector: View {
    @ObservedObject var workspace: Workspace
    let report: RecoveryReport
    @State private var history: Bool
    @State private var logFilter: RecoveryLogFilter?

    init(workspace: Workspace, report: RecoveryReport) {
        self.workspace = workspace
        self.report = report
        _history = State(initialValue: report.history)
    }
    @Environment(\.dismiss) private var dismiss
    @State private var selected = ""
    @State private var scans = [String: [RecoveryTarget]]()
    @State private var problems = [String: String]()
    @State private var rules = [String: RecoveryPlan]()
    @State private var reading: RecoveryTarget?
    @State private var batchID: UUID?
    @State private var request = UUID()
    @State private var loading = false
    @State private var problem: String?

    var body: some View {
        let id = selected.isEmpty ? report.items[0].id : selected
        let item = workspace.active.first { $0.id == id } ?? report.items.first { $0.id == id } ?? report.items[0]
        let logs = workspace.recoveryLog[item.id] ?? []
        let batch = logs.first { $0.id == batchID } ?? logs.first
        let rows = history ? batch?.entries.map(\.target) ?? [] : scans[item.id] ?? []
        let projects = Dictionary(grouping: rows, by: \.cwd)
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Picker("查看内容", selection: $history) {
                    Text("检查会话").tag(false)
                    Text("恢复日志").tag(true)
                }.pickerStyle(.segmented).labelsHidden().fixedSize()
                .onChange(of: history) { request = UUID(); problem = nil }
                if report.items.count > 1 {
                    Picker("实例", selection: Binding(get: { item.id }, set: { selected = $0; batchID = nil })) {
                        ForEach(report.items) { row in
                            let count = history ? workspace.recoveryLog[row.id]?.count : scans[row.id]?.count
                            Text(row.name + (count.map { " · \($0)" } ?? "")).tag(row.id)
                        }
                    }.labelsHidden().frame(maxWidth: 156, alignment: .leading)
                } else { Text(item.name).foregroundStyle(.secondary).lineLimit(1) }
                Spacer()
                if loading { ProgressView().controlSize(.small) }
                if !history { Button("重新检查") { request = UUID() }.disabled(loading) }
                MoreActions(title: "实例与日志") {
                    Button(item.pid == nil ? "启动桌面版" : "定位窗口") { dismiss(); workspace.openDesktop(item) }
                        .disabled(workspace.busy || workspace.launching.contains(item.id) || workspace.state?.desktop == nil)
                    Button("本机日志") { logFilter = RecoveryLogFilter(item: item) }.disabled(logs.isEmpty)
                }
                Button("完成") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            if history, let batch {
                HStack {
                    Picker("批次", selection: Binding(get: { batch.id }, set: { batchID = $0 })) {
                        ForEach(logs) { log in Text(log.started.formatted(date: .abbreviated, time: .standard)).tag(log.id) }
                    }.fixedSize()
                    Spacer()
                    if batch.result == nil && batch.id == logs.first?.id && workspace.recoveryTasks[item.id] != nil {
                        Button("停止派发", role: .destructive) { workspace.cancelRecovery(item.id) }
                    }
                }
                HStack {
                    Text("\(projects.count) 个项目 · \(rows.count) 条会话").font(.callout)
                    Spacer()
                    if let previous = workspace.library.first(where: { $0.id == batch.previous }),
                       let incoming = workspace.library.first(where: { $0.id == batch.incoming }) {
                        Text("\(previous.name) → \(incoming.name)").lineLimit(1).truncationMode(.middle)
                            .font(.callout).foregroundStyle(.secondary)
                    }
                }
                BatchProgress(batch: batch)
                Text(batch.result ?? workspace.recoveryStatus[item.id] ?? "准备中").foregroundStyle(.secondary)
            } else if !history {
                Text("已检查 \(scans.count + problems.count)/\(report.items.count) 个实例 · \(projects.count) 个项目 · \(rows.count) 条会话")
                let quota = rows.filter { $0.canSend && rules[item.id]?.options.excludes($0) != true }.count
                let running = rows.filter { $0.state == "running" }.count
                let waiting = rows.filter { $0.state == "waiting" }.count
                Distribution(parts: [
                    .init("额度中断", quota, .orange), .init("执行中", running, .accentColor),
                    .init("等待交互", waiting, .purple), .init("其他", rows.count - quota - running - waiting, .secondary.opacity(0.5))
                ])
                Text("本次只检查，不换号或发送指令。").foregroundStyle(.secondary)
            }
            if let issue = problem ?? problems[item.id] { Text(issue).foregroundStyle(.orange) }
            List {
                ForEach(projects.keys.sorted(), id: \.self) { path in
                    Section {
                        ForEach(projects[path] ?? []) { row in
                            let entry = history ? batch?.entries.first { $0.id == row.id } : nil
                            HStack {
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(row.session.title).lineLimit(1)
                                    if let detail = entry?.detail, !detail.isEmpty {
                                        Text(detail).font(.callout).foregroundStyle(.secondary).lineLimit(2)
                                    }
                                }
                                Spacer()
                                if let entry, entry.phase.active, let start = entry.started {
                                    Text(start, style: .timer).monospacedDigit().foregroundStyle(.secondary).fixedSize()
                                }
                                Text(entry?.label ?? (rules[item.id]?.options.excludes(row) == true ? "已排除" : row.label))
                                    .font(.callout).foregroundStyle(.secondary)
                                Button("查看") { reading = row }.help("读取此实例的原会话")
                                if history {
                                    if item.pid != nil && row.desktop == true {
                                        Button("打开原会话") { open(row, in: item) }.fixedSize()
                                    }
                                    Button("日志") { logFilter = RecoveryLogFilter(item: item, thread: row.id) }
                                }
                            }.padding(.vertical, 5)
                        }
                    } header: {
                        HStack {
                            Text((path as NSString).abbreviatingWithTildeInPath).lineLimit(1).truncationMode(.middle).help(path)
                            Spacer()
                            if history {
                                Button("项目日志") { logFilter = RecoveryLogFilter(item: item, directory: path) }
                                    .buttonStyle(.link).fixedSize()
                            } else if let rule = rules[item.id], rule.options.mode.sends {
                                Button(rule.options.excluded.contains(path) ? "取消排除" : "排除此项目") {
                                    toggle(path, in: item, rule: rule)
                                }.disabled(workspace.recoveryTasks[item.id] != nil).buttonStyle(.link)
                            }
                        }
                    }
                }
            }.listStyle(.inset).overlay {
                if !loading && rows.isEmpty { Text(history ? "还没有恢复记录" : "没有可检查的桌面会话").foregroundStyle(.secondary) }
            }
        }.padding(20).frame(width: 662, height: 510)
        .sheet(item: $reading) { row in TranscriptView(item: item, session: row.session) }
        .sheet(item: $logFilter) { filter in RecoveryTimeline(workspace: workspace, scope: filter) }
        .task(id: request) { await review() }
    }

    private func open(_ row: RecoveryTarget, in item: Instance) {
        Task {
            do {
                var fields: [String: Any] = row.selection
                try RecoveryDesktop(item).pin(&fields)
                let input = try JSONSerialization.data(withJSONObject: fields)
                _ = try await Task.detached { try Runtime.call(["open-thread", item.id], input: input) }.value
                dismiss()
            } catch { problem = error.localizedDescription }
        }
    }

    private func toggle(_ path: String, in item: Instance, rule: RecoveryPlan) {
        do {
            var plan = rule, options = rule.options
            if !options.excluded.insert(path).inserted { options.excluded.remove(path) }
            plan.policy = options
            try plan.save(item.id)
            rules[item.id] = plan
            workspace.recoveryChanged(item.id)
            problem = nil
        } catch { problem = error.localizedDescription }
    }

    private func review() async {
        loading = true
        defer { loading = false }
        scans.removeAll()
        problems.removeAll()
        for item in report.items {
            if Task.isCancelled { return }
            do {
                try workspace.loadRecoveryLog(item.id)
                if history { continue }
                rules[item.id] = try? RecoveryPlan.load(item.id)
                guard item.hasLogin else { throw LaunchError(message: "请先绑定账号。") }
                if rules[item.id]?.options.mode.sends == true, item.pid != nil {
                    let desktop = try RecoveryDesktop(item)
                    scans[item.id] = try await RecoveryTarget.inspect(item.id, [], desktop: desktop, since: desktop.started)
                } else {
                    scans[item.id] = try await RecoveryTarget.preview(item.id, [], since: item.started ?? 1)
                }
            } catch { if Task.isCancelled { return }; problems[item.id] = error.localizedDescription }
        }
    }
}
