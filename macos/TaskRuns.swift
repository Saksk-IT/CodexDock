import SwiftUI

struct RefreshProgress: Identifiable {
    let id = UUID()
    var total = 0
    var completed = 0
    var failed = 0
    var cancelled = 0
    var loginRequired = 0
    var finished: Bool { completed == total }

    mutating func finish(failed: Bool = false, cancelled: Bool = false, needsLogin: Bool = false) {
        guard completed < total else { return }
        completed += 1
        if cancelled { self.cancelled += 1 }
        else if failed {
            self.failed += 1
            if needsLogin { loginRequired += 1 }
        }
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
    let events: [Activity]
    let pending: [QueuedTask]
    let failed, cancelled, replies: Int
    let active: Bool
    var total: Int { events.first?.total ?? pending.first?.total ?? events.count }

    init(id: UUID, events: [Activity], pending: [QueuedTask] = []) {
        self.id = id
        self.events = events
        self.pending = pending
        let summary = SharedCore.testSummary(events, pending: pending.count)
        failed = Int(summary.failed)
        cancelled = Int(summary.cancelled)
        replies = Int(summary.replies)
        active = summary.pending > 0
    }

    static func collect(_ events: [Activity], pending: [QueuedTask]) -> [Self] {
        var ids: [UUID] = []
        var running: [UUID: [QueuedTask]] = [:]
        var finished: [UUID: [Activity]] = [:]
        for task in pending where task.action == "test" {
            if running[task.runID] == nil { ids.append(task.runID) }
            running[task.runID, default: []].append(task)
        }
        for event in events where event.isTest {
            // Pre-batch archives have no shared identifier. Never infer a run by time.
            let id = event.runID ?? event.id
            if running[id] == nil && finished[id] == nil { ids.append(id) }
            finished[id, default: []].append(event)
        }
        return ids.map { Self(id: $0, events: finished[$0] ?? [], pending: running[$0] ?? []) }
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
                if event.isTest { QualityControls(workspace: workspace, event: event) }
            }
            Spacer()
            Text(event.date.formatted(date: grouped ? .omitted : .abbreviated, time: .shortened))
                .font(.caption).foregroundStyle(.secondary).monospacedDigit()
            if event.reply != nil { Button("查看回复") { workspace.report = event } }
        }.padding(.vertical, 5)
    }
}

enum HistoryEntry: Identifiable {
    case event(Activity)
    case run(TestRun)
    var id: UUID {
        switch self {
        case .event(let e): e.id;
        case .run(let r): r.id
        }
    }
    var date: Date {
        switch self {
        case .event(let e): e.date;
        case .run(let r): r.active ? .distantFuture : r.events.first?.date ?? .distantPast
        }
    }
    var active: Bool { if case .run(let r) = self { return r.active }; return false }
    var failed: Bool {
        switch self {
        case .event(let e): e.failed;
        case .run(let r): r.failed > 0
        }
    }
    var replied: Bool {
        switch self {
        case .event(let e): e.reply != nil;
        case .run(let r): r.replies > 0
        }
    }
    func matches(_ query: String, _ tab: Int, _ category: Int) -> Bool {
        guard SharedCore.taskMatches(tab, active: active, failed: failed, replied: replied) else { return false }
        let filter = tab == 3 ? 1 : (tab == 2 ? 2 : 0)
        switch self {
        case .event(let event): return category != 1 && event.matches(query, filter: filter)
        case .run(let r):
            return category != 2
                && (r.events.contains { $0.matches(query, filter: filter) }
                    || (filter == 0
                        && r.pending.contains { query.isEmpty || $0.label.localizedCaseInsensitiveContains(query) }))
        }
    }
}

private struct TaskTitle: View {
    let name: String

