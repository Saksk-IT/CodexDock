import SwiftUI
import UniformTypeIdentifiers

struct SessionView: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    @State private var page: History?
    @State private var reading: Session?
    @State private var query = ""
    @State private var loading = false
    @State private var error: String?
    @State private var marked: Set<String> = []
    @State private var review = false
    @State private var automatic = false
    @State private var targets: [Session] = []
    @State private var switching: Session?
    @State private var status = 0

    private var matching: [Session] {
        (page?.threads ?? []).filter { row in
            if status == 1 && !row.isActive { return false }
            if status == 2 && row.isActive { return false }
            return query.isEmpty || row.title.localizedCaseInsensitiveContains(query) ||
                (row.cwd ?? "").localizedCaseInsensitiveContains(query)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            let hasRows = page?.threads.isEmpty == false
            let enabled = RecoveryPlan.enabled(item.id)
            let recovering = workspace.recoveryTasks[item.id] != nil
            HStack(spacing: 8) {
                TextField("搜索已加载的会话或项目", text: $query).textFieldStyle(.roundedBorder)
                    .disabled(!hasRows)
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "restore-search"))
                    #endif
                Picker("会话状态", selection: $status) {
                    Text("全部会话").tag(0)
                    Text("进行中").tag(1)
                    Text("其他会话").tag(2)
                }.labelsHidden().fixedSize().disabled(!hasRows)
                Button { Task { await load() } } label: { Image(systemName: "arrow.clockwise") }
                    .disabled(loading || workspace.state?.cli == nil).help("重新载入").accessibilityLabel("重新载入")
                MoreActions(title: "更多会话操作与自动恢复设置") {
                    Button("在终端选择会话…") { workspace.run(["terminal-resume", item.id]) }
                        .disabled(workspace.state?.cli == nil)
                    Divider()
                    Button(marked.isEmpty ? "自动恢复设置…" : "为选中会话配置自动恢复…") { automatic = true }
                        .disabled(loading || recovering)
                    if enabled {
                        Button("立即检查并按规则恢复") { workspace.scheduleRecovery(item.id) }
                            .disabled(workspace.jobs[item.id] != nil)
                        Button("关闭自动恢复", role: .destructive) { workspace.disableRecovery(item.id) }
                    }
                }
            }
            if hasRows || enabled {
                HStack(spacing: 10) {
                    if hasRows {
                        let count = min(SharedCore.manualLimit, matching.filter { !$0.isActive }.count)
                        Button(marked.isEmpty ? (count == 0 ? "暂无可选会话" : "选前 \(count) 条") : "取消选择") {
                            marked = marked.isEmpty ? Set(matching.filter { !$0.isActive }.prefix(SharedCore.manualLimit).map(\.id)) : []
                        }.buttonStyle(.link).disabled(marked.isEmpty && count == 0)
                        #if LAYOUT_TEST
                        .background(LayoutProbe(name: "restore-select"))
                        #endif
                    }
                    if loading || recovering { ProgressView().controlSize(.small) }
                    if enabled {
                        let text = workspace.recoveryStatus[item.id] ?? "已启用自动恢复"
                        Text(text).font(.callout).foregroundStyle(.secondary).lineLimit(1).help(text)
                    }
                    Spacer(minLength: 0)
                    if recovering {
                        Button("停止派发") { workspace.cancelRecovery(item.id) }
                            .help("停止发送后续指令，原桌面已接收的任务继续执行")
                    }
                    if !marked.isEmpty {
                        Button("检查并恢复 \(marked.count) 条") {
                            targets = matching.filter { marked.contains($0.id) }
                            review = true
                        }.buttonStyle(.borderedProminent).disabled(loading || recovering)
                    }
                }
            }
            if let error, hasRows { Text(error).foregroundStyle(.orange) }
            if matching.isEmpty {
                if loading || (page == nil && error == nil) {
                    ProgressView("正在读取会话…").frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if let error, !hasRows {
                    ContentUnavailableView("无法读取会话", systemImage: "exclamationmark.bubble", description: Text(error))
                } else if hasRows {
                    ContentUnavailableView {
                        Label("没有匹配的会话", systemImage: "magnifyingglass")
                    } actions: {
                        Button("清除筛选") { status = 0; query = "" }
                    }
                } else {
                    ContentUnavailableView("还没有会话", systemImage: "bubble.left.and.bubble.right",
                        description: Text("在这个实例的桌面版或 CLI 开始对话后，点“重新载入”。"))
                }
            } else {
                List(matching) { row in
                    HStack {
                        Toggle(row.title, isOn: Binding(
                            get: { marked.contains(row.id) },
                            set: { on in
                                if on { marked.insert(row.id) } else { marked.remove(row.id) }
                            }
                        )).labelsHidden().toggleStyle(.checkbox)
                            .disabled(row.isActive || (marked.count >= SharedCore.manualLimit && !marked.contains(row.id)))
                        VStack(alignment: .leading, spacing: 6) {
                            Text(row.title).font(.headline).lineLimit(2).help(row.title)
                            if let path = row.cwd {
                                Text((path as NSString).abbreviatingWithTildeInPath)
                                    .lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary).help(path)
                            }
                            if let time = row.updated {
                                Text(Date(timeIntervalSince1970: time).formatted()).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                        Spacer()
                        if row.isActive {
                            Text(row.stateLabel).foregroundStyle(row.isWaiting ? Color.orange : Color.green)
                        }
                        Button("查看") { reading = row }
                        Menu("恢复") {
                            Button("在原项目恢复") { workspace.run(["terminal-resume", item.id, row.id]) }
                            Button("在当前实例项目恢复") { workspace.run(["terminal-resume-here", item.id, row.id]) }
                            Divider()
                            Button("互换账号并在原项目恢复…") { switching = row }
                        }.fixedSize().disabled(row.isActive)
                    }.padding(.vertical, 6)
                }.listStyle(.plain).scrollContentBackground(.hidden)
            }
            if let cursor = page?.cursor {
                Button("载入更多") { Task { await load(cursor) } }.disabled(loading)
            }
        }
        #if LAYOUT_TEST
        .task {
            page = History(threads: item.hasLogin ? [
                Session(id: "thread-1", title: "继续完成测试文档的修复与回归验证", cwd: "/example/project", status: "idle", updated: 1700000000),
                Session(id: "thread-2", title: "核对较长的项目标题是否会影响右侧的查看和恢复按钮", cwd: "/example/design", status: "active", updated: 1700000001)
            ] : [], cursor: nil)
        }
        #else
        .task { await load() }
        #endif
        .onChange(of: query) { marked.removeAll() }
        .onChange(of: status) { marked.removeAll() }
        .sheet(isPresented: $automatic) {
            RecoverySettings(workspace: workspace, item: item, selected: matching.filter { marked.contains($0.id) })
        }
        .sheet(isPresented: $review, onDismiss: { marked.removeAll() }) {
            RecoveryReview(workspace: workspace, item: item, sessions: targets)
        }
        .sheet(item: $switching) { selected in
            SwitchView(workspace: workspace, item: item, resume: selected)
        }
        .sheet(item: $reading) { selected in
            TranscriptView(item: item, session: selected)
        }
    }

    private func load(_ cursor: String? = nil) async {
        guard !loading else { return }
        guard workspace.state?.cli != nil else { error = "请先在设置中选择 Codex CLI。"; return }
        loading = true
        error = nil
        defer { loading = false }
        do {
            let input = try JSONEncoder().encode(["cursor": cursor])
            let id = item.id
            var next = try await Task.detached {
                try JSONDecoder().decode(History.self, from: Runtime.call(["threads", id], input: input))
            }.value
            var seen = Set<String>()
            let old = cursor == nil ? [] : (page?.threads ?? [])
            next.threads = (old + next.threads).filter { seen.insert($0.id).inserted }
            if cursor == nil { marked.removeAll() }
            page = next
        } catch { self.error = error.localizedDescription }
    }
}

