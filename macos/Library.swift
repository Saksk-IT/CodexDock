import SwiftUI
import UniformTypeIdentifiers

struct LibraryView: View {
    @ObservedObject var workspace: Workspace
    let edit: (Draft) -> Void
    @State private var search = ""
    @State private var filter = 0
    @State private var sort = 0
    @State private var marked: Set<String> = []
    @State private var exporting = false
    @State private var addingEmails = false
    @State private var tasks = false

    private var rows: [Instance] {
        let matching = (workspace.state?.instances ?? []).filter { item in
            let info = workspace.accounts[item.id]
            let terms = [item.name, item.options.group, item.options.note, info?.email ?? "",
                         info?.plan ?? "", info?.workspace ?? ""]
            guard search.isEmpty || terms.contains(where: { $0.localizedCaseInsensitiveContains(search) }) else { return false }
            if filter == 4 { return item.options.archived }
            if item.options.archived { return false }
            switch filter {
            case 1: return item.options.flagged
            case 2: return !item.options.flagged
            case 3: return (info?.limits?.short ?? 100) <= 10 || (info?.limits?.week ?? 100) <= 10
            case 5: return !item.hasLogin && info == nil
            default: return true
            }
        }
        if sort == 0 { return matching.sorted { $0.options.favorite && !$1.options.favorite } }
        func key(_ item: Instance) -> Double {
            let limits = workspace.accounts[item.id]?.limits
            switch sort {
            case 1: return limits?.shortReset ?? .infinity
            case 2: return limits?.shortReset.map { -$0 } ?? .infinity
            case 3: return limits?.short.map { -$0 } ?? .infinity
            default: return limits?.week.map { -$0 } ?? .infinity
            }
        }
        return matching.sorted { key($0) < key($1) }
    }

    var body: some View {
        let visible = rows
        let selected = visible.filter { marked.contains($0.id) }
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("账号库").font(.largeTitle.bold())
                Text("\(visible.count)").foregroundStyle(.secondary)
                Spacer()
                Menu("导入") {
                    Button("账号文件…", action: chooseFiles)
                    Button("邮箱清单…") { addingEmails = true }
                }.fixedSize()
                Button("导出所选…") { exporting = true }.disabled(selected.isEmpty)
                Button("添加账号") { edit(Draft()) }.buttonStyle(.borderedProminent)
            }
            HStack {
                TextField("搜索名称、邮箱、分组、备注", text: $search).textFieldStyle(.roundedBorder)
                Picker("筛选", selection: $filter) {
                    Text("全部账号").tag(0)
                    Text("已标记降智").tag(1)
                    Text("未标记降智").tag(2)
                    Text("低额度").tag(3)
                    Text("待登录").tag(5)
                    Text("已归档").tag(4)
                }.labelsHidden().frame(width: 120)
                Picker("排序", selection: $sort) {
                    Text("默认排序").tag(0)
                    Text("最快重置").tag(1)
                    Text("最晚重置").tag(2)
                    Text("5 小时剩余").tag(3)
                    Text("周额度剩余").tag(4)
                }.labelsHidden().frame(width: 130)
            }
            HStack {
                Button(!visible.isEmpty && selected.count == visible.count ? "取消全选" : "全选") {
                    marked = selected.count == visible.count ? [] : Set(visible.map(\.id))
                }.disabled(visible.isEmpty)
                Text("已选 \(selected.count) 个").foregroundStyle(.secondary)
                Spacer()
                if !workspace.batch.isEmpty {
                    Button("停止排队（\(workspace.batch.count)）") { workspace.batch.removeAll() }
                }
                if !selected.isEmpty && filter != 4 {
                    Button("批量任务…") { tasks = true }
                }
                Button(selected.isEmpty ? "刷新当前列表" : "刷新所选") {
                    workspace.enqueue(selected.isEmpty ? visible : selected)
                }.disabled(visible.isEmpty)
            }
            Divider()
            if visible.isEmpty {
                ContentUnavailableView("没有匹配的账号", systemImage: "person.2",
                    description: Text("新建实例并登录，或导入自己的账号文件。"))
            } else {
                ScrollView {
                    LazyVStack(spacing: 10) {
                        ForEach(visible) { item in
                            LibraryRow(workspace: workspace, item: item, marked: $marked) { edit(Draft(item)) }
                        }
                    }
                }
            }
        }
        .padding(24).disabled(workspace.busy)
        .sheet(isPresented: $tasks) { TaskComposer(workspace: workspace, items: selected) }
        .sheet(isPresented: $addingEmails) {
            EmailImportView(workspace: workspace) { showImported() }
        }
        .onChange(of: search) { marked.removeAll() }
        .onChange(of: filter) { marked.removeAll() }
        .confirmationDialog("导出 \(selected.count) 个账号的明文登录凭据？", isPresented: $exporting, titleVisibility: .visible) {
            Button("选择新文件…") {
                let panel = NSSavePanel()
                panel.allowedContentTypes = [.json]
                panel.nameFieldStringValue = "CodexDock-accounts.json"
                if panel.runModal() == .OK, let path = panel.url?.path {
                    do {
                        let input = try JSONSerialization.data(withJSONObject: ["path": path, "ids": selected.map(\.id)] as [String: Any])
                        workspace.run(["export"], input: input)
                    } catch { workspace.error = error.localizedDescription }
                }
            }
        } message: {
            Text("文件包含可用于登录的敏感信息。请保存在私密目录，勿上传或发给他人。")
        }
    }

    private func showImported() {
        search = ""
        filter = 0
        marked.removeAll()
    }

    private func chooseFiles() {
        let panel = NSOpenPanel()
        panel.message = "请选择自己的账号 JSON、JSONL 或 auth.json。每批最多 100 个文件、500 个账号，共 32 MB。"
        panel.prompt = "导入"
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.showsHiddenFiles = true
        guard panel.runModal() == .OK else { return }
        do {
            let input = try JSONEncoder().encode(["paths": panel.urls.map(\.path)])
            workspace.run(["import"], input: input) { message in
                if let message { workspace.error = message } else { showImported() }
            }
        } catch { workspace.error = error.localizedDescription }
    }
}

