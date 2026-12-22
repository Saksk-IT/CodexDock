import SwiftUI

struct IndexedSession: Identifiable {
    let instance: Instance
    let session: Session
    let readAt: Date
    var number: Int = 1
    var delivery: RecoveryBatch.Phase?

    // A matching receipt enriches the label only. Never use a previous
    // batch to change this CLI observation's eligibility for recovery.
    func displaying(_ batch: RecoveryBatch?) -> Self {
        guard let batch, !session.isActive,
              let entry = batch.entries.first(where: { $0.id == session.id }),
              entry.progressed != true, entry.target.cwd == session.cwd,
              (session.updated ?? 0) <= (entry.steps?.last?.date ?? batch.started).timeIntervalSince1970
        else { return self }
        var copy = self
        if entry.phase == .queued {
            switch RecoveryDisplay.entry(entry).tone {
            case .neutral where batch.result == nil: copy.delivery = .queued
            case .attention: copy.delivery = .uncertain
            default: break
            }
        } else if entry.phase == .uncertain || entry.phase == .done { copy.delivery = entry.phase }
        return copy
    }

    func matchesState(_ key: Int) -> Bool {
        if key == 6, let delivery { return delivery == .done }
        return session.matchesStatus(key)
    }
    var id: String { instance.id + "/" + session.id }

    func matches(_ query: String, status: Int, hidden: Bool) -> Bool {
        guard matchesState(status) else { return false }
        if query.isEmpty || instance.name.localizedCaseInsensitiveContains(query) { return true }
        return !hidden && (session.title.localizedCaseInsensitiveContains(query) ||
            (session.cwd ?? "").localizedCaseInsensitiveContains(query))
    }
}

struct SessionsOverview: View {
    @ObservedObject var workspace: Workspace
    @AppStorage("hideSessionTitles") private var hidden = false
    @State private var scope = "all"
    @State private var search = ""
    @State private var status = 0
    @State private var rows = [IndexedSession]()
    @State private var failures = [String]()
    @State private var completed = 0
    @State private var total = 0
    @State private var request: UUID?
    @State private var control: JobControl?
    @State private var reading: IndexedSession?
    @State private var resuming: Selection?
    @State private var marked = Set<String>()
    @State private var newest = true
    @State private var width: CGFloat = 0

    private struct Selection: Identifiable {
        let item: Instance
        let sessions: [Session]
        var id: String { item.id }
    }
    private let tabKeys = [0, 2, 1, 6]
    private let tabNames = ["全部", "执行中", "等待交互", "已完成"]


    private var sources: [Instance] {
        workspace.active.filter {
            !$0.options.archived && (scope == "all" || scope == $0.id || (scope == "running" && $0.pid != nil))
        }
    }

    private var scopeTitle: String {
        if scope == "all" { return "全部实例" }
        if scope == "running" { return "桌面运行中" }
        return workspace.active.first(where: { $0.id == scope })?.name ?? "全部实例"
    }

    private var controls: some View {
        HStack(spacing: 10) {
            DockMenuField(title: scopeTitle, width: 130) {
                Picker("读取范围", selection: $scope) {
                    Text("全部实例").tag("all")
                    Text("桌面运行中").tag("running")
                    ForEach(workspace.active.filter { !$0.options.archived }) { item in Text(item.name).tag(item.id) }
                }.pickerStyle(.inline)
                Divider()
                Menu("会话状态") {
                    Picker("会话状态", selection: $status) {
                        Text("全部状态").tag(0)
                        Text("等待交互").tag(1)
                        Text("执行中").tag(2)
                        Text("异常").tag(3)
                        Text("空闲").tag(4)
                        Text("未加载").tag(5)
                        Text("已完成").tag(6)
                    }.pickerStyle(.inline)
                }
                Toggle("隐藏标题和项目", isOn: $hidden)
            }.disabled(request != nil)
                #if LAYOUT_TEST
                .background(LayoutProbe(name: "sessions-scope"))
                #endif
            DockSearchField(prompt: hidden ? "搜索实例" : "搜索会话标题或项目", text: $search)
                .frame(maxWidth: 303)
                #if LAYOUT_TEST
                .background(LayoutProbe(name: "sessions-search"))
                #endif
        }
    }

