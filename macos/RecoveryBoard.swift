import SwiftUI

struct RecoveryBoard: View {
    @ObservedObject var workspace: Workspace
    let items: [Instance]
    let item: Instance
    var scoped = false
    var openManual: (() -> Void)?
    @State private var editor: String?
    @State private var showPool = false
    @State private var history = false
    @State private var viewport = CGSize.zero
    @State private var expanded = [String: Bool]()
    @State private var rules = [String: RecoveryPlan]()
    @State private var loadIssues = [String: String]()
    @State private var scan: RecoveryScan?
    @State private var results = [String: RecoveryCheck]()
    @State private var checking = Set<String>()

    private var batches: [RecoveryBatch] { items.compactMap { workspace.recoveryLog[$0.id]?.first } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !scoped { toolbar.padding(.bottom, 27) }
            board
            footer.padding(.top, 8)
        }
        .sheet(isPresented: $history) {
            VStack(spacing: 16) {
                HStack {
                    Text("恢复日志").font(.system(size: 20, weight: .bold))
                    Spacer()
                    Button { history = false } label: { Image(systemName: "xmark") }
                        .buttonStyle(.plain).accessibilityLabel("关闭")
                }
                Divider()
                ScrollView { RecoveryHistory(workspace: workspace, items: items) }
                Divider()
                HStack {
                    Button("导出诊断") { workspace.exportDiagnostics() }.buttonStyle(DockButton())
                    Spacer()
                    Button("完成") { history = false }.buttonStyle(DockButton(kind: .main, width: 102))
                        .keyboardShortcut(.defaultAction)
                }
            }.padding(24).frame(width: 710, height: 540).background(DockInk.panel)
        }
        .sheet(isPresented: Binding(get: { editor != nil }, set: { if !$0 { editor = nil } })) {
            if let editor, let target = editor == RecoveryPlan.global ? item : items.first(where: { $0.id == editor }) {
                RecoverySettings(workspace: workspace, item: target, selected: [], global: editor == RecoveryPlan.global)
            }
        }
    }

    private var footer: some View {
        HStack(spacing: 7) {
            Image(systemName: scoped ? "checkmark.shield" : "info.circle")
                .foregroundStyle(scoped ? DockInk.green : DockInk.muted)
            if scoped {
                Text("恢复操作仅适用于「\(item.name)」，不会向未确认的会话重复发送指令。")
            } else {
                Text("检查操作只读取会话状态。自动恢复默认关闭。")
            }
            Spacer(minLength: 0)
            Button {
                if scoped { workspace.detailTab = 1 } else { workspace.selection = "activities" }
            } label: {
                HStack(spacing: 7) {
                    Text(scoped ? "最近会话" : "全部任务记录").font(.system(size: 13, weight: .medium))
                    Image(systemName: "chevron.right").font(.system(size: 10))
                }
            }.buttonStyle(.plain).foregroundStyle(DockInk.blue).fixedSize()
        }.font(.system(size: 12)).foregroundStyle(DockInk.muted).frame(minHeight: scoped ? 40 : 24)
    }

    private var toolbar: some View {
        HStack(spacing: 10) {
            Text("会话恢复").font(.system(size: 26, weight: .bold)).frame(height: 35)
                #if LAYOUT_TEST
                .background(LayoutProbe(name: "restore-title"))
                #endif
            Spacer(minLength: 0)
            Button("恢复日志", systemImage: "clock.arrow.circlepath") { history = true }
                .buttonStyle(DockButton(width: 116)).fixedSize()
            if checking.isEmpty {
                Button("检查全部", systemImage: "checkmark") { start(items) }
                    .buttonStyle(DockButton(kind: .main, width: 116)).fixedSize()
                    .contextMenu { if let openManual { Button("手动恢复", action: openManual) } }
                    .help("只检查各实例的会话，不会切换账号或发送消息")
            } else {
                ProgressView().controlSize(.small)
                Text("待检查 \(checking.count)").font(.callout).fixedSize()
            }
        }
    }

    private var board: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if scoped {
                    scopedBanner.padding(.bottom, 27)
                } else {
                    banner
                    if showPool { pool.padding(.top, 12) }
                    header.padding(.top, 26).padding(.bottom, 19)
                }
                list
            }
        }.onGeometryChange(for: CGSize.self) { $0.size } action: { viewport = $0 }
        .task(id: workspace.recoveryRevision) { load() }
        .onChange(of: items.map(\.id)) {
            load()
            let ids = Set(items.map(\.id))
            results = results.filter { ids.contains($0.key) }
            if let editor, editor != RecoveryPlan.global && !ids.contains(editor) { self.editor = nil }
        }
        .task(id: scan?.id) {
            guard let scan else { return }
            await check(scan)
        }
    }

    private var scopedBanner: some View {
        let scope = RecoveryPlan.scope(item.id)
        let plan = rules[scope]
        let mode = plan?.options.mode.badgeTitle ?? (loadIssues[scope] == nil ? "已关闭" : "待迁移")
        return HStack(spacing:20) {
            Image(systemName:"arrow.counterclockwise").font(.title2).foregroundStyle(DockInk.blue)
                .frame(width:48,height:48).background(DockInk.tint,in:RoundedRectangle(cornerRadius:12))
            VStack(alignment:.leading,spacing:16) {
                HStack(spacing:12) {
                    Text("自动恢复").font(.system(size:16,weight:.bold))
                    RecoveryBadge(mode, active: plan?.options.mode.sends == true).padding(.trailing, 16)
                    Text(scope == item.id ? "独立规则" : "跟随全局").font(.system(size:12)).foregroundStyle(DockInk.muted)
                }
                if let plan {
                    let suffix = plan.options.mode == .multi ? "时，最多并行恢复 \(plan.limit) 条会话。" :
                        (plan.options.mode == .notify ? "时提醒，当前不会自动切换账号。" : "时触发。")
                    Text("5 小时剩余 ≤ \(plan.short)% 或本周剩余 ≤ \(plan.week)% " + suffix).foregroundStyle(DockInk.muted)
                } else {
                    Text(loadIssues[scope] ?? "可为「\(item.name)」单独设置恢复条件。").foregroundStyle(DockInk.muted)
                }
            }
            Spacer(minLength:0)
            Button("实例规则", systemImage: "slider.horizontal.3") { editor = item.id }
                .buttonStyle(DockButton(width: 132))
        }.font(.system(size: 13)).padding(.horizontal, 22).padding(.vertical, 12).frame(minHeight: 110).dockPanel()
    }

    private var banner: some View {
        let plan = rules[RecoveryPlan.global]
        let mode = plan?.options.mode.badgeTitle ?? (loadIssues[RecoveryPlan.global] == nil ? "已关闭" : "待迁移")
        return HStack(spacing: 14) {
            if viewport.width >= 490 {
                Image(systemName: "arrow.counterclockwise").font(.title2.weight(.medium))
                    .foregroundStyle(DockInk.blue).frame(width: 42, height: 42)
                    .background(DockInk.tint, in: RoundedRectangle(cornerRadius: 11))
            }
            VStack(alignment: .leading, spacing: 7) {
                HStack(spacing: 10) {
                    Text("全局自动恢复").font(.system(size: 15, weight: .bold)).foregroundStyle(DockInk.text)
                    Text(mode).font(.caption.bold()).foregroundStyle(DockInk.blue)
                        .padding(.horizontal, 8).padding(.vertical, 3)
                        .background(DockInk.tint, in: RoundedRectangle(cornerRadius: 5))
                }.fixedSize()
                if let plan {
                    Text("5 小时剩余 ≤ \(plan.short)% 或本周剩余 ≤ \(plan.week)% " + (plan.options.mode == .notify ? "时提醒" : "时触发"))
                } else {
                    Text(loadIssues[RecoveryPlan.global] ?? "每个实例都可以单独设置恢复规则。")
                }
            }.font(.system(size: 13)).foregroundStyle(DockInk.muted).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            Button(showPool ? "收起账号" : "\(workspace.authorizedPool.count) 个备用账号") { showPool.toggle() }
                .buttonStyle(.plain).font(.system(size: 13, weight: .semibold)).foregroundStyle(DockInk.blue).fixedSize()
                .padding(.trailing, viewport.width >= 800 ? 42 : 0)
                .contextMenu { if let openManual { Button("手动恢复", action: openManual) } }
            Button("全局设置", systemImage: "slider.horizontal.3") {
                editor = RecoveryPlan.global
            }.buttonStyle(DockButton(width: 116)).fixedSize()
            #if LAYOUT_TEST
            .background(LayoutProbe(name: "recovery-settings"))
            #endif
        }
        .padding(.horizontal, 18).padding(.vertical, 12).frame(minHeight: 84).dockPanel()
        #if LAYOUT_TEST
        .background(LayoutProbe(name: "recovery-banner"))
        #endif
    }

    private var pool: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("备用账号").font(.headline)
                Spacer()
                if let openManual { Button("手动恢复", action: openManual) }
                Button("刷新额度") { workspace.enqueue(workspace.refreshTargets) }
                    .disabled(workspace.state?.cli == nil || workspace.refreshTargets.isEmpty)
                Button("前往账号库") { workspace.selection = "library" }
            }
            if workspace.authorizedPool.isEmpty { Text("请先在账号库授权备用账号。").foregroundStyle(.secondary) }
            ForEach(workspace.authorizedPool) { account in
                HStack {
                    Text(account.name).lineLimit(1).truncationMode(.middle)
                    Spacer()
                    if account.options.flagged { Text("已标记为降智") }
                    if let limits = workspace.quotaInfo(account)?.limits {
                        Text("5 小时 \(percent(limits.short)) · 本周 \(percent(limits.week))").monospacedDigit()
                    } else { Text(account.hasLogin ? "额度待刷新" : "未授权") }
                }.foregroundStyle(.secondary)
            }
        }.font(.callout).padding(12).background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 10))
    }

    private var header: some View {
        let latest = batches
        var counts = RecoveryDisplay.Counts()
        for batch in latest { counts.add(batch, dispatchFailed: workspace.dispatchFailed(batch)) }
        let projects = Set(latest.flatMap { $0.entries.map(\.target.project) }).count
        let groups = [
            ("执行中", counts.running, DockInk.blue), ("排队", counts.pending, DockInk.muted),
            ("等待交互", counts.waiting, DockInk.orange), ("本轮完成", counts.resumed - counts.running, DockInk.green),
            ("待核对", counts.uncertain, DockInk.orange), ("失败", counts.failed, Color.red),
            ("已停止", counts.stopped, DockInk.muted), ("已跳过", counts.skipped, DockInk.muted)
        ].filter { $0.1 > 0 }
        return HStack(spacing: 12) {
            Text("全部实例").font(.system(size: 16, weight: .bold)).foregroundStyle(DockInk.ink)
            Text("\(projects) 个项目   ·   \(counts.total) 条会话").fixedSize().help(counts.summary)
            Spacer(minLength: 0)
            if viewport.width > 730 {
                HStack(spacing: viewport.width > 920 ? 32 : 12) {
                    ForEach(groups, id: \.0) { group in
                        HStack(spacing: 7) {
                            Circle().frame(width: 7, height: 7)
                            Text("\(group.0) \(group.1)")
                        }.foregroundStyle(group.2)
                    }
                }.lineLimit(1).padding(.trailing, 24).help(counts.summary)
            }
        }.font(.system(size: 12)).foregroundStyle(DockInk.muted).frame(minHeight: 23)
    }

    private var list: some View {
        let first = items.first { workspace.recoveryLog[$0.id]?.first != nil }?.id
        return VStack(spacing: 14) {
            ForEach(items) { row in
                let id = row.id
                let scope = RecoveryPlan.scope(id)
                let rule = rules[scope]
                let display = workspace.recoveryDisplay(row, rule: rule, unreadable: loadIssues[scope] != nil)
                let issue = loadIssues[id]
                let autoShow = scoped || viewport.width >= 740 && id == first
                RecoveryInstanceRow(workspace: workspace, item: row, rule: rule, independent: scope == id, scoped: scoped,
                                    display: issue.map { .init(.attention, "读取失败", $0) } ?? display,
                                    expanded: Binding(get: { expanded[id] ?? autoShow }, set: { expanded[id] = $0 }),
                                    result: results[id], checking: checking.contains(id), scanBusy: !checking.isEmpty,
                                    check: { start([row]) }, clear: { results[id] = nil },
                                    edit: { editor = id })
            }
        }
    }

    private func load() {
        var loaded = [String: RecoveryPlan](), issues = [String: String]()
        for scope in Set(items.map { RecoveryPlan.scope($0.id) } + [RecoveryPlan.global]) where RecoveryPlan.enabled(scope) {
            do { loaded[scope] = try RecoveryPlan.load(scope) }
            catch { issues[scope] = "请在设置的常规页迁移旧规则" }
        }
        for row in items {
            do { try workspace.loadRecoveryLog(row.id) }
            catch { issues[row.id] = "无法读取恢复记录，请先核对原会话" }
        }
        rules = loaded
        loadIssues = issues
    }

    private func start(_ rows: [Instance]) {
        guard checking.isEmpty else { return }
        checking = Set(rows.map(\.id))
        for row in rows { results[row.id] = nil }
        if rows.count == 1 { expanded[rows[0].id] = true }
        scan = RecoveryScan(items: rows)
    }

    // A read-only inspection never schedules recovery or overwrites the last batch.
    private func check(_ request: RecoveryScan) async {
        for row in request.items {
            guard !Task.isCancelled, scan?.id == request.id else { return }
            let result: RecoveryCheck
            do {
                guard row.hasLogin else { throw LaunchError(message: "请先绑定已授权的账号") }
                let found: [RecoveryTarget]
                if rules[RecoveryPlan.scope(row.id)]?.options.mode.sends == true, row.pid != nil {
                    let desktop = try RecoveryDesktop(row)
                    found = try await RecoveryTarget.inspect(row.id, [], desktop: desktop, since: desktop.started)
                } else {
                    found = try await RecoveryTarget.preview(row.id, [], since: row.started ?? 1)
                }
                result = RecoveryCheck(rows: found)
            } catch { result = RecoveryCheck(rows: [], problem: error.localizedDescription) }
            guard !Task.isCancelled, scan?.id == request.id else { return }
            if let current = workspace.active.first(where: { $0.id == row.id }),
               current.binding == row.binding, current.pid == row.pid, current.started == row.started {
                results[row.id] = result
            }
            checking.remove(row.id)
        }
        scan = nil
    }
}

private struct RecoveryScan: Identifiable {
    let id = UUID()
    let items: [Instance]
}

struct RecoveryCheck {
    let rows: [RecoveryTarget]
    var problem: String?
    var summary: String {
        if let problem { return "检查失败 · " + problem }
        if rows.isEmpty { return "未发现可检查的会话" }
        let running = rows.filter { $0.state == "running" }.count
        let quota = rows.filter { $0.state == "quota" }.count
        let waiting = rows.filter { $0.state == "waiting" }.count
        return "\(rows.count) 条会话 · \(running) 执行中 · \(quota) 额度中断 · \(waiting) 等待交互"
    }
}