    private var icon: (String, Color) {
        switch name {
        case "账号测智": return ("flask", DockInk.palette[1])
        case "唤醒", "提前唤醒": return ("alarm", DockInk.orange)
        case "刷新额度": return ("arrow.triangle.2.circlepath", DockInk.blue)
        case "账号授权", "账号绑定", "切换账号", "浏览器授权": return ("key", DockInk.blue)
        case "恢复会话", "会话恢复": return ("arrow.counterclockwise", DockInk.palette[0])
        case "启动 CLI", "终端登录", "终端退出登录": return ("terminal", DockInk.palette[0])
        default: return ("desktopcomputer", DockInk.palette[0])
        }
    }
    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: icon.0).foregroundStyle(icon.1).frame(width: 27, height: 27)
                .background(icon.1.opacity(0.10), in: RoundedRectangle(cornerRadius: 6))
            Text(name == "唤醒" ? "提前唤醒" : name).fontWeight(.semibold)
        }.foregroundStyle(DockInk.ink)
    }
}

private struct TaskStatus: View {
    let title: String
    let symbol: String
    let tint: Color
    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: symbol)
            Text(title)
        }.foregroundStyle(tint).frame(width: 94, alignment: .leading)
    }
}

// Keep task rows, batch headers and individual replies on the same six column edges.
// Only the account column flexes when the sidebar changes width.
private struct TaskLine<Title: View, Result: View, Status: View, Action: View>: View {
    let subject: String
    let time: String
    var height: CGFloat = 49
    var heading = false
    @ViewBuilder let title: () -> Title
    @ViewBuilder let result: () -> Result
    @ViewBuilder let status: () -> Status
    @ViewBuilder let action: () -> Action

    var body: some View {
        HStack(spacing: 0) {
            title().frame(width: 210, alignment: .leading)
            Text(subject).truncationMode(.middle).padding(.trailing, 12)
                .frame(maxWidth: .infinity, alignment: .leading).help(subject)
            result().padding(.trailing, 8).frame(width: 177, alignment: .leading)
            status().frame(width: 118, alignment: .leading)
            Text(time).monospacedDigit().foregroundStyle(DockInk.muted).frame(width: 100, alignment: .leading)
            action().buttonStyle(.plain).frame(width: 109, alignment: .leading)
        }
        .frame(height: height).lineLimit(1)
        .font(.system(size: heading ? 12 : 13, weight: heading ? .medium : .regular))
        .foregroundStyle(heading ? DockInk.muted : DockInk.text)
        .overlay(alignment: .bottom) {
            if height != 42 || heading {
                DockInk.line.frame(height: 1).padding(.horizontal, heading ? 0 : 16)
            }
        }
    }
}

private func taskTime(_ date: Date) -> String {
    date.formatted(.dateTime.hour(.twoDigits(amPM: .omitted)).minute(.twoDigits).second(.twoDigits))
}

private struct ActivityStatus: View {
    let event: Activity

    var body: some View {
        if event.wasCancelled == true {
            TaskStatus(title: "已取消", symbol: "minus.circle", tint: DockInk.muted)
        } else if event.failed {
            TaskStatus(title: "失败", symbol: "xmark.circle", tint: .red)
        } else {
            TaskStatus(title: "已完成", symbol: "checkmark.circle", tint: DockInk.green)
        }
    }
}

struct TaskColumns: View {
    var event: Activity?
    var open: () -> Void = {}

    var body: some View {
        if let event {
            TaskLine(subject: event.name, time: taskTime(event.date)) {
                TaskTitle(name: event.title).padding(.leading, 43)
            } result: {
                Text(event.message).foregroundStyle(event.failed ? Color.red : DockInk.muted).help(event.message)
            } status: {
                ActivityStatus(event: event)
            } action: {
                Button(event.reply != nil ? "查看回复" : event.failed ? "查看原因" : "查看详情", action: open)
                    .foregroundStyle(DockInk.blue)
            }
        } else {
            TaskLine(subject: "账号 / 实例", time: "时间  ↓", height: 42, heading: true) {
                Text("任务").padding(.leading, 46)
            } result: {
                Text("结果与进度")
            } status: {
                Text("状态")
            } action: {
                Text("操作")
            }.background(DockInk.rail)
        }
    }
}

