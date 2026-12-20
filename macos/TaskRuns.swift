import SwiftUI

struct RefreshProgress {
    var total = 0
    var completed = 0
    var failed = 0
    var cancelled = 0
    var finished: Bool { completed == total }

    mutating func finish(failed: Bool = false, cancelled: Bool = false) {
        guard completed < total else { return }
        completed += 1
        if cancelled { self.cancelled += 1 }
        else if failed { self.failed += 1 }
    }
}

struct RefreshSummary: View {
    @ObservedObject var workspace: Workspace
    var body: some View {
        if let run = workspace.refreshSummary, run.total > 0 {
            HStack(spacing: 10) {
                Text(run.finished ? "刷新结束" : "刷新额度")
                ProgressView(value: Double(run.completed), total: Double(run.total))
                    .progressViewStyle(.linear).frame(maxWidth: 180)
                Text("\(run.completed) / \(run.total)").monospacedDigit()
                if run.failed > 0 {
                    Label("失败 \(run.failed)", systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                } else if run.finished && run.cancelled == 0 {
                    Label("全部成功", systemImage: "checkmark.circle").foregroundStyle(.green)
                }
                if run.cancelled > 0 { Text("取消 \(run.cancelled)") }
                Spacer(minLength: 0)
                if run.finished {
                    Button { workspace.refreshSummary = nil } label: {
                        Image(systemName: "xmark.circle.fill")
                    }.buttonStyle(.plain).accessibilityLabel("收起刷新结果")
                }
            }.font(.callout)
        }
    }
}

struct TestRun: Identifiable {
    let id: UUID
    var events: [Activity] = []
    var pending: [QueuedTask] = []
    var total: Int { events.first?.total ?? pending.first?.total ?? events.count }
    var failed: Int { events.filter(\.failed).count }
    var cancelled: Int { events.filter { $0.wasCancelled == true }.count }
    var replies: Int { events.filter { $0.reply != nil }.count }
    var active: Bool { !pending.isEmpty }

    static func collect(_ events: [Activity], pending: [QueuedTask]) -> [Self] {
        var ids: [UUID] = []
        var runs: [UUID: Self] = [:]
        for task in pending where task.action == "test" {
            if runs[task.runID] == nil { ids.append(task.runID) }
            runs[task.runID, default: Self(id: task.runID)].pending.append(task)
        }
        for event in events where event.isTest {
            // Pre-batch archives have no shared identifier. Never infer a run by time.
            let id = event.runID ?? event.id
            if runs[id] == nil { ids.append(id) }
            runs[id, default: Self(id: id)].events.append(event)
        }
        return ids.compactMap { runs[$0] }
    }
}

struct TaskResultRow: View {
    @ObservedObject var workspace: Workspace
    let event: Activity
    var grouped = false

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: event.failed ? "exclamationmark.circle" :
                    (event.wasCancelled == true ? "minus.circle" : "checkmark.circle"))
                .foregroundStyle(event.failed ? Color.orange : (event.wasCancelled == true ? .secondary : .green))
            VStack(alignment: .leading, spacing: 4) {
                Text(grouped ? event.name : "\(event.name) · \(event.title)").font(.headline)
                    .lineLimit(1).truncationMode(.middle).help(event.name)
                Text(event.message).textSelection(.enabled).foregroundStyle(.secondary)
                    .lineLimit(3).help(event.message)
            }
            Spacer()
            Text(event.date.formatted(date: grouped ? .omitted : .abbreviated, time: .shortened))
                .font(.caption).foregroundStyle(.secondary).monospacedDigit()
            if event.reply != nil { Button("查看回复") { workspace.report = event } }
        }.padding(.vertical, 5)
    }
}

struct RunSummary: View {
    @ObservedObject var workspace: Workspace
    let run: TestRun
    let search: String
    let filter: Int
    @State private var expanded = false
    @State private var comparing = false