    private func tabs(_ matches: [IndexedSession]) -> some View {
        let labels = tabKeys.enumerated().map { i, key in
            "\(tabNames[i])  \(matches.filter { $0.matchesState(key) }.count)"
        }
        return DockTabs(names: labels, index: Binding(
            get: { tabKeys.firstIndex(of: status) ?? -1 }, set: { status = tabKeys[$0] }))
    }

    private func header(_ visible: [IndexedSession], selected: [IndexedSession]) -> some View {
        HStack(spacing: 10) {
            Text("会话总览").font(.system(size: 26, weight: .bold)).frame(height: 35)
                #if LAYOUT_TEST
                .background(LayoutProbe(name: "sessions-title"))
                #endif
            Text("\(visible.count) 条会话").foregroundStyle(DockInk.muted)
            Spacer(minLength: 0)
            if request != nil {
                ProgressView().controlSize(.small)
                Button("停止读取") { stop() }.buttonStyle(DockButton())
            } else {
                Button("刷新", systemImage: "arrow.clockwise") { marked.removeAll(); request = UUID() }
                    .buttonStyle(DockButton(width: 93))
                    .disabled(sources.isEmpty || workspace.state?.cli == nil || workspace.busy)
            }
            Button("恢复所选", systemImage: "arrow.counterclockwise") {
                guard let first = selected.first, let unit = workspace.active.first(where: { $0.id == first.instance.id }),
                      selected.allSatisfy({ $0.instance.id == unit.id && !$0.session.isActive }) else { return }
                resuming = Selection(item: unit, sessions: selected.map(\.session))
            }.buttonStyle(DockButton(kind: .main, width: 135))
                .disabled(selected.isEmpty || hidden || request != nil || workspace.busy)
        }.lineLimit(1)
    }

    private func footer(_ count: Int) -> some View {
        HStack(spacing: 12) {
            Text("已选 \(count) 条").foregroundStyle(DockInk.blue).fontWeight(.semibold)
            if request != nil {
                Text("已读取 \(completed) / \(total) 个实例")
            } else if hidden {
                Button("显示标题和项目") { hidden = false }.buttonStyle(.link)
            } else if !tabKeys.contains(status) {
                Button("清除状态筛选") { status = 0 }.buttonStyle(.link)
            } else {
                Text("在原项目中恢复会话，保留原有上下文。").padding(.leading, width > 760 ? 20 : 0)
                    .help("每个实例最多读取最近 \(SharedCore.pageSize) 条。状态来自读取时的 CLI，实时进度请在原窗口确认。")
            }
            Spacer(minLength: 0)
            Button {
                workspace.recoveryID = nil
                workspace.selection = "recovery"
            } label: {
                HStack { Text("打开会话恢复"); Image(systemName: "chevron.right").font(.caption) }
            }.buttonStyle(.plain).foregroundStyle(DockInk.blue)
        }.font(.system(size: 13)).foregroundStyle(DockInk.muted).frame(height: 42)
    }