struct LiveTaskRow: View {
    let title: String
    let subject: String
    let running: Bool
    let cancel: (() -> Void)?
    @State private var showQueue = false

    var body: some View {
        TaskLine(subject: subject, time: "—") {
            TaskTitle(name: title).padding(.leading, 43)
        } result: {
            Text(running ? "正在执行" : "等待可用通道").foregroundStyle(DockInk.muted)
        } status: {
            TaskStatus(title: running ? "执行中" : "排队中", symbol: running ? "arrow.triangle.2.circlepath" : "clock",
                       tint: running ? DockInk.blue : DockInk.muted)
        } action: {
            if let cancel {
                if running {
                    Button("取消任务", action: cancel).foregroundStyle(DockInk.muted)
                } else {
                    Button("查看队列") { showQueue = true }.foregroundStyle(DockInk.blue)
                        .popover(isPresented: $showQueue) {
                            VStack(alignment: .leading, spacing: 12) {
                                Text(title).font(.headline)
                                Text(subject).lineLimit(1).truncationMode(.middle).help(subject)
                                HStack {
                                    Text("等待可用通道").foregroundStyle(DockInk.muted)
                                    Spacer()
                                    Button("取消任务") { showQueue = false; cancel() }
                                }
                            }.padding(16).frame(width: 280)
                        }
                }
            }
        }
        #if LAYOUT_TEST
        .background(LayoutProbe(name: "task-live-" + subject))
        #endif
    }
}

// A result may arrive before a lower-numbered account. Keep its original slot
// while the batch is running, and never infer the owner from a duplicate name.
private enum RunMember: Identifiable {
    case reply(Activity)
    case waiting(QueuedTask)

    var id: String {
        switch self {
        case .reply(let event): return event.id.uuidString
        case .waiting(let task): return task.id
        }
    }
    var ordinal: Int {
        switch self {
        case .reply(let event): return event.ordinal ?? 0
        case .waiting(let task): return task.ordinal
        }
    }
    var account: String? {
        switch self {
        case .reply(let event): return event.accountID
        case .waiting(let task): return task.accountID
        }
    }
}

private struct RunMemberRow: View {
    @ObservedObject var workspace: Workspace
    let member: RunMember
    let last: Bool

    private var identity: some View {
        let owner = member.account.flatMap { id in workspace.active.first { $0.accountId == id } }
        return HStack(spacing: 0) {
            Path { path in
                path.move(to: CGPoint(x: 0, y: 0))
                path.addLine(to: CGPoint(x: 0, y: last ? 21 : 42))
                path.move(to: CGPoint(x: 0, y: 21))
                path.addLine(to: CGPoint(x: 17, y: 21))
            }.stroke(DockInk.blue.opacity(0.2), lineWidth: 1).frame(width: 28, height: 42)
            Text(String(format: "%02d", member.ordinal + 1)).font(.system(size: 12))
                .foregroundStyle(DockInk.muted).frame(width: 33, alignment: .leading)
            Text(owner?.name ?? "—").fontWeight(.medium).truncationMode(.middle).padding(.trailing, 8)
                .help(owner.map { "当前绑定实例 · " + $0.name } ?? "没有对应的绑定实例")
        }.padding(.leading, 58)
    }

