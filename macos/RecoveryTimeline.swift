import SwiftUI

struct RecoveryLogFilter {
    var directory: String?
    var thread: String?

    func entries(in batch: RecoveryBatch) -> [RecoveryBatch.Entry] {
        batch.entries.filter { row in
            (directory == nil || row.target.cwd == directory) && (thread == nil || row.id == thread)
        }
    }
}

// Inline history keeps the current status of every instance on the same page.
struct RecoveryHistory: View {
    @ObservedObject var workspace: Workspace
    let items: [Instance]
    @State private var selected: UUID?
    private struct Record: Identifiable {
        let item: Instance
        let batch: RecoveryBatch
        var id: UUID { batch.id }
    }

    var body: some View {
        let records = items.flatMap { item in
            (workspace.recoveryLog[item.id] ?? []).map { Record(item: item, batch: $0) }
        }.sorted { $0.batch.started > $1.batch.started }
        VStack(alignment: .leading, spacing: 8) {
            if records.isEmpty { Text("暂无恢复记录").foregroundStyle(.secondary) }
            ForEach(records) { record in
                let batch = record.batch
                let current = workspace.recoveryLog[record.item.id]?.first?.id == record.id
                let live = current && workspace.recoveryTasks[record.item.id] != nil && batch.result == nil
                let display = RecoveryDisplay.batch(batch, live: live, status: live ? workspace.jobs[record.item.id] : nil,
                                                    dispatchFailed: workspace.dispatchFailed(batch))
                if record.id != records.first?.id { Divider() }
                DisclosureGroup(isExpanded: Binding(get: { selected == record.id }, set: { selected = $0 ? record.id : nil })) {
                    RecoveryBatchDetail(workspace: workspace, item: record.item, batch: batch, history: true)
                        .padding(.vertical, 6)
                } label: {
                    HStack(spacing: 10) {
                        Text(batch.started.formatted(date: .numeric, time: .standard)).monospacedDigit()
                            .foregroundStyle(.secondary).fixedSize()
                        Text(record.item.name).lineLimit(1).truncationMode(.middle)
                        Spacer(minLength: 0)
                        Label(display.title, systemImage: display.tone.icon)
                            .foregroundStyle(display.tone.color).fixedSize()
                        Text(display.count).foregroundStyle(.secondary).fixedSize()
                    }
                }
            }
        }
        .font(.callout).padding(12).background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 10))
    }
}

