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