    var body: some View {
        Group {
            switch member {
            case .reply(let event):
                TaskLine(subject: event.name, time: taskTime(event.date), height: 42) {
                    identity
                } result: {
                    Text(event.message).foregroundStyle(event.failed ? Color.red : DockInk.muted).help(event.message)
                } status: {
                    ActivityStatus(event: event)
                } action: {
                    Button(event.reply != nil ? "查看回复" : event.failed ? "查看原因" : "查看详情") {
                        workspace.report = event
                    }.foregroundStyle(DockInk.blue)
                }
            case .waiting(let task):
                let running = workspace.executing[task.id]?.runID == task.runID
                TaskLine(subject: task.label, time: "—", height: 42) {
                    identity
                } result: {
                    Text(running ? "正在等待回复" : "等待可用通道").foregroundStyle(DockInk.muted)
                } status: {
                    TaskStatus(title: running ? "执行中" : "排队中", symbol: running ? "arrow.triangle.2.circlepath" : "clock",
                               tint: running ? DockInk.blue : DockInk.muted)
                } action: {
                    Button("取消任务") {
                        guard workspace.executing[task.id]?.runID == task.runID ||
                                workspace.batch.contains(where: { $0.id == task.id && $0.runID == task.runID }) else { return }
                        workspace.cancel(task.id)
                    }.foregroundStyle(DockInk.muted)
                }
            }
        }
        .background { DockInk.rail.opacity(0.78) }
        .overlay(alignment: .bottom) {
            if last { DockInk.line.frame(height: 1).padding(.horizontal, 16) }
        }
        #if LAYOUT_TEST
        .background(LayoutProbe(name: "task-member-\(member.ordinal)"))
        #endif
    }
}


struct RunSummary: View {
    @ObservedObject var workspace: Workspace
    let run: TestRun
    let search: String
    let filter: Int
    var table = false
    @State private var expanded = false
    @State private var comparing = false

    private var results: [Activity] {
        run.events.filter { $0.matches(search, filter: filter) }.sorted { ($0.ordinal ?? 0) < ($1.ordinal ?? 0) }
    }

    private var subject: String {
        let kind = run.pending.first.map { $0.parameters["prompt"] == nil ? "鹈鹕测试" : "自定义" }
            ?? run.events.compactMap(\.details).first?.components(separatedBy: " · ").last
        let label = kind == "自定义测智" ? "自定义" : kind
        if let label, !label.isEmpty { return "\(label)  ·  \(run.total) 个账号" }
        return run.total == 1 ? (run.events.first?.name ?? "1 个账号") : "\(run.total) 个账号"
    }

    @ViewBuilder private var state: some View {
        if run.active {
            TaskStatus(title: "执行中", symbol: "arrow.triangle.2.circlepath", tint: DockInk.blue)
        } else if run.failed > 0 {
            TaskStatus(title: run.total == 1 ? "失败" : "失败 \(run.failed)", symbol: "xmark.circle", tint: .red)
        } else if run.cancelled > 0 {
            TaskStatus(title: run.total == 1 ? "已取消" : "取消 \(run.cancelled)", symbol: "minus.circle", tint: DockInk.muted)
        } else {
            TaskStatus(title: "已完成", symbol: "checkmark.circle", tint: DockInk.green)
        }
    }

    private func compare() {
        Journal.shared.add("batch-summary", "open", batch: run.id)
        comparing = true
    }