struct RecoveryBatchDetail: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    let batch: RecoveryBatch
    var history = false
    @State private var events = [Journal.RecoveryEvent]()
    @State private var filter = RecoveryLogFilter()
    @State private var selected: String?

    private var milestones: String {
        var parts = [String]()
        let start = batch.started.formatted(date: .omitted, time: .standard)
        let cause = batch.testSwitch == true ? "测试切号" : batch.activeSwitch ? "运行中切号" : "额度中断"
        parts.append("\(start) \(cause)")
        if let bound = events.last(where: { $0.stage == .bound || $0.stage == .manual }) {
            parts.append(bound.time.formatted(date: .omitted, time: .standard) + " 切号成功")
        } else if batch.switched { parts.append("切号成功") }
        if let accepted = events.first(where: { $0.stage == .accepted }) {
            parts.append(accepted.time.formatted(date: .omitted, time: .standard) +
                         (batch.entries.count > 1 ? " 首条已接收" : " 原会话已接收"))
        }
        return parts.joined(separator: "  ·  ")
    }

    private var accounts: String? {
        guard batch.switched,
              let from = workspace.library.first(where: { $0.id == batch.previous }),
              let to = workspace.library.first(where: { $0.id == batch.incoming }) else { return nil }
        return from.name + " → " + to.name
    }

    var body: some View {
        let visible = filter.entries(in: batch)
        let dispatchFailed = workspace.dispatchFailed(batch)
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 8) {
                Text(milestones).font(.caption).foregroundStyle(.secondary)
                    .monospacedDigit().fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
                if filter.directory != nil || filter.thread != nil {
                    Button("显示全部") { filter = RecoveryLogFilter() }.buttonStyle(.link).fixedSize()
                }
            }
            if history, let message = batch.result {
                Text(message).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
            }
            ForEach(visible) { entry in
                Divider()
                let status = RecoveryDisplay.entry(entry, dispatchFailed: dispatchFailed)
                let title = entry.target.session.title
                DisclosureGroup(isExpanded: Binding(get: { selected == entry.id }, set: { selected = $0 ? entry.id : nil })) {
                    VStack(alignment: .leading, spacing: 6) {
                        if !entry.detail.isEmpty {
                            Text(entry.detail).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                        }
                        Text((entry.target.cwd as NSString).abbreviatingWithTildeInPath)
                            .lineLimit(2).truncationMode(.middle).help(entry.target.cwd).textSelection(.enabled)
                        if let accounts { Text(accounts).lineLimit(1).truncationMode(.middle).help(accounts) }
                        ForEach(Array((entry.steps ?? []).enumerated()), id: \.offset) { _, step in
                            HStack {
                                Text(step.date.formatted(date: .omitted, time: .standard)).monospacedDigit()
                                Text(step.phase.rawValue)
                            }
                        }
                        if batch.entries.count > 1 {
                            HStack {
                                Button("只看此项目") { filter = RecoveryLogFilter(directory: entry.target.cwd) }
                                Button("只看此会话") { filter = RecoveryLogFilter(thread: entry.id) }
                            }.buttonStyle(.link)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 4).foregroundStyle(.secondary)
                } label: {
                    HStack(spacing: 7) {
                        Image(systemName: status.tone.icon).foregroundStyle(status.tone.color)
                        Text(title).lineLimit(1).truncationMode(.middle).help(title)
                        Spacer(minLength: 0)
                        Text(status.title).foregroundStyle(status.tone.color).fixedSize()
                        Text(status.detail).foregroundStyle(.secondary).frame(minWidth: 62, alignment: .trailing).fixedSize()
                    }
                }
                if selected == entry.id || status.tone == .failure || status.tone == .attention ||
                    (entry.phase == .queued && batch.blockedBy != nil) {
                    RecoveryOriginal(item: item, row: entry.target)
                }
            }
        }
        .task(id: batch.summary + batch.id.uuidString + String(batch.switched)) {
            let id = batch.id
            let loaded = await Task.detached { Journal.shared.recoveryEvents(for: id) }.value
            if !Task.isCancelled { events = loaded }
        }
        .onChange(of: batch.id) { filter = RecoveryLogFilter(); selected = nil; events = [] }
    }
}

private struct RecoveryOriginal: View {
    let item: Instance
    let row: RecoveryTarget
    @State private var reading = false
    @State private var opening = false
    @State private var error: String?

    var body: some View {
        HStack {
            if let error { Text(error).foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true) }
            Spacer()
            Button("查看记录") { reading = true }
            if item.pid != nil && row.desktop == true {
                Button(opening ? "正在打开…" : "打开原会话") { open() }.disabled(opening)
            }
        }.buttonStyle(.link)
        .sheet(isPresented: $reading) { TranscriptView(item: item, session: row.session) }
    }

    private func open() {
        opening = true
        error = nil
        Task {
            defer { opening = false }
            do {
                var fields: [String: Any] = row.selection
                try RecoveryDesktop(item).pin(&fields)
                let input = try JSONSerialization.data(withJSONObject: fields), id = item.id
                _ = try await Task.detached { try Runtime.call(["open-thread", id], input: input) }.value
            } catch { self.error = error.localizedDescription }
        }
    }
}

