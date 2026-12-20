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

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                TextField("搜索已加载的会话或项目", text: $query).textFieldStyle(.roundedBorder)
                Button("重新载入") { Task { await load() } }.disabled(loading)
                Button("终端选择…") { workspace.run(["terminal-resume", item.id]) }
            }
            if loading { ProgressView().controlSize(.small) }
            if let error { Text(error).foregroundStyle(.secondary) }
            List {
                ForEach((page?.threads ?? []).filter { row in
                    query.isEmpty || row.title.localizedCaseInsensitiveContains(query) ||
                        (row.cwd ?? "").localizedCaseInsensitiveContains(query)
                }) { row in
                    HStack {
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
                        if row.status == "active" { Text("进行中").foregroundStyle(.green) }
                        Button("查看") { reading = row }
                        Menu("恢复") {
                            Button("在原项目恢复") { workspace.run(["terminal-resume", item.id, row.id]) }
                            Button("在当前实例项目恢复") { workspace.run(["terminal-resume-here", item.id, row.id]) }
                        }.fixedSize().disabled(row.status == "active")
                    }.padding(.vertical, 6)
                }
            }.listStyle(.inset)
            if let cursor = page?.cursor {
                Button("载入更多") { Task { await load(cursor) } }.disabled(loading)
            } else if page?.threads.isEmpty == true { Text("这个实例还没有可恢复的会话。").foregroundStyle(.secondary) }
        }
        .task { await load() }
        .sheet(item: $reading) { selected in
            TranscriptView(item: item, session: selected)
        }
    }

    private func load(_ cursor: String? = nil) async {
        guard !loading else { return }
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

private struct TranscriptView: View {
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

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text("任务记录").font(.largeTitle.bold())
                Spacer()
                Button("导出诊断…", action: diagnostics)
                Button("清空记录") { workspace.activities.removeAll() }.disabled(workspace.activities.isEmpty)
            }
            Text("仅在本次运行期间保留最近 100 条记录。导出的诊断不含路径、账号、回复或代理信息。")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            if !workspace.batch.isEmpty {
                Button("取消排队的 \(workspace.batch.count) 个任务") { workspace.batch.removeAll() }
            }
            List {
                ForEach(workspace.active.filter { workspace.jobs[$0.id] != nil }) { item in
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
                ForEach(workspace.activities) { event in
                    HStack {
                        Image(systemName: event.failed ? "exclamationmark.circle" : "checkmark.circle")
                            .foregroundStyle(event.failed ? Color.orange : Color.green)
                        VStack(alignment: .leading, spacing: 4) {
                            Text("\(event.name) · \(event.title)").font(.headline)
                            Text(event.message).textSelection(.enabled).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Text(event.date.formatted(date: .omitted, time: .standard)).foregroundStyle(.secondary)
                        if event.reply != nil { Button("查看回复") { workspace.report = event } }
                    }.padding(.vertical, 5)
                }
            }.listStyle(.inset)
        }.padding(24)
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
            "running": workspace.active.filter { $0.pid != nil }.count,
            "desktopFound": workspace.state?.desktop != nil,
            "cliFound": workspace.state?.cli != nil,
            "tasks": workspace.activities.map { ["action": $0.title, "outcome": $0.failed ? "failed" : "completed"] }
        ]
        do { try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]).write(to: url, options: .atomic) }
        catch { workspace.error = error.localizedDescription }
    }
}

struct ReplyView: View {
    let event: Activity
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("\(event.name) · \(event.title)").font(.title2.bold())
            ScrollView {
                Text(event.reply ?? event.message).font(.system(.body, design: .monospaced))
                    .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
            }
            HStack {
                Spacer()
                Button("复制回复") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(event.reply ?? event.message, forType: .string)
                }
                Button("完成") { dismiss() }.keyboardShortcut(.defaultAction)
            }
        }.padding(24).frame(width: 700, height: 470)
    }
}

struct MenuLabel: View {
    @ObservedObject var workspace: Workspace
    var body: some View {
        let id = workspace.current?.id ?? workspace.active.first?.id ?? ""
        if let value = workspace.accounts[id]?.limits?.short {
            Text("5h \(percent(value))")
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
        Button("刷新全部额度") { workspace.enqueue(workspace.active.filter(\.hasLogin)) }
        Divider()
        ForEach(workspace.active) { item in
            let limits = workspace.accounts[item.id]?.limits
            Button("\(item.name)    5h \(percent(limits?.short))    周 \(percent(limits?.week))") {
                workspace.selection = item.id
                show()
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