    private func tableRows(_ matches: [Activity], _ tasks: [QueuedTask]) -> some View {
        let members = (matches.map(RunMember.reply) + (filter == 0 ? tasks.map(RunMember.waiting) : []))
            .sorted { $0.ordinal < $1.ordinal }
        return VStack(spacing: 0) {
            TaskLine(subject: subject, time: run.events.first.map { taskTime($0.date) } ?? "—") {
                Button { expanded.toggle() } label: {
                    HStack(spacing: 0) {
                        Image(systemName: expanded ? "chevron.down" : "chevron.right")
                            .font(.system(size: 11)).foregroundStyle(DockInk.blue).frame(width: 43)
                        TaskTitle(name: "账号测智")
                    }.frame(height: 49).contentShape(Rectangle())
                }.buttonStyle(.plain).accessibilityLabel(expanded ? "收起测智批次" : "展开测智批次")
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "task-disclosure-" + run.id.uuidString))
                    #endif
            } result: {
                HStack(spacing: 14) {
                    if run.total == 1, let event = run.events.first {
                        Text(event.message).help(event.message)
                    } else {
                        Text("\(run.replies) / \(run.total) 已回复")
                    }
                    if run.active {
                        MeterLine(value: Double(run.events.count) * 100 / Double(max(1, run.total)), tone: DockInk.blue, height: 5)
                            .frame(width: 62)
                    }
                }.foregroundStyle(DockInk.muted)
            } status: {
                state
            } action: {
                Button(run.total == 1 && run.replies == 0 ? "查看详情" : "汇总查看", action: compare)
                    .foregroundStyle(DockInk.blue).disabled(run.events.isEmpty)
            }.background { if expanded { DockInk.tint.opacity(0.6) } }
            if expanded {
                ForEach(members) { member in
                    RunMemberRow(workspace: workspace, member: member, last: member.id == members.last?.id)
                }
            }
        }
    }

    var body: some View {
        let matches = results
        let tasks = run.pending.filter { search.isEmpty || $0.label.localizedCaseInsensitiveContains(search) }
        if !matches.isEmpty || (filter == 0 && !tasks.isEmpty) {
            Group {
                if table {
                    tableRows(matches, tasks)
                } else {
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
                                    Text(run.total == 1 ? (run.events.first?.name ?? "账号测智") : "测智 · \(run.total) 个账号")
                                        .font(.headline).lineLimit(1).truncationMode(.middle)
                                    if let date = run.events.last?.date {
                                        Text(date.formatted(date: .abbreviated, time: .shortened)).font(.caption).foregroundStyle(.secondary).fixedSize()
                                    }
                                }
                                if let model = run.events.first?.details {
                                    Text(model).lineLimit(1).foregroundStyle(.secondary)
                                }
                                if run.total == 1, let event = matches.first, !expanded {
                                    QualityControls(workspace: workspace, event: event)
                                } else {
                                    HStack(spacing: 10) {
                                        if run.active {
                                            ProgressView(value: Double(run.events.count), total: Double(max(1, run.total)))
                                                .progressViewStyle(.linear).frame(width: 80)
                                            Text("\(run.events.count)/\(run.total)")
                                        }
                                        Label("回复 \(run.replies)", systemImage: "bubble.left")
                                        if run.failed > 0 { Text("失败 \(run.failed)").foregroundStyle(.orange) }
                                        if run.cancelled > 0 { Text("取消 \(run.cancelled)") }
                                        if !run.active && run.events.count < run.total { Text("仅显示保留的记录") }
                                    }.font(.callout).monospacedDigit().foregroundStyle(.secondary)
                                }
                            }
                            Spacer()
                            Button("汇总查看", action: compare).disabled(run.events.isEmpty)
                        }.padding(.vertical, 8)
                    }
                        .padding(.horizontal, 16).padding(.vertical, 4)
                }
            }
            .onAppear { expanded = run.active || !search.isEmpty || filter != 0 }
            .onChange(of: search) { if !search.isEmpty { expanded = true } }
            .onChange(of: filter) { if filter != 0 { expanded = true } }
            .sheet(isPresented: $comparing) { RunReplies(workspace: workspace, run: run) }
        }
    }
}

private struct QualitySummary: View {
    let events: [Activity]
    let library: [Instance]

    var body: some View {
        let accounts = events.compactMap { QualityMark.resolve($0, in: library) }
        let flagged = accounts.filter(\.options.flagged).count
        let normal = accounts.filter { !$0.options.flagged && QualityMark.date($0) != nil }.count
        if !accounts.isEmpty && events.count > 1 {
            HStack(spacing: 16) {
                Text("当前标记").font(.callout.weight(.medium))
                Distribution(parts: [
                    .init("没降智", normal, .green), .init("降智", flagged, .orange),
                    .init("未标记", accounts.count - normal - flagged, .secondary.opacity(0.4)),
                    .init("未关联", events.count - accounts.count, .secondary)
                ])
            }
        }
    }
}