    var body: some View {
        let ids = Set(sources.map(\.id))
        let matches = rows.filter { ids.contains($0.instance.id) && $0.matches(search, status: 0, hidden: hidden) }
            .map { $0.displaying(workspace.recoveryLog[$0.instance.id]?.first) }
        let filtered = matches.filter { $0.matchesState(status) }
        let visible = newest ? filtered : Array(filtered.reversed())
        let selected = visible.filter { marked.contains($0.id) }
        VStack(alignment: .leading, spacing: 0) {
            header(visible, selected: selected)
            HStack {
                tabs(matches)
                Spacer(minLength: 0)
                if width >= 730 { controls }
            }.background(alignment: .bottom) { DockInk.line.frame(height: 1) }.padding(.top, 20)
            if width < 730 { controls.padding(.top, 10) }
            if !failures.isEmpty {
                Text("有 \(failures.count) 个实例正在忙或无法读取，请稍后重试。")
                    .foregroundStyle(DockInk.orange).help(failures.joined(separator: "、")).padding(.top, 12)
            }
            if visible.isEmpty {
                ContentUnavailableView(emptyTitle, systemImage: "bubble.left.and.bubble.right")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                SessionTable(entries: visible, hidden: hidden, newest: $newest, marked: $marked, loading: request != nil) { entry in
                    Button(hidden ? "打开" : "查看") {
                        if hidden { workspace.selection = entry.instance.id; workspace.detailTab = 1 }
                        else { reading = entry }
                    }.buttonStyle(.plain).foregroundStyle(DockInk.blue).disabled(request != nil)
                        .contextMenu { entryMenu(entry) }
                }.padding(.top, 24)
            }
            Spacer(minLength: 8)
            footer(selected.count).padding(.bottom, 9)
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .pageInset()
        .task(id: request) { if let request { await scan(request) } }
        .onAppear {
            #if LAYOUT_TEST
            rows = workspace.layoutSessions
            #endif
        }
        .onDisappear { stop() }
        .onChange(of: hidden) { search = ""; marked.removeAll() }
        .onChange(of: search) { marked.removeAll() }
        .onChange(of: status) { marked.removeAll() }
        .onChange(of: scope) {
            marked.removeAll()
            if total > 0 && completed == total && !sources.isEmpty && !workspace.busy { request = UUID() }
        }
        .onChange(of: workspace.active.map(\.id)) {
            marked.removeAll()
            if scope != "all" && scope != "running" && !workspace.active.contains(where: { $0.id == scope }) {
                stop()
                scope = "all"
            }
        }
        .sheet(item: $reading) { TranscriptView(item: $0.instance, session: $0.session) }
        .sheet(item: $resuming, onDismiss: { marked.removeAll() }) {
            RecoveryReview(workspace: workspace, item: $0.item, sessions: $0.sessions)
        }
    }

    @ViewBuilder private func entryMenu(_ entry: IndexedSession) -> some View {
        Button("实例会话列表") { workspace.selection = entry.instance.id; workspace.detailTab = 1 }
        if entry.instance.pid != nil { Button("定位窗口") { workspace.openDesktop(entry.instance) } }
        if !hidden {
            Button("检查并恢复…") { resuming = Selection(item: entry.instance, sessions: [entry.session]) }
                .disabled(request != nil || entry.session.isActive || workspace.busy)
        }
    }

    private var emptyTitle: String {
        if workspace.state?.cli == nil { return "请先在设置中选择 Codex CLI" }
        if sources.isEmpty { return "此范围内没有实例" }
        if request != nil { return "正在读取会话…" }
        if total == 0 { return "点击「刷新」读取最近会话" }
        if rows.isEmpty { return failures.isEmpty ? "还没有会话" : "未读取到会话" }
        return "没有匹配的会话"
    }

    private func stop() {
        request = nil
        control?.cancel()
        control = nil
    }

    private func scan(_ token: UUID) async {
        let items = sources
        rows = []
        failures = []
        completed = 0
        total = items.count
        for item in items {
            guard request == token, !Task.isCancelled else { return }
            let id = item.id
            try? workspace.loadRecoveryLog(id)
            guard workspace.active.contains(where: { $0.id == id && !$0.options.archived }) else {
                failures.append(item.name)
                completed += 1
                continue
            }
            let job = JobControl()
            control = job
            do {
                let page = try await Task.detached(priority: .utility) {
                    let data = try Runtime.call(["threads", id], input: Data("{}".utf8), control: job)
                    return try JSONDecoder().decode(History.self, from: data)
                }.value
                guard request == token, !Task.isCancelled else { return }
                let time = Date()
                var seen = Set<String>()
                let next = page.threads.filter { seen.insert($0.id).inserted }
                let number = (workspace.active.firstIndex { $0.id == item.id } ?? 0) + 1
                rows += next.map { IndexedSession(instance: item, session: $0, readAt: time, number: number) }
            } catch {
                guard request == token, !Task.isCancelled else { return }
                failures.append(item.name)
            }
            completed += 1
        }
        guard request == token else { return }
        rows.sort { ($0.session.updated ?? 0) > ($1.session.updated ?? 0) }
        stop()
    }
}
