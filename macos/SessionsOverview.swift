import SwiftUI

struct IndexedSession: Identifiable {
    let instance: Instance
    let session: Session
    let readAt: Date
    var id: String { instance.id + "/" + session.id }

    func matches(_ query: String, status: Int, hidden: Bool) -> Bool {
        switch status {
        case 1: guard session.status == "active", session.waiting == true else { return false }
        case 2: guard session.status == "active", session.waiting != true else { return false }
        case 3: guard session.status == "systemError" else { return false }
        case 4: guard session.status == "idle" else { return false }
        case 5: guard session.status == "notLoaded" else { return false }
        default: break
        }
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
    @State private var resuming: IndexedSession?

    private var sources: [Instance] {
        workspace.active.filter {
            !$0.options.archived && (scope == "all" || scope == $0.id || (scope == "running" && $0.pid != nil))
        }
    }

    var body: some View {
        let ids = Set(sources.map(\.id))
        let visible = rows.filter { ids.contains($0.instance.id) && $0.matches(search, status: status, hidden: hidden) }
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("会话总览").font(.largeTitle.bold())
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "sessions-title"))
                    #endif
                if request == nil { Text("\(visible.count)").foregroundStyle(.secondary) }
                Spacer()
                Toggle("隐藏标题和项目", isOn: $hidden).toggleStyle(.checkbox)
            }
            HStack {
                Picker("读取范围", selection: $scope) {
                    Text("全部实例").tag("all")
                    Text("桌面运行中").tag("running")
                    ForEach(workspace.active.filter { !$0.options.archived }) { item in
                        Text(item.name).tag(item.id)
                    }
                }.labelsHidden()
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "sessions-scope"))
                    #endif
                    .frame(maxWidth: 230, alignment: .leading).disabled(request != nil)
                Spacer()
                if total > 0 { Text("\(completed) / \(total) 个实例").foregroundStyle(.secondary) }
                if request != nil {
                    ProgressView().controlSize(.small)
                    Button("停止读取") { stop() }
                } else {
                    Button("读取最近会话") { request = UUID() }
                        .buttonStyle(.borderedProminent)
                        .disabled(ids.isEmpty || workspace.state?.cli == nil || workspace.busy)
                }
            }
            HStack {
                TextField(hidden ? "搜索实例" : "搜索实例、会话或项目", text: $search).textFieldStyle(.roundedBorder)
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "sessions-search"))
                    #endif
                Picker("会话状态", selection: $status) {
                    Text("全部状态").tag(0)
                    Text("待处理").tag(1)
                    Text("进行中").tag(2)
                    Text("异常").tag(3)
                    Text("空闲").tag(4)
                    Text("未加载").tag(5)
                }.labelsHidden().fixedSize()
            }
            Text("每个实例最多读取最近 50 条。状态来自读取时的 CLI，桌面版的实时进度请在原窗口确认。")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            if !failures.isEmpty {
                Text("有 \(failures.count) 个实例正在忙或无法读取，请稍后重试。")
                    .foregroundStyle(.orange).help(failures.joined(separator: "、"))
            }
            if request != nil && visible.isEmpty {
                ProgressView("正在读取会话…").frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if visible.isEmpty {
                ContentUnavailableView(emptyTitle, systemImage: "bubble.left.and.bubble.right")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List(visible) { entry in row(entry) }.listStyle(.inset)
            }
        }
        .padding(24).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .task(id: request) { if let request { await scan(request) } }
        .onDisappear { stop() }
        .onChange(of: hidden) { search = "" }
        .onChange(of: scope) { rows = []; failures = []; total = 0 }
        .onChange(of: workspace.active.map(\.id)) {
            if scope != "all" && scope != "running" && !workspace.active.contains(where: { $0.id == scope }) {
                stop()
                scope = "all"
            }
        }
        .sheet(item: $reading) { TranscriptView(item: $0.instance, session: $0.session) }
        .sheet(item: $resuming) { RecoveryReview(workspace: workspace, item: $0.instance, sessions: [$0.session]) }
    }

    private var emptyTitle: String {
        if workspace.state?.cli == nil { return "请先在设置中选择 Codex CLI" }
        if sources.isEmpty { return "此范围内没有实例" }
        if request != nil { return "正在读取会话…" }
        if total == 0 { return "选择范围后读取最近会话" }
        if rows.isEmpty { return failures.isEmpty ? "还没有会话" : "未读取到会话" }
        return "没有匹配的会话"
    }

    private func row(_ entry: IndexedSession) -> some View {
        let session = entry.session
        return HStack {
            VStack(alignment: .leading, spacing: 5) {
                HStack {
                    Text(entry.instance.name).font(.headline).lineLimit(1)
                    Text(session.stateLabel).foregroundStyle(session.waiting == true ? Color.orange : Color.secondary)
                }
                if !hidden {
                    Text(session.title).lineLimit(1).help(session.title)
                    if let path = session.cwd {
                        Text((path as NSString).abbreviatingWithTildeInPath)
                            .foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle).help(path)
                    }
                }
                HStack {
                    if let updated = session.updated {
                        Text("更新于 \(Date(timeIntervalSince1970: updated).formatted())")
                    }
                    Text("读取于 \(entry.readAt.formatted(date: .omitted, time: .standard))")
                }.font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
            if !hidden {
                Button("查看") { reading = entry }.disabled(request != nil)
            }
            Menu("打开") {
                Button("实例会话列表") { workspace.selection = entry.instance.id; workspace.detailTab = 1 }
                if entry.instance.pid != nil {
                    Button("定位窗口") { workspace.openDesktop(entry.instance) }
                }
                if !hidden {
                    Button("检查并恢复…") { resuming = entry }
                        .disabled(request != nil || session.status == "active" || workspace.busy)
                }
            }.fixedSize()
        }.padding(.vertical, 5)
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
                rows += next.map { IndexedSession(instance: item, session: $0, readAt: time) }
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