struct RecoveryInspection: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    let rows: [RecoveryTarget]
    let rule: RecoveryPlan?
    @State private var problem: String?

    var body: some View {
        let projects = Dictionary(grouping: rows, by: \.cwd)
        if let problem { Text(problem).foregroundStyle(.orange) }
        ForEach(projects.keys.sorted(), id: \.self) { path in
            HStack {
                Text((path as NSString).abbreviatingWithTildeInPath)
                    .foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle).help(path)
                Spacer()
                if let rule, rule.options.mode.sends {
                    Button(rule.options.excluded.contains(path) ? "取消排除" : "排除此项目") {
                        toggle(path)
                    }.disabled(workspace.recoveryTasks[item.id] != nil).buttonStyle(.link).fixedSize()
                }
            }
            ForEach(projects[path] ?? []) { row in
                HStack {
                    Text(row.session.title).lineLimit(1).help(row.session.title)
                    Text(rule?.options.excludes(row) == true ? "已排除" : row.label).foregroundStyle(.secondary).fixedSize()
                    RecoveryOriginal(item: item, row: row)
                }
            }
        }
    }

    private func toggle(_ path: String) {
        do {
            guard var plan = try RecoveryPlan.load(item.id), plan.options.mode.sends,
                  workspace.recoveryTasks[item.id] == nil else { return }
            var options = plan.options
            if !options.excluded.insert(path).inserted { options.excluded.remove(path) }
            plan.policy = options
            try plan.save(item.id)
            workspace.recoveryChanged(item.id)
            problem = nil
        } catch { problem = error.localizedDescription }
    }
}