struct RunReplies: View {
    @ObservedObject var workspace: Workspace
    let run: TestRun
    @Environment(\.dismiss) private var dismiss
    @State private var detail: Activity?
    @State private var source = false
    @State private var copied = false
    @State private var original = false
    @State private var summary = false

    private var events: [Activity] { run.events.sorted { ($0.ordinal ?? 0) < ($1.ordinal ?? 0) } }
    private var pending: QueuedTask? { run.pending.min { $0.ordinal < $1.ordinal } }

    private var metadata: some View {
        let fields = pending?.parameters
        let first = events.first
        let details = first?.details?.components(separatedBy: " · ") ?? []
        let kind = fields.map { $0["prompt"] == nil ? "鹈鹕测试" : "自定义测智" } ?? details.last ?? "账号测智"
        let options = fields.map { [$0["model"]?.isEmpty == false ? $0["model"] : "默认模型", $0["effort"]].compactMap { $0 } }
            ?? details.dropLast().filter { !$0.isEmpty }
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 26) {
                Text(kind).font(.system(size: 15, weight: .semibold))
                if let date = events.map(\.date).min() {
                    let time = date.formatted(.dateTime.hour(.twoDigits(amPM: .omitted)).minute(.twoDigits).second(.twoDigits))
                    let day = Calendar.current.isDateInToday(date) ? "今天" : date.formatted(date: .numeric, time: .omitted)
                    Text(([day + " " + time] + options).joined(separator: "    ·    "))
                        .foregroundStyle(DockInk.muted).lineLimit(1)
                }
                Spacer(minLength: 0)
                Text("已回复 \(run.replies) / \(run.total)")
                    .foregroundStyle(DockInk.blue).fontWeight(.medium).padding(.horizontal, 9).frame(height: 26)
                    .background(DockInk.tint, in: RoundedRectangle(cornerRadius: 6))
            }.padding(.top, 18)
            // The archive deliberately omits prompts. Only a live job may supply one.
            if let text = fields?["prompt"], !text.isEmpty {
                Text(text).font(.system(size: 14)).foregroundStyle(DockInk.text)
                    .lineLimit(1).truncationMode(.tail).textSelection(.enabled).help(text).padding(.top, 14)
            }
        }.padding(.bottom, 19)
    }

    private var options: some View {
        Menu {
            Button(original ? "绘图预览" : "原文") { original.toggle() }
            Button("复制全部") {
                let text = events.map { "\($0.name)\n\($0.reply ?? $0.message)" }.joined(separator: "\n\n")
                NSPasteboard.general.clearContents()
                copied = NSPasteboard.general.setString(text, forType: .string)
                Journal.shared.add("batch-copy", copied ? "ok" : "failed", batch: run.id)
            }.help("复制本批账号名称、回复和失败原因")
            if events.count > 1, events.contains(where: { QualityMark.resolve($0, in: workspace.library) != nil }) {
                Button("当前标记") { summary = true }
            }
        } label: {
            Image(systemName: "ellipsis").foregroundStyle(DockInk.muted).frame(width: 24, height: 24)
        }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().accessibilityLabel("汇总操作")
            .popover(isPresented: $summary) {
                QualitySummary(events: events, library: workspace.library).padding(18).frame(width: 450)
            }
    }

    private var status: some View {
        HStack(spacing: 10) {
            Image(systemName: pending == nil ? "info.circle" : "clock")
            if copied {
                Text("已复制全部回复。")
            } else if let pending {
                Text(run.pending.count == 1 ? "\(pending.label)仍在等待回复，收到后加入本批次。" :
                        "还有 \(run.pending.count) 个账号在等待回复，收到后加入本批次。")
            } else {
                Text("已回复 \(run.replies) / \(run.total)   ·   失败 \(run.failed)   ·   取消 \(run.cancelled)")
            }
            Spacer(minLength: 8)
            options
        }.lineLimit(1).foregroundStyle(DockInk.muted).frame(height: 54)
    }

    var body: some View {
        let replies = events
        let columns = Array(repeating: GridItem(.flexible(minimum: 0), spacing: 22, alignment: .top),
                            count: !original && replies.count > 1 ? 2 : 1)
        let screen = NSScreen.main?.visibleFrame.size ?? CGSize(width: 1280, height: 800)
        return VStack(spacing: 0) {
            DockSheetHeader(title: "汇总查看")
            VStack(spacing: 0) {
                metadata
                ScrollView {
                    LazyVGrid(columns: columns, spacing: 16) {
                        ForEach(replies) { event in
                            ReplyComparisonCard(workspace: workspace, event: event, original: original) { raw in
                                source = raw
                                detail = event
                            }
                        }
                    }
                }
                status
            }.padding(.horizontal, 28)
            DockInk.line.frame(height: 1)
            HStack(spacing: 10) {
                Spacer()
                Button("返回") { dismiss() }.buttonStyle(DockButton(width: 76)).keyboardShortcut(.cancelAction)
                Button("完成") { dismiss() }.buttonStyle(DockButton(kind: .main, width: 90)).keyboardShortcut(.defaultAction)
            }.padding(.horizontal, 24).frame(height: 67)
        }.frame(width: min(996, screen.width - 32), height: min(678, screen.height - 54))
            .font(.system(size: 13)).foregroundStyle(DockInk.ink).background(DockInk.panel)
            .sheet(item: $detail) { ReplyView(event: $0, showText: source) }
    }
}