private struct Transcript: Decodable {
    struct Line: Decodable { let role, text: String }
    struct Turn: Decodable {
        let id, status: String?
        let messages: [Line]
    }
    let turns: [Turn]
    let cursor: String?
}

struct TranscriptView: View {
    let item: Instance
    let session: Session
    @Environment(\.dismiss) private var dismiss
    @State private var turns: [Transcript.Turn] = []
    @State private var loaded = false
    @State private var cursor: String?
    @State private var error: String?
    @State private var loading = false
    @State private var control = JobControl()

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(session.title).font(.title2.bold()).lineLimit(2)
            Text("从新到旧显示消息和项目内的绘图预览，每条文字最多 10,000 个字符。")
                .foregroundStyle(.secondary)
            Divider()
            if let error { Text(error).foregroundStyle(.orange) }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 16) {
                    ForEach(turns.indices, id: \.self) { i in
                        section(turns[i])
                        Divider()
                    }
                    if turns.isEmpty && error == nil {
                        if !loaded || loading { ProgressView("正在读取会话记录…").frame(maxWidth: .infinity) }
                        else { Text("暂无文字记录").foregroundStyle(.secondary) }
                    }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }
            HStack {
                if loading && !turns.isEmpty { ProgressView().controlSize(.small) }
                if cursor != nil || error != nil {
                    Button(error == nil ? "更早记录" : "重试") { Task { await load() } }.disabled(loading)
                }
                Spacer()
                Button("完成") { dismiss() }.keyboardShortcut(.defaultAction)
            }
        }.padding(24).frame(width: 680, height: 470)
        .task { await load() }
        .onDisappear { control.cancel() }
    }

    private func section(_ turn: Transcript.Turn) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            if let status = turn.status {
                let labels = ["completed": "已完成", "interrupted": "已中断", "failed": "失败", "inProgress": "进行中"]
                Text(labels[status] ?? status).font(.caption).foregroundStyle(.secondary)
            }
            ForEach(turn.messages.indices, id: \.self) { j in
                let message = turn.messages[j]
                Text(message.role == "user" ? "你" : "Codex").font(.headline).foregroundStyle(Color.accentColor)
                if message.role == "assistant" {
                    TranscriptDrawing(text: message.text, project: session.cwd)
                }
                Text(message.text).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            }
        }
    }

    private func load() async {
        guard !loading else { return }
        loading = true
        defer { loading = false }
        error = nil
        do {
            let input = try JSONEncoder().encode(["id": session.id, "cursor": cursor])
            let id = item.id
            let job = JobControl()
            control = job
            let result = try await Task.detached {
                try JSONDecoder().decode(Transcript.self, from: Runtime.call(["turns", id], input: input, control: job))
            }.value
            loaded = true
            turns += result.turns
            cursor = result.cursor
        } catch { self.error = error.localizedDescription }
    }
}

