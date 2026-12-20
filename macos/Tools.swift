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
            if status == 1 && row.status != "active" { return false }
            if status == 2 && row.status == "active" { return false }
            return query.isEmpty || row.title.localizedCaseInsensitiveContains(query) ||
                (row.cwd ?? "").localizedCaseInsensitiveContains(query)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            let hasRows = page?.threads.isEmpty == false
            HStack {
                if hasRows {
                    TextField("搜索已加载的会话或项目", text: $query).textFieldStyle(.roundedBorder)
                } else {
                    Text("最近会话").font(.headline)
                    Spacer()
                }
                Button("重新载入") { Task { await load() } }.disabled(loading)
                Button("终端选择…") { workspace.run(["terminal-resume", item.id]) }
            }.disabled(workspace.state?.cli == nil)
            if hasRows {
                HStack {
                    Picker("会话状态", selection: $status) {
                        Text("全部会话").tag(0)
                        Text("进行中").tag(1)
                        Text("其他会话").tag(2)
                    }.labelsHidden().frame(width: 120)
                    Button(marked.isEmpty ? "选前 12 条" : "取消选择") {
                        marked = marked.isEmpty ? Set(matching.filter { $0.status != "active" }.prefix(12).map(\.id)) : []
                    }.disabled(marked.isEmpty && !matching.contains { $0.status != "active" })
                    Spacer()
                    if loading { ProgressView().controlSize(.small) }
                    Button("检查并恢复（\(marked.count)）") {
                        targets = matching.filter { marked.contains($0.id) }
                        review = true
                    }.disabled(marked.isEmpty || loading)
                }
            }
            let enabled = RecoveryPlan.enabled(item.id)
            if hasRows || enabled {
                HStack {
                    Button("自动换号续跑…", systemImage: "arrow.triangle.2.circlepath") { automatic = true }
                        .disabled(loading || (!enabled && marked.isEmpty) || workspace.recoveryTasks[item.id] != nil)
                    Text(workspace.recoveryStatus[item.id] ?? (enabled ? "已启用" : "选择会话后可配置"))
                        .font(.callout).foregroundStyle(.secondary).lineLimit(2)
                    Spacer()
                    if enabled {
                        Button("立即检查") { workspace.scheduleRecovery(item.id) }
                            .disabled(workspace.jobs[item.id] != nil)
                        Button("停用", role: .destructive) { workspace.disableRecovery(item.id) }
                    }
                }
            }
            if let error, hasRows { Text(error).foregroundStyle(.orange) }
            if matching.isEmpty {
                if loading {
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
                            .disabled(row.status == "active" || (marked.count >= 12 && !marked.contains(row.id)))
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
                        if row.status == "active" {
                            Text(row.stateLabel).foregroundStyle(row.waiting == true ? Color.orange : Color.green)
                        }
                        Button("查看") { reading = row }
                        Menu("恢复") {
                            Button("在原项目恢复") { workspace.run(["terminal-resume", item.id, row.id]) }
                            Button("在当前实例项目恢复") { workspace.run(["terminal-resume-here", item.id, row.id]) }
                            Divider()
                            Button("互换账号并在原项目恢复…") { switching = row }
                        }.fixedSize().disabled(row.status == "active")
                    }.padding(.vertical, 6)
                }.listStyle(.inset)
            }
            if let cursor = page?.cursor {
                Button("载入更多") { Task { await load(cursor) } }.disabled(loading)
            }
        }
        #if LAYOUT_TEST
        .task { page = History(threads: [], cursor: nil) }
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
    @State private var cursor: String?
    @State private var error: String?
    @State private var loading = false
    @State private var control = JobControl()

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(session.title).font(.title2.bold()).lineLimit(2)
            Text("按从新到旧的顺序显示本地文字消息，每条最多 10,000 个字符。")
                .foregroundStyle(.secondary)
            Divider()
            if let error { Text(error).foregroundStyle(.orange) }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 16) {
                    ForEach(turns.indices, id: \.self) { i in
                        section(turns[i])
                        Divider()
                    }
                    if !loading && turns.isEmpty && error == nil { Text("暂无文字记录").foregroundStyle(.secondary) }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }
            HStack {
                if loading { ProgressView().controlSize(.small) }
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
        workspace.activities.filter { $0.matches(search, filter: filter) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text("任务记录").font(.largeTitle.bold())
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "activities-title"))
                    #endif
                Spacer()
                Button("导出诊断…", action: diagnostics)
                Button("清空记录…") { clearing = true }.disabled(workspace.activities.isEmpty)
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
                Text("CLI 和桌面版的对话请在会话总览中查看。").font(.callout).foregroundStyle(.secondary)
                Button("会话总览") { workspace.selection = "sessions" }.buttonStyle(.link)
            }
            HStack {
                TextField("搜索账号、实例、任务或回复", text: $search).textFieldStyle(.roundedBorder)
                Picker("记录类型", selection: $filter) {
                    Text("全部记录").tag(0)
                    Text("有回复").tag(1)
                    Text("失败").tag(2)
                }.labelsHidden().frame(width: 116)
            }
            if !workspace.batch.isEmpty {
                Button("取消排队的 \(workspace.batch.count) 个任务") { workspace.cancelQueue() }
            }
            List {
                ForEach(workspace.batch) { task in
                    HStack {
                        Image(systemName: "clock")
                        Text(workspace.records.first(where: { $0.id == task.id })?.name ?? "")
                            .lineLimit(1)
                        Spacer()
                        Text(["account": "等待刷新", "test": "等待测智", "wake": "等待唤醒"][task.action] ?? "排队中")
                            .foregroundStyle(.secondary)
                        Button("取消") { workspace.cancel(task.id) }
                    }.padding(.vertical, 5)
                }
                ForEach(workspace.records.filter { workspace.jobs[$0.id] != nil }) { item in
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
                ForEach(matching) { event in
                    HStack {
                        Image(systemName: event.failed ? "exclamationmark.circle" : "checkmark.circle")
                            .foregroundStyle(event.failed ? Color.orange : Color.green)
                        VStack(alignment: .leading, spacing: 4) {
                            Text("\(event.name) · \(event.title)").font(.headline).lineLimit(1).truncationMode(.middle)
                            Text(event.message).textSelection(.enabled).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Text(event.date.formatted(date: .abbreviated, time: .shortened)).font(.caption).foregroundStyle(.secondary).monospacedDigit()
                        if event.reply != nil { Button("查看回复") { workspace.report = event } }
                    }.padding(.vertical, 5)
                }
            }.listStyle(.inset).scrollContentBackground(.hidden)
                .overlay {
                    if matching.isEmpty && workspace.batch.isEmpty && workspace.jobs.isEmpty {
                        if workspace.activities.isEmpty {
                            ContentUnavailableView("还没有任务记录", systemImage: "clock.arrow.circlepath",
                                description: Text("启动客户端、恢复会话或执行账号任务后，操作结果会显示在这里。"))
                        } else {
                            ContentUnavailableView {
                                Label("没有匹配的记录", systemImage: "magnifyingglass")
                            } actions: {
                                Button("清除筛选") { search = ""; filter = 0 }
                            }
                        }
                    }
                }
        }.padding(24)
        .confirmationDialog("清空任务记录和本机存档？", isPresented: $clearing, titleVisibility: .visible) {
            Button("清空记录", role: .destructive) { workspace.clearHistory() }
        }
    }

    private func diagnostics() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "CodexDock-diagnostics.json"
        panel.allowedContentTypes = [.json]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let report: [String: Any] = [
            "version": Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "",
            "system": ProcessInfo.processInfo.operatingSystemVersionString,
            "instances": workspace.active.count,
            "accounts": workspace.library.count,
            "running": workspace.active.filter { $0.pid != nil }.count,
            "desktopFound": workspace.state?.desktop != nil,
            "cliFound": workspace.state?.cli != nil,
            "tasks": workspace.activities.map { ["action": ["刷新额度", "账号测智", "唤醒", "使用重置卡", "浏览器授权"].contains($0.title) ? $0.title : "其他", "outcome": $0.failed ? "failed" : "completed"] }
        ]
        do { try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]).write(to: url, options: .atomic) }
        catch { workspace.error = error.localizedDescription }
    }
}