private struct ReplyComparisonCard: View {
    @ObservedObject var workspace: Workspace
    let event: Activity
    let original: Bool
    let open: (Bool) -> Void
    @State private var copied = false

    private var preview: some View {
        Group {
            if !original, let reply = event.reply, let preview = ReplyImage.document(reply) {
                DrawingDisplay(document: preview).id(event.id).clipShape(RoundedRectangle(cornerRadius: 9))
                    .allowsHitTesting(false)
                    .overlay {
                        Button { open(false) } label: {
                            Color.clear.contentShape(Rectangle())
                        }.buttonStyle(.plain).accessibilityLabel("放大查看回复").help("放大查看回复")
                    }
            } else {
                ScrollView {
                    Text(event.reply ?? event.message).font(original ? .system(.body, design: .monospaced) : .body)
                        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding(12)
                }.background(DockInk.rail, in: RoundedRectangle(cornerRadius: 9))
            }
        }.frame(height: 202)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                if let order = event.ordinal, order >= 0, order < Int.max { UnitNumber(number: order + 1, size: 24) }
                Text(event.name).font(.system(size: 14, weight: .semibold)).lineLimit(1).truncationMode(.middle).help(event.name)
                Spacer(minLength: 0)
                Text(event.date.formatted(.dateTime.hour(.twoDigits(amPM: .omitted)).minute(.twoDigits).second(.twoDigits)))
                    .font(.system(size: 12)).foregroundStyle(DockInk.muted)
            }.frame(height: 24).padding(.bottom, 13)
            preview
            HStack {
                Button("查看原文", systemImage: "chevron.left.forwardslash.chevron.right") { open(true) }.foregroundStyle(DockInk.blue)
                Spacer()
                Button(copied ? "已复制" : "复制回复", systemImage: "doc.on.doc") {
                    NSPasteboard.general.clearContents()
                    copied = NSPasteboard.general.setString(event.reply ?? event.message, forType: .string)
                }.foregroundStyle(DockInk.muted)
            }.buttonStyle(.plain).fontWeight(.medium).padding(.horizontal, 10).frame(height: 48)
            DockInk.line.frame(height: 1)
            QualityControls(workspace: workspace, event: event, comparison: true)
                .padding(.top, 10).frame(minHeight: 62, alignment: .top)
        }.padding(16).frame(minHeight: 384, alignment: .top).dockPanel()
        #if LAYOUT_TEST
        .background(LayoutProbe(name: "reply-card-" + event.id.uuidString))
        #endif
    }
}