    private var results: [Activity] {
        run.events.filter { $0.matches(search, filter: filter) }.sorted { ($0.ordinal ?? 0) < ($1.ordinal ?? 0) }
    }

    var body: some View {
        let matches = results
        let tasks = run.pending.filter { search.isEmpty || $0.label.localizedCaseInsensitiveContains(search) }
        if !matches.isEmpty || (filter == 0 && !tasks.isEmpty) {
            DisclosureGroup(isExpanded: $expanded) {
                if filter == 0 {
                    ForEach(tasks) { task in
                        HStack {
                            Text(task.label).lineLimit(1).truncationMode(.middle)
                            Spacer()
                            Text(workspace.jobs[task.id] == nil ? "排队中" : "测智中").foregroundStyle(.secondary)
                            Button("取消") { workspace.cancel(task.id) }
                        }
                    }
                }
                ForEach(matches) { event in
                    TaskResultRow(workspace: workspace, event: event, grouped: true)
                }
            } label: {
                HStack {
                    VStack(alignment: .leading, spacing: 5) {
                        HStack {
                            Text("测智 · \(run.total) 个账号").font(.headline)
                            if let date = run.events.last?.date {
                                Text(date.formatted(date: .abbreviated, time: .shortened)).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                        if let model = run.events.first?.details {
                            Text(model).lineLimit(1).foregroundStyle(.secondary)
                        }
                        HStack {
                            if run.active {
                                ProgressView(value: Double(run.events.count), total: Double(max(1, run.total)))
                                    .progressViewStyle(.linear).frame(width: 80)
                                Text("\(run.events.count)/\(run.total)")
                            }
                            Text("回复 \(run.replies)")
                            if run.failed > 0 { Text("失败 \(run.failed)").foregroundStyle(.orange) }
                            if run.cancelled > 0 { Text("取消 \(run.cancelled)") }
                            if !run.active && run.events.count < run.total { Text("仅显示保留的记录") }
                        }.font(.callout).monospacedDigit()
                    }
                    Spacer()
                    Button("汇总查看") {
                        Journal.shared.add("batch-summary", "open", batch: run.id)
                        comparing = true
                    }.disabled(run.events.isEmpty)
                }.padding(.vertical, 8)
            }
            .onAppear { expanded = run.active || !search.isEmpty || filter != 0 }
            .onChange(of: search) { if !search.isEmpty { expanded = true } }
            .onChange(of: filter) { if filter != 0 { expanded = true } }
            .sheet(isPresented: $comparing) { RunReplies(run: run) }
        }
    }
}

private struct RunReplies: View {
    let run: TestRun
    @Environment(\.dismiss) private var dismiss
    @State private var detail: Activity?
    @State private var copied = false
    var body: some View {
        let events = run.events.sorted { ($0.ordinal ?? 0) < ($1.ordinal ?? 0) }
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("测智结果").font(.title2.bold())
                Text("已返回 \(run.replies) / \(run.total)").foregroundStyle(.secondary)
                Spacer()
                Button(copied ? "已复制" : "复制全部") {
                    let text = events.map { "\($0.name)\n\($0.reply ?? $0.message)" }.joined(separator: "\n\n")
                    NSPasteboard.general.clearContents()
                    copied = NSPasteboard.general.setString(text, forType: .string)
                    Journal.shared.add("batch-copy", copied ? "ok" : "failed", batch: run.id)
                }.help("复制本批账号名称、回复和失败原因")
                Button("完成") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 14) {
                    ForEach(events) { event in
                        GroupBox {
                            VStack(alignment: .leading, spacing: 8) {
                                HStack {
                                    Text(event.name).font(.headline).lineLimit(1).truncationMode(.middle)
                                    Spacer()
                                    if event.reply != nil { Button("查看回复") { detail = event } }
                                }
                                Text(event.reply ?? event.message).lineLimit(8).textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }.padding(8)
                        }
                    }
                }
            }
        }.padding(20).frame(width: 620, height: 500)
        .sheet(item: $detail) { ReplyView(event: $0) }
    }
}