struct ActivitiesView: View {
    @ObservedObject var workspace: Workspace
    @State private var search = ""
    @State private var filter = 0
    @State private var saving = false
    @State private var clearing = false

    private var matching: [Activity] {
        workspace.activities.filter { !$0.isTest && $0.matches(search, filter: filter) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text("任务记录").font(.largeTitle.bold())
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "activities-title"))
                    #endif
                Spacer()
                Button("会话总览") { workspace.selection = "sessions" }.help("查看 CLI 和桌面版的对话")
                MoreActions(title: "任务记录操作") {
                    Button("导出诊断…", action: diagnostics)
                    Button("清空记录…", role: .destructive) { clearing = true }.disabled(workspace.activities.isEmpty)
                }
            }
            Toggle("在这台 Mac 上保留最近的账号任务回复", isOn: Binding(
                get: { workspace.rememberReplies }, set: { _ in saving = true }
            )).confirmationDialog(workspace.rememberReplies ? "关闭保存并删除已存档的回复？" : "在本机保存任务回复？",
                                  isPresented: $saving, titleVisibility: .visible) {
                Button(workspace.rememberReplies ? "关闭并删除" : "允许保存") {
                    workspace.setHistory(!workspace.rememberReplies)
                }
            } message: {
                Text("账号测智等任务的名称、时间、模型和回复会以明文保存在本机，最多 100 条、4 MB。关闭后删除存档，仅保留本次运行的记录。终端与桌面对话不会写入这里。")
            }
            HStack {
                Picker("任务分区", selection: $workspace.showTests) {
                    Text("测智批次").tag(true)
                    Text("其他记录").tag(false)
                }.labelsHidden().pickerStyle(.segmented).fixedSize()
                TextField("搜索账号、任务或回复", text: $search).textFieldStyle(.roundedBorder)
                Picker("记录类型", selection: $filter) {
                    Text("全部记录").tag(0)
                    Text("有回复").tag(1)
                    Text("失败").tag(2)
                }.labelsHidden().fixedSize()
            }
            let queue = workspace.batch.filter { ($0.action == "test") == workspace.showTests }
            if !queue.isEmpty {
                Button("取消此页排队的 \(queue.count) 个任务") { for task in queue { workspace.cancel(task.id) } }
            }
            if workspace.showTests {
                let tasks = Array(workspace.executing.values) + workspace.batch
                let runs = TestRun.collect(workspace.activities, pending: tasks).filter { run in
                    run.events.contains { $0.matches(search, filter: filter) } ||
                    (filter == 0 && run.pending.contains { search.isEmpty || $0.label.localizedCaseInsensitiveContains(search) })
                }
                if runs.isEmpty { empty }
                else {
                    List(runs) { run in
                        RunSummary(workspace: workspace, run: run, search: search, filter: filter)
                    }.listStyle(.inset).scrollContentBackground(.hidden)
                }
            } else {
                let working = workspace.records.filter { workspace.jobs[$0.id] != nil && workspace.executing[$0.id]?.action != "test" }
                RefreshSummary(workspace: workspace)
                List {
                    ForEach(queue) { task in
                        HStack {
                            Image(systemName: "clock")
                            Text(task.label).lineLimit(1)
                            Spacer()
                            Text(task.action == "account" ? "等待刷新" : "等待唤醒").foregroundStyle(.secondary)
                            Button("取消") { workspace.cancel(task.id) }
                        }.padding(.vertical, 5)
                    }
                    ForEach(working) { item in
                        HStack {
                            ProgressView().controlSize(.small)
                            Text(item.name)
                            Spacer()
                            Text(workspace.jobs[item.id] ?? "")
                            if workspace.jobs[item.id] != "使用重置卡" {
                                Button("取消") { workspace.cancel(item.id) }
                            }
                        }
                    }
                    ForEach(matching) { event in TaskResultRow(workspace: workspace, event: event) }
                }.listStyle(.inset).scrollContentBackground(.hidden)
                    .overlay { if matching.isEmpty && working.isEmpty && queue.isEmpty { empty } }
            }
        }.padding(24)
        .onChange(of: workspace.showTests) { search = ""; filter = 0 }
        .confirmationDialog("清空任务记录和本机存档？", isPresented: $clearing, titleVisibility: .visible) {
            Button("清空记录", role: .destructive) { workspace.clearHistory() }
        }
    }

    @ViewBuilder private var empty: some View {
        if !search.isEmpty || filter != 0 {
            ContentUnavailableView { Label("没有匹配的记录", systemImage: "magnifyingglass") } actions: { Button("清除筛选") { search = ""; filter = 0 } }
        } else {
            ContentUnavailableView(workspace.showTests ? "还没有测智批次" : "还没有操作记录",
                systemImage: workspace.showTests ? "chart.bar.doc.horizontal" : "clock.arrow.circlepath",
                description: Text(workspace.showTests ? "在账号库勾选账号，打开批量任务并选择测智。" : "启动客户端、恢复会话或执行账号任务后，操作结果会显示在这里。"))
        }
    }

    private func diagnostics() {
        let panel = NSSavePanel()
        panel.message = "包含最近 2,000 条操作及独立的 2,000 条恢复阶段、连接版本和错误类别。已排除账号名称、路径、凭据及会话正文。"
        panel.nameFieldStringValue = "CodexDock-diagnostics.json"
        panel.allowedContentTypes = [.json]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        var report: [String: Any] = [
            "version": Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "",
            "system": ProcessInfo.processInfo.operatingSystemVersionString,
            "instances": workspace.active.count,
            "accounts": workspace.library.count,
            "running": workspace.active.filter { $0.pid != nil }.count,
            "desktopFound": workspace.state?.desktop != nil,
            "cliFound": workspace.state?.cli != nil,
            "tasks": workspace.activities.map { ["action": Journal.operation($0.title),
                "outcome": $0.failed ? "failed" : ($0.wasCancelled == true ? "cancelled" : "completed")] }
        ]
        do {
            report["events"] = try Journal.shared.snapshot()
            report["recovery"] = try Journal.shared.recoverySnapshot()
            try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]).write(to: url, options: .atomic)
            Journal.shared.add("diagnostics")
        }
        catch {
            Journal.shared.add("diagnostics", "failed", error: error.localizedDescription)
            workspace.error = error.localizedDescription
        }
    }
}

