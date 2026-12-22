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

    @State private var composing = false
    @State private var category = 0
    @State private var regular = false

    private var records: [HistoryEntry] {
        let pending = Array(workspace.executing.values) + workspace.batch
        let runs = TestRun.collect(workspace.activities, pending: pending)
        let other = workspace.activities.filter { !$0.isTest }
        return (runs.map(HistoryEntry.run) + other.map(HistoryEntry.event)).sorted { $0.date > $1.date }
    }

    private var header: some View {
        HStack(spacing: 10) {
            Text("任务记录").font(.system(size: 26, weight: .bold)).frame(height: 35)
                #if LAYOUT_TEST
                    .background(LayoutProbe(name: "activities-title"))
                #endif
            Spacer()
            Button("导出诊断", systemImage: "square.and.arrow.down", action: diagnostics).buttonStyle(DockButton())
            MoreActions(title: "任务记录操作") {
                Button("会话总览") { workspace.selection = "sessions" }
                Button("清空记录…", role: .destructive) { clearing = true }.disabled(workspace.activities.isEmpty)
            }
            Button("新建任务", systemImage: "plus") { composing = true }
                .buttonStyle(DockButton(kind: .main, width: 116)).disabled(workspace.library.isEmpty)
        }
    }

    private var footer: some View {
        HStack {
            Label(workspace.rememberReplies ? "任务回复仅保存在本机" : "任务回复仅保留到退出", systemImage: "lock")
                .foregroundStyle(DockInk.muted)
            Button("保存设置") { saving = true }
            Spacer()
            Button("查看会话正文  ›") { workspace.selection = "sessions" }
        }.font(.system(size: 12)).buttonStyle(.plain).foregroundStyle(DockInk.blue)
            .confirmationDialog(
                workspace.rememberReplies ? "关闭保存并删除已存档的回复？" : "在本机保存任务回复？",
                isPresented: $saving, titleVisibility: .visible
            ) {
                Button(workspace.rememberReplies ? "关闭并删除" : "允许保存") {
                    workspace.setHistory(!workspace.rememberReplies)
                }
            } message: {
                Text("账号测智等任务的名称、时间、模型和回复会以明文保存在本机，最多 100 条、4 MB。关闭后删除存档，仅保留本次运行的记录。终端与桌面对话不会写入这里。")
            }
    }

    var body: some View {
        let rows = records
        let matching = rows.filter { $0.matches(search, filter, category) }
        let queue = workspace.batch.filter { $0.action != "test" }
        let running = workspace.records.filter {
            workspace.jobs[$0.id] != nil && workspace.executing[$0.id]?.action != "test"
        }
        let allowed = (filter == 0 || filter == 1) && category != 1
        let queued = queue.filter { allowed && (search.isEmpty || $0.label.localizedCaseInsensitiveContains(search)) }
        let working = running.filter { allowed && (search.isEmpty || $0.name.localizedCaseInsensitiveContains(search)) }
        let tabs = (0..<4).map { index in
            let count = rows.filter {
                SharedCore.taskMatches(index, active: $0.active, failed: $0.failed, replied: $0.replied)
            }.count
            let live =
                SharedCore.taskMatches(index, active: true, failed: false, replied: false)
                ? queue.count + running.count : 0
            return "\(SharedCore.workbenchLabel(3,index))  \(count+live)"
        }
        VStack(alignment: .leading, spacing: 20) {
            header
            ViewThatFits(in: .horizontal) {
                HStack {
                    DockTabs(names: tabs, index: $filter); Spacer(); controls.frame(width: 422)
                }
                VStack {
                    DockTabs(names: tabs, index: $filter); controls
                }
            }.background(alignment: .bottom) { DockInk.line.frame(height: 1) }
            if !workspace.batch.isEmpty {
                Button("取消排队中的 \(workspace.batch.count) 项") { workspace.cancelQueue() }
            }
            RefreshSummary(workspace: workspace)
            VStack(spacing: 0) {
                if regular { TaskColumns() }
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(queued) { task in
                            HStack {
                                Image(systemName: "clock"); Text(task.label); Spacer(); Text("排队中")
                                Button("取消") { workspace.cancel(task.id) }
                            }.padding(.horizontal, 20).frame(height: 52)
                            Divider()
                        }
                        ForEach(working) { item in
                            HStack {
                                ProgressView().controlSize(.small)
                                Text(item.name)
                                Spacer()
                                Text(workspace.jobs[item.id] ?? "")
                                if workspace.jobs[item.id] != "使用重置卡" { Button("取消") { workspace.cancel(item.id) } }
                            }.padding(.horizontal, 20).frame(height: 52)
                            Divider()
                        }
                        ForEach(matching) { entry in
                            switch entry {
                            case .run(let run):
                                RunSummary(
                                    workspace: workspace, run: run, search: search,
                                    filter: filter == 3 ? 1 : (filter == 2 ? 2 : 0), table: regular
                                )
                                .padding(.horizontal, 16).padding(.vertical, 4)
                            case .event(let event):
                                if regular {
                                    TaskColumns(event: event) { workspace.report = event }
                                } else {
                                    TaskResultRow(workspace: workspace, event: event).padding(.horizontal, 16)
                                }
                            }
                            Divider().padding(.horizontal, 16)
                        }
                    }
                }.overlay {
                    if matching.isEmpty && queued.isEmpty && working.isEmpty {
                        if !search.isEmpty || filter != 0 || category != 0 {
                            ContentUnavailableView { Label("没有匹配的记录",systemImage:"magnifyingglass") } actions:{
                                Button("清除筛选"){search="";filter=0;category=0}
                            }
                        } else {
                            ContentUnavailableView("还没有操作记录",systemImage:"clock.arrow.circlepath",
                                description:Text("启动实例、恢复会话或执行账号任务后，结果会显示在这里。"))
                        }
                    }
                }
            }.clipShape(RoundedRectangle(cornerRadius: 12)).dockPanel()
            footer
        }.onGeometryChange(for: Bool.self) {
            $0.size.width >= 820
        } action: {
            regular = $0
        }
        .pageInset()
        .onChange(of: workspace.showTests) {
            search = ""; filter = 0; category = 0
        }
        .sheet(isPresented: $composing) {
            TaskComposer(
                workspace: workspace, items: workspace.library.filter { !$0.options.archived }, chooseAccounts: true)
        }
        .confirmationDialog("清空任务记录和本机存档？", isPresented: $clearing, titleVisibility: .visible) {
            Button("清空记录", role: .destructive) { workspace.clearHistory() }
        }
    }

    private var controls: some View {
        HStack(spacing: 10) {
            Picker("记录类型", selection: $category) {
                Text("全部类型").tag(0)
                Text("测智批次").tag(1)
                Text("其他记录").tag(2)
            }.labelsHidden().frame(width: 115)
            HStack {
                Image(systemName: "magnifyingglass").foregroundStyle(DockInk.muted)
                TextField("搜索账号、实例、任务或回复", text: $search).textFieldStyle(.plain)
                if !search.isEmpty {
                    Button {
                        search = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                    }.buttonStyle(.plain)
                }
            }.padding(.horizontal, 10).frame(height: 35).dockPanel(8)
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