struct MenuLabel: View {
    @ObservedObject var workspace: Workspace
    @AppStorage("menuWeek") private var menuWeek = false
    var body: some View {
        let id = workspace.current?.id ?? workspace.active.first(where: { $0.pid != nil })?.id ?? workspace.active.first?.id ?? ""
        let totals = workspace.sessionBadge
        if let limits = workspace.accounts[id]?.limits {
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
        Button("账号库") { workspace.selection = "library"; show() }
        Button("会话总览") { workspace.selection = "sessions"; show() }
        if workspace.menuTracking {
            Button("刷新会话状态") { workspace.refreshMenuSessions(force: true) }
                .disabled(workspace.state?.cli == nil || !workspace.active.contains { $0.pid != nil })
        }
        Button("刷新全部额度") { workspace.enqueue(workspace.refreshTargets) }
            .disabled(workspace.refreshTargets.isEmpty || workspace.state?.cli == nil)
        Divider()
        ForEach(workspace.active) { item in
            let limits = workspace.accounts[item.id]?.limits
            let status = item.hasLogin ? "5h \(percent(limits?.short))    周 \(percent(limits?.week))" : "未绑定"
            Menu("\(item.name)    \(status)") {
                if let counts = workspace.counts(for: item) {
                    Text("待处理 \(counts.waiting)    进行中 \(counts.running)    \(counts.date.formatted(date: .omitted, time: .shortened))")
                }
                Button("查看账号与额度") { workspace.selection = item.id; workspace.detailTab = 0; show() }
                Button("查看会话") { workspace.selection = item.id; workspace.detailTab = 1; show() }
                Button(item.pid == nil ? "启动桌面版" : "显示桌面窗口") {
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