// The timeline displays only persisted stages and session outcomes. Old entries
// without a step timestamp have an unknown time, even if the batch has a start.
struct InstanceBatchLog<Details: View>: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    let batch: RecoveryBatch
    @ViewBuilder let details: () -> Details
    @Environment(\.dismiss) private var dismiss
    @State private var events: [Journal.RecoveryEvent] = []
    @State private var project: String?
    @State private var status: String?
    @State private var reading: RecoveryTarget?
    @State private var expanded = false

    private struct Line {
        let time: Date?
        let title: String
        let message: String
        let color: Color
        var target: RecoveryTarget?
    }

    private var projects: [String] {
        var seen = Set<String>()
        return batch.entries.map(\.target.cwd).filter { seen.insert($0).inserted }
    }

    private var timeline: [Line] {
        let directories = projects
        var rows: [Line] = events.filter { $0.batch == batch.id }.compactMap { event in
            switch event.stage {
            case .verified: return Line(time: event.time, title: "核对身份", message: "原实例与目标账号身份已核实。", color: DockInk.green)
            case .ready: return Line(time: event.time, title: "重开窗口", message: "已连接原桌面会话服务，登录与额度已核验。", color: DockInk.green)
            case .blocked: return Line(time: event.time, title: "已暂停", message: batch.result ?? "请检查实例状态。", color: DockInk.orange)
            case .abandoned: return Line(time: event.time, title: "已停止", message: "已放弃本批未发送的队列。", color: DockInk.muted)
            default: return nil
            }
        }
        let failed = workspace.dispatchFailed(batch)
        for (i, entry) in batch.entries.enumerated() {
            let display = RecoveryDisplay.entry(entry, dispatchFailed: failed)
            let position = (directories.firstIndex(of: entry.target.cwd) ?? 0) + 1
            let prefix = String(format: "项目 %02d  ·  会话 #%d ", position, i + 1)
            var title = display.title, message = display.detail, color = display.tone.color
            if entry.progressed != true {
                switch entry.phase {
                case .running: title = "执行中"; message = "已由原会话接收。"; color = DockInk.blue
                case .waiting: title = "等待交互"; message = "需要在原窗口确认。"; color = DockInk.orange
                case .done: title = "本轮完成"; message = "结束本轮回复。"; color = DockInk.green
                case .uncertain: title = "待核对"; message = "未收到回执，暂停自动重发。"; color = DockInk.orange
                default: break
                }
            }
            rows.append(Line(time: entry.steps?.last(where: { $0.phase == entry.phase })?.date,
                             title: title, message: prefix + message, color: color, target: entry.target))
        }
        return rows.sorted { ($0.time ?? .distantFuture) < ($1.time ?? .distantFuture) }
    }

    var body: some View {
        let lines = timeline
        let visible = lines.filter { row in
            (project == nil || row.target?.cwd == project) && (status == nil || row.title == status)
        }
        VStack(spacing: 0) {
            DockSheetHeader(title: "本批日志  ·  " + item.name)
            VStack(spacing: 0) {
                HStack(spacing: 12) {
                    Text(item.name).font(.system(size: 16, weight: .semibold)).lineLimit(1).truncationMode(.middle)
                    Text("批次 \(batch.id.uuidString.prefix(6))").font(.system(size: 12)).foregroundStyle(DockInk.blue)
                        .padding(.horizontal, 9).frame(height: 24).background(DockInk.tint, in: RoundedRectangle(cornerRadius: 6))
                    Text("\(projects.count) 个项目  ·  \(batch.entries.count) 条会话").foregroundStyle(DockInk.muted)
                    Spacer(minLength: 2)
                    DockMenuField(title: project.map { URL(fileURLWithPath: $0).lastPathComponent } ?? "全部项目", width: 120) {
                        Button("全部项目") { project = nil }
                        ForEach(projects, id: \.self) { path in
                            Button((path as NSString).abbreviatingWithTildeInPath) { project = path }
                        }
                    }
                    DockMenuField(title: status ?? "全部状态", width: 134) {
                        Button("全部状态") { status = nil }
                        ForEach(Set(lines.map(\.title)).sorted(), id: \.self) { value in
                            Button(value) { status = value }
                        }
                    }
                }.frame(height: 69)
                DockInk.line.frame(height: 1)
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        if visible.isEmpty { Text("暂无符合条件的记录").foregroundStyle(DockInk.muted).frame(height: 50) }
                        ForEach(Array(visible.enumerated()), id: \.offset) { i, row in
                            line(row, first: i == 0, last: i == visible.count - 1)
                        }
                        if expanded { details().padding(.vertical, 10) }
                    }.padding(.top, 8)
                }
                HStack(spacing: 10) {
                    Image(systemName: "info.circle").foregroundStyle(DockInk.muted)
                    Text("诊断导出会排除账号名称、目录、凭据和对话正文。")
                    Spacer()
                    Button("导出诊断", action: workspace.exportDiagnostics).buttonStyle(.plain).foregroundStyle(DockInk.blue)
                }.padding(.horizontal, 14).frame(height: 46).background(DockInk.rail, in: RoundedRectangle(cornerRadius: 9))
                    .padding(.vertical, 14)
            }.padding(.horizontal, 28)
            DockInk.line.frame(height: 1)
            HStack(spacing: 10) {
                Menu {
                    Button(expanded ? "收起详情" : "显示详情") { expanded.toggle() }
                    Button("全部任务记录") { dismiss(); workspace.selection = "activities" }
                } label: { Image(systemName: "ellipsis").frame(width: 28, height: 28) }
                .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).accessibilityLabel("更多日志操作")
                Spacer()
                Button("返回") { dismiss() }.buttonStyle(DockButton(width: 76)).keyboardShortcut(.cancelAction)
                Button("完成") { dismiss() }.buttonStyle(DockButton(kind: .main, width: 86)).keyboardShortcut(.defaultAction)
            }.padding(.horizontal, 24).frame(height: 67)
        }.frame(width: 820, height: 638).background(DockInk.panel)
            .font(.system(size: 13)).foregroundStyle(DockInk.ink)
            .sheet(item: $reading) { target in TranscriptView(item: item, session: target.session) }
            .task(id: batch.id.uuidString + batch.summary + String(batch.switched)) {
                let id = batch.id
                let loaded = await Task.detached { Journal.shared.recoveryEvents(for: id) }.value
                if !Task.isCancelled { events = loaded }
            }
    }

    private func line(_ row: Line, first: Bool, last: Bool) -> some View {
        HStack(spacing: 0) {
            Text(row.time.map { $0.formatted(date: .omitted, time: .standard) } ?? "—")
                .monospacedDigit().foregroundStyle(DockInk.muted).frame(width: 91, alignment: .leading)
            ZStack {
                DockInk.line.frame(width: 1).padding(.top, first ? 24 : 0).padding(.bottom, last ? 24 : 0)
                Circle().fill(row.color).frame(width: 7, height: 7)
            }.frame(width: 8).padding(.trailing, 19)
            Text(row.title).font(.system(size: 14, weight: .semibold)).frame(width: 140, alignment: .leading)
            Text(row.message).foregroundStyle(DockInk.text).lineLimit(2).help(row.message)
            Spacer(minLength: 4)
            if let target = row.target, row.title == "待核对" || row.title == "发送结果待核对" {
                Button("核对") { reading = target }.buttonStyle(.plain).foregroundStyle(DockInk.blue).frame(width: 110)
            }
        }.frame(height: 49)
    }
}
