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

    private var totals: String {
        var result = RecoveryDisplay.Counts()
        for row in items {
            if let batch = workspace.recoveryLog[row.id]?.first {
                result.add(batch, dispatchFailed: workspace.dispatchFailed(batch))
            }
        }
        return result.summary
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            if !scoped { toolbar }
            board
        }
    }

    private var toolbar: some View {
        HStack(spacing: 10) {
            Text("会话恢复").font(.system(size: 26, weight: .bold)).frame(height: 35)
                #if LAYOUT_TEST
                .background(LayoutProbe(name: "restore-title"))
                #endif
            Spacer(minLength: 0)
            if let openManual {
                Button("手动恢复", action: openManual).buttonStyle(.plain).foregroundStyle(DockInk.blue)
                    .padding(.trailing, 8).fixedSize()
            }
            Button(history ? "收起日志" : "恢复日志", systemImage: "clock.arrow.circlepath") { history.toggle() }
                .buttonStyle(DockButton()).fixedSize()
            if checking.isEmpty {
                Button("检查全部", systemImage: "checkmark") { start(items) }
                    .buttonStyle(DockButton(kind: .main)).fixedSize()
                    .help("只检查各实例的会话，不会切换账号或发送消息")
            } else {
                ProgressView().controlSize(.small)
                Text("待检查 \(checking.count)").font(.callout).fixedSize()
            }
        }
    }

    private var board: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if scoped { scopedBanner.id("rules") } else { banner.id("rules") }
                    if showPool { pool }
                    if let editor, let target = editor == RecoveryPlan.global ? item : items.first(where: { $0.id == editor }) {
                        RecoverySettings(workspace: workspace, item: target, selected: [],
                                         global: editor == RecoveryPlan.global, onClose: { self.editor = nil })
                            .id(editor)
                            .disabled(editor != RecoveryPlan.global && workspace.recoveryTasks[editor] != nil)
                    }
                    header.padding(.top, scoped ? 6 : 16)
                    if history { RecoveryHistory(workspace: workspace, items: items) }
                    list(proxy)
                }.padding(.trailing, 3).padding(.bottom, 8)
            }.onGeometryChange(for: CGSize.self) { $0.size } action: { viewport = $0 }
        }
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
        let mode = plan?.options.mode.rawValue ?? (loadIssues[scope] == nil ? "已关闭" : "待迁移")
        return HStack(spacing:18) {
            Image(systemName:"arrow.counterclockwise").font(.title2).foregroundStyle(DockInk.blue)
                .frame(width:48,height:48).background(DockInk.tint,in:RoundedRectangle(cornerRadius:12))
            VStack(alignment:.leading,spacing:10) {
                HStack(spacing:12) {
                    Text("自动恢复").font(.system(size:16,weight:.bold))
                    Text(mode).fontWeight(.semibold).foregroundStyle(DockInk.green)
                    Text(scope == item.id ? "独立规则" : "跟随全局规则").foregroundStyle(DockInk.muted)
                }
                if let plan {
                    Text("5 小时剩余 ≤ \(plan.short)% 或本周剩余 ≤ \(plan.week)% 时触发。").foregroundStyle(DockInk.muted)
                } else {
                    Text(loadIssues[scope] ?? "可为「\(item.name)」单独设置恢复条件。").foregroundStyle(DockInk.muted)
                }
            }
            Spacer(minLength:0)
            Button(editor == nil ? "实例规则" : "收起设置",systemImage:"slider.horizontal.3") {
                editor = editor == nil ? item.id : nil
            }.buttonStyle(DockButton())
        }.padding(22).frame(minHeight:108).dockPanel()
    }

    private var banner: some View {
        let plan = rules[RecoveryPlan.global]
        let mode = plan?.options.mode.rawValue ?? (loadIssues[RecoveryPlan.global] == nil ? "已关闭" : "待迁移")
        return HStack(spacing: 14) {
            if viewport.width >= 490 {
                Image(systemName: "arrow.counterclockwise").font(.title2.weight(.medium))
                    .foregroundStyle(DockInk.blue).frame(width: 42, height: 42)
                    .background(DockInk.tint, in: RoundedRectangle(cornerRadius: 11))
            }
            VStack(alignment: .leading, spacing: 7) {
                HStack(spacing: 10) {
                    Text("全局自动恢复").font(.system(size: 16, weight: .bold)).foregroundStyle(DockInk.text)
                    Text(mode).font(.caption.bold()).foregroundStyle(DockInk.blue)
                        .padding(.horizontal, 8).padding(.vertical, 3)
                        .background(DockInk.tint, in: RoundedRectangle(cornerRadius: 5))
                }.fixedSize()
                if let plan {
                    Text("5 小时剩余 ≤ \(plan.short)% 或本周剩余 ≤ \(plan.week)% 时触发")
                } else {
                    Text(loadIssues[RecoveryPlan.global] ?? "每个实例都可以单独设置恢复规则。")
                }
            }.font(.system(size: 13)).foregroundStyle(DockInk.muted).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            Button(showPool ? "收起账号" : "\(workspace.pool.count) 个备用账号") { showPool.toggle() }
                .buttonStyle(.plain).font(.system(size: 13, weight: .semibold)).foregroundStyle(DockInk.blue).fixedSize()
            Button(editor == RecoveryPlan.global ? "收起设置" : "全局设置", systemImage: "slider.horizontal.3") {
                editor = editor == RecoveryPlan.global ? nil : RecoveryPlan.global
            }.buttonStyle(DockButton()).fixedSize()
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
                Text("未绑定账号").font(.headline)
                Spacer()
                Button("刷新额度") { workspace.enqueue(workspace.refreshTargets) }
                    .disabled(workspace.state?.cli == nil || workspace.refreshTargets.isEmpty)
                Button("前往账号库") { workspace.selection = "library" }
            }
            if workspace.pool.isEmpty { Text("请先在账号库授权备用账号。").foregroundStyle(.secondary) }
            ForEach(workspace.pool) { account in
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
        HStack(spacing: 10) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) { heading; summary }.fixedSize()
                VStack(alignment: .leading, spacing: 3) { heading; summary }
            }
            Spacer(minLength: 0)
            if scoped {
                Button(history ? "收起日志" : "实例日志", systemImage: "clock.arrow.circlepath") { history.toggle() }
                    .buttonStyle(DockButton()).fixedSize()
                if !checking.isEmpty { ProgressView().controlSize(.small) }
            }
        }
    }

    private var heading: some View { Text(scoped ? "本批进度" : "全部实例 · \(items.count)").font(.system(size:16,weight:.bold)).fixedSize() }
    private var summary: some View {
        Text(totals).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            .help("各实例最新一批会话的恢复结果")
    }

    private func list(_ proxy: ScrollViewProxy) -> some View {
        VStack(spacing: 10) {
            ForEach(items) { row in
                let id = row.id
                let scope = RecoveryPlan.scope(id)
                let rule = rules[scope]
                let display = workspace.recoveryDisplay(row, rule: rule, unreadable: loadIssues[scope] != nil)
                let issue = loadIssues[id]
                // Reserve space for each collapsed instance before expanding a failed batch.
                let roomForDetails = viewport.width >= 620 && viewport.height >= 390 + CGFloat(items.count) * 70
                let autoShow = scoped || roomForDetails && display.tone == .failure && items.count <= 4 &&
                    (workspace.recoveryLog[id]?.first?.entries.count ?? 0) <= 3
                RecoveryInstanceRow(workspace: workspace, item: row, rule: rule, independent: scope == id,
                                    display: issue.map { .init(.attention, "读取失败", $0) } ?? display,
                                    expanded: Binding(get: { expanded[id] ?? autoShow }, set: { expanded[id] = $0 }),
                                    result: results[id], checking: checking.contains(id), scanBusy: !checking.isEmpty,
                                    check: { start([row]) }, clear: { results[id] = nil },
                                    edit: {
                                        editor = editor == id ? nil : id
                                        if editor != nil { proxy.scrollTo("rules", anchor: .top) }
                                    })
                    .dockPanel()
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