struct MenuLabel: View {
    @ObservedObject var workspace: Workspace
    @AppStorage("menuWeek") private var menuWeek = false
    @AppStorage("menuAllInstances") private var menuAll = true
    var body: some View {
        let id = workspace.current?.id ?? workspace.active.first(where: { $0.pid != nil })?.id ?? workspace.active.first?.id ?? ""
        let totals = workspace.sessionBadge
        let bound = workspace.menuInstances
        if menuAll && !bound.isEmpty {
            let names = bound.prefix(3).map { item in
                let label = String(item.name.prefix(8))
                let limits = workspace.quotaInfo(item)?.limits
                return label + " " + percent(limits?.short) + (menuWeek ? "/" + percent(limits?.week) : "")
            }
            let extra = bound.count > 3 ? "  +\(bound.count - 3)" : ""
            Text(names.joined(separator: "  ·  ") + extra + (totals.isEmpty ? "" : " · " + totals))
        } else if let limits = workspace.accounts[id]?.limits {
            let quota = menuWeek ? "5h \(percent(limits.short)) · 周 \(percent(limits.week))" : "5h \(percent(limits.short))"
            Text(totals.isEmpty ? quota : quota + " · " + totals)
        } else if !totals.isEmpty {
            Text(totals)
        } else {
            Image(systemName: "rectangle.stack").accessibilityLabel("CodexDock")
        }
    }
}