struct EmailImportView: View {
    @ObservedObject var workspace: Workspace
    let imported: () -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var text = ""
    @State private var problem: String?
    @FocusState private var focused: Bool

    var body: some View {
        let count = text.split(whereSeparator: \.isNewline).filter {
            !$0.trimmingCharacters(in: .whitespaces).isEmpty
        }.count
        VStack(alignment: .leading, spacing: 12) {
            Text("导入邮箱清单").font(.title2.bold())
            Text("每行一个邮箱，重复项会自动跳过。仅创建待登录实例，请勿填写密码或验证码。")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            TextEditor(text: $text)
                .font(.body.monospaced()).autocorrectionDisabled().scrollContentBackground(.hidden)
                .focused($focused).accessibilityLabel("邮箱清单")
                .frame(height: 180).padding(6).background(.background, in: RoundedRectangle(cornerRadius: 6))
                .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color(nsColor: .separatorColor)))
                .onChange(of: text) { problem = nil }
            if let problem {
                Text(problem).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Text("\(count) / 500 行").monospacedDigit()
                    .foregroundStyle(count > 500 ? Color.red : Color.secondary)
                Spacer()
                if workspace.busy { ProgressView().controlSize(.small) }
                Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("创建实例") { submit() }.keyboardShortcut(.defaultAction)
                    .disabled(!(1...500).contains(count))
            }
        }
        .padding(24).frame(width: 470).disabled(workspace.busy)
        .interactiveDismissDisabled(workspace.busy)
        .onAppear { focused = true }
    }

    private func submit() {
        do {
            let input = try JSONEncoder().encode(["text": text])
            workspace.run(["contacts"], input: input) { message in
                if let message {
                    problem = message
                } else {
                    imported()
                    dismiss()
                }
            }
        } catch { problem = error.localizedDescription }
    }
}

private struct LibraryRow: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    @Binding var marked: Set<String>
    let edit: () -> Void

    var body: some View {
        let info = workspace.accounts[item.id]
        GroupBox {
            HStack(spacing: 12) {
                Toggle(item.name, isOn: Binding(get: { marked.contains(item.id) }, set: { selected in
                    if selected { marked.insert(item.id) } else { marked.remove(item.id) }
                })).labelsHidden().toggleStyle(.checkbox)
                VStack(alignment: .leading, spacing: 5) {
                    HStack {
                        Text(item.name).font(.headline).lineLimit(1)
                        if item.options.flagged { Image(systemName: "flag.fill").foregroundStyle(.orange).help("降智") }
                        if let plan = info?.plan { Text(plan).foregroundStyle(.secondary) }
                        if !item.options.group.isEmpty { Text(item.options.group).lineLimit(1).foregroundStyle(.secondary) }
                    }
                    Text(workspace.jobs[item.id] ?? workspace.issues[item.id] ?? info?.email ??
                         (item.hasLogin ? "待刷新" : "待登录")).lineLimit(1).foregroundStyle(.secondary)
                    if let info {
                        Text("更新于 \(Date(timeIntervalSince1970: info.updated).formatted())").font(.caption).foregroundStyle(.secondary)
                    }
                }.frame(maxWidth: .infinity, alignment: .leading)
                VStack(alignment: .trailing, spacing: 5) {
                    Text("5h  \(percent(info?.limits?.short))    周  \(percent(info?.limits?.week))")
                        .monospacedDigit()
                    TimelineView(.periodic(from: .now, by: 60)) { tick in
                        Text(countdown(info?.limits?.shortReset, now: tick.date)).font(.callout).foregroundStyle(Color.accentColor)
                    }
                }
                if item.options.archived {
                    Button("恢复") { workspace.update(item) { $0.archived = false } }
                } else {
                    Button("打开") { workspace.selection = item.id }
                }
                Menu {
                    Button("编辑…", action: edit)
                    Button("刷新额度") { workspace.enqueue([item]) }
                    Button(item.options.flagged ? "取消降智标记" : "标记降智") { workspace.update(item) { $0.flagged.toggle() } }
                    if !item.options.archived {
                        Button("归档") { workspace.update(item) { $0.archived = true } }
                            .disabled(item.pid != nil || workspace.jobs[item.id] != nil)
                    }
                } label: { Image(systemName: "ellipsis.circle") }.menuStyle(.borderlessButton).fixedSize()
            }.padding(8)
        }
    }
}

struct RoutesView: View {
    @ObservedObject var workspace: Workspace
    let edit: (Instance) -> Void
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("代理管理").font(.largeTitle.bold())
            Text("桌面版、CLI 和后台查询共用实例的网络设置。端口测试只检查 TCP 连接。更改后请重启已打开的客户端。")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            List(workspace.active) { item in
                HStack {
                    Text(item.name).lineLimit(1)
                    Spacer()
                    Text(item.options.route).foregroundStyle(.secondary).textSelection(.enabled)
                    if !item.options.proxy.isEmpty && item.options.proxy != "direct" {
                        Button("测试端口") { workspace.run(["check-proxy", item.id]) }
                    }
                    Button("配置…") { edit(item) }
                }.padding(.vertical, 6)
            }.listStyle(.inset)
        }.padding(24).disabled(workspace.busy)
    }
}