struct DockMenu: View {
    @ObservedObject var workspace: Workspace
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button("显示工作台") { show() }
        Button("实例总览") { workspace.selection = "overview"; show() }
        Button("账号库") { workspace.selection = "library"; show() }
        Button("会话恢复") { workspace.selection = "recovery"; show() }
        Button("会话总览") { workspace.selection = "sessions"; show() }
        if workspace.menuTracking {
            Button("刷新会话状态") { workspace.refreshMenuSessions(force: true) }
                .disabled(workspace.state?.cli == nil || !workspace.active.contains { $0.pid != nil })
        }
        Button("刷新全部额度") { workspace.enqueue(workspace.refreshTargets) }
            .disabled(workspace.refreshTargets.isEmpty || workspace.state?.cli == nil)
        Divider()
        ForEach(workspace.active) { item in
            Menu(workspace.menuText(item, week: true)) {
                if let bound = workspace.related(item) { Text("已绑定 · " + bound.name) }
                if let counts = workspace.counts(for: item) {
                    Text("待处理 \(counts.waiting)    进行中 \(counts.running)    \(counts.date.formatted(date: .omitted, time: .shortened))")
                }
                Button("查看账号与额度") { workspace.selection = item.id; workspace.detailTab = 0; show() }
                Button("查看会话") { workspace.selection = item.id; workspace.detailTab = 1; show() }
                Button(item.pid == nil ? "启动桌面版" : "定位窗口") {
                    workspace.openDesktop(item)
                }.disabled(workspace.state?.desktop == nil || workspace.busy || workspace.launching.contains(item.id))
                Button("打开 CLI") { workspace.run(["terminal", item.id]) }
                    .disabled(workspace.state?.cli == nil || workspace.busy)
                Button("刷新额度") { workspace.enqueue([item]) }
                    .disabled(!item.hasLogin || workspace.occupied(item) || workspace.state?.cli == nil)
            }
        }
        Divider()
        SettingsLink { Text("设置…") }
        Button("退出 CodexDock") { NSApp.terminate(nil) }.keyboardShortcut("q")
    }

    private func show() {
        openWindow(id: "workspace")
        NSApp.activate()
    }
}
