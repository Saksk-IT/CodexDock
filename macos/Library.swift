import SwiftUI
import UniformTypeIdentifiers

struct LibraryView: View {
    @ObservedObject var workspace: Workspace
    let edit: (Draft) -> Void
    @State private var search = ""
    @State private var scope = LibraryScope()
    @State private var managing = false
    @State private var managed: [Instance] = []
    @State private var sort = 0
    @State private var filters = false
    @State private var marked: Set<String> = []
    @State private var exporting = false
    @State private var addingEmails = false
    @State private var tasks = false

    private var rows: [Instance] {
        let matching = (workspace.library).filter { item in
            let info = workspace.accounts[item.id]
            var terms: [String] = [item.name, item.options.group, item.options.note]
            terms += [item.email ?? "", workspace.related(item)?.name ?? "", info?.email ?? "", info?.plan ?? "", info?.workspace ?? ""]
            terms += item.options.tags
            guard search.isEmpty || terms.contains(where: { $0.localizedCaseInsensitiveContains(search) }) else { return false }
            return scope.matches(item, info: info, failed: workspace.issues[item.id] != nil)
        }
        if sort == 0 { return matching.sorted { $0.options.favorite && !$1.options.favorite } }
        let now = Date().timeIntervalSince1970
        func key(_ item: Instance) -> Double {
            let limits = workspace.accounts[item.id]?.limits
            switch sort {
            case 1, 2:
                guard let reset = limits?.shortReset, reset > now else { return .infinity }
                return sort == 1 ? reset : -reset
            case 3: return limits?.short.map { -$0 } ?? .infinity
            default: return limits?.week.map { -$0 } ?? .infinity
            }
        }
        return matching.sorted { key($0) < key($1) }
    }

    var body: some View {
        let visible = rows
        let selected = visible.filter { marked.contains($0.id) }
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("账号库").font(.largeTitle.bold())
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "library-title"))
                    #endif
                Text("\(visible.count)").foregroundStyle(.secondary)
                Spacer()
                Menu("导入") {
                    Button("账号文件…", action: chooseFiles)
                    Button("邮箱清单…") { addingEmails = true }
                }.fixedSize()
                Button("添加账号") { edit(.account()) }.buttonStyle(.borderedProminent)
            }
            HStack(spacing: 8) {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                    TextField("搜索账号", text: $search).textFieldStyle(.plain)
                        .help("搜索名称、邮箱、标签、备注或绑定的实例")
                    if !search.isEmpty {
                        Button { search = "" } label: { Image(systemName: "xmark.circle.fill") }.buttonStyle(.plain)
                            .foregroundStyle(.secondary).help("清除搜索")
                    }
                }.padding(.horizontal, 8).padding(.vertical, 5)
                    .background(.background, in: RoundedRectangle(cornerRadius: 6))
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(.separator))
                    .frame(minWidth: 92, maxWidth: 240)
                Picker("账号标记", selection: $scope.quality) {
                    Text("全部").tag(0)
                    Text("降智").tag(1)
                    Text("正常").tag(2)
                }.pickerStyle(.segmented).labelsHidden().frame(width: 138).help("正常表示未标记降智")
                Spacer(minLength: 0)
                Picker("状态", selection: $scope.status) {
                    Text("全部账号").tag(0)
                    Text("已绑定").tag(8)
                    Text("未绑定").tag(9)
                    Text("桌面运行中").tag(1)
                    Text("已验证空闲").tag(2)
                    Text("低额度").tag(3)
                    Text("待登录").tag(5)
                    Text("刷新异常").tag(6)
                    Text("已置顶").tag(7)
                    Text("已归档").tag(4)
                }.labelsHidden().fixedSize()
                Picker("排序", selection: $sort) {
                    Text("默认排序").tag(0)
                    Text("最快重置").tag(1)
                    Text("最晚重置").tag(2)
                    Text("5 小时剩余").tag(3)
                    Text("周额度剩余").tag(4)
                }.labelsHidden().fixedSize()
                Button { filters.toggle() } label: {
                    Image(systemName: filters || scope.group != nil || scope.tag != nil
                        ? "line.3.horizontal.decrease.circle.fill" : "line.3.horizontal.decrease.circle")
                        .foregroundStyle(filters ? Color.accentColor : .secondary)
                }.help("筛选分组和标签").accessibilityLabel("更多筛选")
            }
            if filters { LibraryFilters(scope: $scope, items: workspace.library) }
            else if scope.group != nil || scope.tag != nil {
                HStack {
                    Text([scope.group.map { $0.isEmpty ? "未分组" : $0 }, scope.tag]
                        .compactMap { $0 }.joined(separator: " · ")).lineLimit(1)
                    Button("清除") { scope.group = nil; scope.tag = nil }.buttonStyle(.link)
                }.font(.callout)
            }
            HStack {
                Button(!visible.isEmpty && selected.count == visible.count ? "取消全选" : "全选") {
                    marked = selected.count == visible.count ? [] : Set(visible.map(\.id))
                }.buttonStyle(.link).disabled(visible.isEmpty)
                if !selected.isEmpty { Text("已选 \(selected.count)").foregroundStyle(.secondary) }
                Spacer()
                if !workspace.batch.isEmpty {
                    Button("停止排队") { workspace.cancelQueue() }.help("取消 \(workspace.batch.count) 个排队任务")
                }
                if !selected.isEmpty {
                    Menu("批量管理") {
                        Button("编辑所选账号…") { managed = selected; managing = true }
                        Button("导出所选账号…") { exporting = true }
                    }.fixedSize()
                    if scope.status != 4 { Button("批量任务…") { tasks = true } }
                }
                let targets = (selected.isEmpty ? visible : selected).filter { $0.hasLogin && !$0.options.archived }
                Button(selected.isEmpty ? "刷新额度" : "刷新所选", systemImage: "arrow.clockwise") {
                    workspace.enqueue(targets)
                }.disabled(targets.isEmpty || workspace.state?.cli == nil)
            }
            RefreshSummary(workspace: workspace)
            Divider()
            if visible.isEmpty {
                ContentUnavailableView(workspace.library.isEmpty ? "还没有账号" : "没有匹配的账号", systemImage: "person.2",
                    description: Text(workspace.library.isEmpty ? "添加邮箱或导入账号文件，授权后即可绑定实例。" : "试试清除搜索或调整筛选条件。"))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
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
        .padding(24).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .disabled(workspace.busy)
        .sheet(isPresented: $managing) {
            BatchEditor(workspace: workspace, items: managed) { marked.removeAll() }
        }
        .sheet(isPresented: $tasks) { TaskComposer(workspace: workspace, items: selected) }
        .sheet(isPresented: $addingEmails) {
            EmailImportView(workspace: workspace) { showImported() }
        }
        .onChange(of: search) { marked.removeAll() }
        .onChange(of: scope) { marked.removeAll() }
        .confirmationDialog("导出 \(selected.count) 个账号", isPresented: $exporting, titleVisibility: .visible) {
            Button("仅导出账号资料（不含密码和 2FA）") { exportSelected(selected, includePrivate: false) }
            Button("导出账号资料、密码和 2FA") { exportSelected(selected, includePrivate: true) }
        } message: {
            Text("账号资料可在 Windows 和 macOS 间互相导入。只有选择完整迁移时才会读取本机保存的密码和 2FA，生成的文件含明文敏感信息，请保存在私密目录。")
        }
    }

    private func showImported() {
        search = ""
        scope = LibraryScope()
        marked.removeAll()
    }

    private func exportSelected(_ items: [Instance], includePrivate: Bool) {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.json]
        panel.nameFieldStringValue = "CodexDock-accounts.json"
        guard panel.runModal() == .OK, let path = panel.url?.path else { return }
        do {
            var request: [String: Any] = ["path": path, "ids": items.map(\.id)]
            if includePrivate { request["credentials"] = try workspace.exportCredentials(for: items) }
            let input = try JSONSerialization.data(withJSONObject: request)
            workspace.run(["export"], input: input)
        } catch { workspace.error = error.localizedDescription }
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
    @State private var withSecrets = false
    @State private var contacts: [ImportedCredential] = []
    @State private var problem: String?
    @FocusState private var focused: Bool

    var body: some View {
        let count = withSecrets ? contacts.count : text.split(whereSeparator: \.isNewline).filter {
            !$0.trimmingCharacters(in: .whitespaces).isEmpty
        }.count
        VStack(alignment: .leading, spacing: 12) {
            Text("导入邮箱清单").font(.title2.bold())
            Picker("清单类型", selection: $withSecrets) {
                Text("仅邮箱").tag(false)
                Text("邮箱、密码和 2FA").tag(true)
            }.pickerStyle(.segmented).labelsHidden()
                .onChange(of: withSecrets) { text = ""; contacts = []; problem = nil; focused = !withSecrets }
            if withSecrets {
                Text("每行填写 邮箱----密码----2FA密钥，使用四个半角连字符分隔，无需取件链接。密钥应为 Base32 格式。")
                    .fixedSize(horizontal: false, vertical: true)
                Text("仅预览邮箱。确认后在本机明文保存密码和验证器密钥。请勿共享应用数据目录。重复邮箱只补全缺失字段，冲突时停止。请自行清理原剪贴板。")
                    .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                Button("从剪贴板粘贴清单", systemImage: "doc.on.clipboard") {
                    contacts = []
                    do {
                        contacts = try ImportedCredential.parseList(NSPasteboard.general.string(forType: .string) ?? "")
                        problem = nil
                    } catch { problem = error.localizedDescription }
                }.keyboardShortcut("v")
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 5) {
                        ForEach(contacts, id: \.email) { row in
                            Label(row.email, systemImage: "lock.fill").lineLimit(1)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }.frame(height: 110)
            } else {
                Text("每行一个邮箱，重复项会自动跳过。如需同时导入密码和密钥，请在上方选择“邮箱、密码和 2FA”。")
                    .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                TextEditor(text: $text)
                    .font(.body.monospaced()).autocorrectionDisabled().scrollContentBackground(.hidden)
                    .focused($focused).accessibilityLabel("邮箱清单")
                    .frame(height: 180).padding(6).background(.background, in: RoundedRectangle(cornerRadius: 6))
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color(nsColor: .separatorColor)))
                    .onChange(of: text) { problem = nil }
            }
            if let problem {
                Text(problem).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Text("\(count) / 500 行").monospacedDigit()
                    .foregroundStyle(count > 500 ? Color.red : Color.secondary)
                Spacer()
                if workspace.busy { ProgressView().controlSize(.small) }
                Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
                Button(withSecrets ? "添加并保存到本机" : "添加账号") { submit() }.keyboardShortcut(.defaultAction)
                    .disabled(!(1...500).contains(count))
            }
        }
        .padding(24).frame(width: 470).disabled(workspace.busy)
        .interactiveDismissDisabled(workspace.busy)
        .onAppear { focused = true }
        .onDisappear { contacts = []; text = "" }
    }

    private func submit() {
        do {
            let emails = withSecrets ? contacts.map(\.email).joined(separator: "\n") : text
            guard !emails.contains("----") else {
                throw LaunchError(message: "请改用“邮箱、密码和 2FA”安全导入。")
            }
            let input = try JSONEncoder().encode(["text": emails])
            workspace.run(["contacts"], input: input, contacts: withSecrets ? contacts : []) { message in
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
    @State private var binding = false
    @State private var restoring = false
    @State private var composing = false
    @State private var viewing = false

    var body: some View {
        let info = workspace.accounts[item.id]
        GroupBox {
            HStack(spacing: 12) {
                Toggle(item.name, isOn: Binding(get: { marked.contains(item.id) }, set: { selected in
                    if selected { marked.insert(item.id) } else { marked.remove(item.id) }
                })).labelsHidden().toggleStyle(.checkbox)
                Button { viewing = true } label: {
                    VStack(alignment: .leading, spacing: 5) {
                        HStack(spacing: 5) {
                            if item.options.favorite { Image(systemName: "star.fill").foregroundStyle(.yellow) }
                            Text(item.name).font(.headline).lineLimit(1).truncationMode(.middle)
                            if item.options.flagged || QualityMark.date(item) != nil {
                                Image(systemName: item.options.flagged ? "flag.fill" : "flag")
                                    .foregroundStyle(item.options.flagged ? Color.orange : .secondary)
                                    .help((item.options.flagged ? "降智" : "没降智") +
                                        (QualityMark.date(item).map { " · " + QualityMark.label($0) } ?? ""))
                            }
                        }
                        Text(subtitle).lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary)
                        let labels = [info?.plan, item.options.group.isEmpty ? nil : item.options.group]
                            .compactMap { $0 } + item.options.tags
                        if !labels.isEmpty {
                            Text(labels.joined(separator: " · ")).font(.caption).lineLimit(1).foregroundStyle(.secondary)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }.buttonStyle(.plain).help(item.name + "\n" + subtitle + "\n查看账号详情")
                if let quota = info?.limits {
                    QuotaPair(limits: quota, skydive: info?.skydive)
                } else if item.hasLogin {
                    Text(workspace.quotaStatus(item)).font(.callout).foregroundStyle(.secondary)
                }
                Group {
                if item.options.archived {
                    Button("恢复账号") { workspace.change([item], action: "restore") }
                } else if let owner = workspace.related(item) {
                    if owner.options.archived {
                        Button("恢复实例") { workspace.change([owner], action: "restore") }
                    } else {
                        Button("查看实例") { workspace.selection = owner.id }
                    }
                } else if item.binding != nil {
                    Button("绑定实例") { binding = true }.disabled(workspace.occupied(item))
                } else {
                    Button(workspace.loginWindows[item.id] == nil ? "授权账号" : "返回授权") { workspace.openLogin(item) }
                        .disabled(workspace.state?.cli == nil)
                }
                }.fixedSize().frame(width: 76, alignment: .trailing)
                MoreActions(title: "账号操作") {
                    Button("账号详情…") { viewing = true }
                    Button("编辑…", action: edit)
                    if !item.options.archived {
                        Button(workspace.loginWindows[item.id] == nil ? "授权窗口…" : "返回授权窗口") {
                            workspace.openLogin(item)
                        }.disabled(item.pid != nil || workspace.state?.cli == nil)
                    }
                    Button("刷新额度") { workspace.enqueue([item]) }
                        .disabled(!item.hasLogin || workspace.occupied(item) || workspace.state?.cli == nil)
                    Button("账号任务…") { composing = true }.disabled(info?.limits == nil || item.options.archived)
                    Button(item.options.favorite ? "取消置顶" : "置顶") { workspace.update(item) { $0.favorite.toggle() } }
                    if let owner = workspace.related(item) {
                        Button("解除绑定…") { workspace.requestUnbind(owner) }.disabled(owner.pid != nil || workspace.occupied(item))
                    }
                    if item.legacyHome == true && item.ownerId == nil {
                        Button("还原为旧版实例…") { restoring = true }
                    }
                    Button(item.options.flagged ? "取消降智标记" : "标记降智") {
                        workspace.change([item], action: item.options.flagged ? "unflag" : "flag")
                    }
                    if !item.options.archived {
                        Button("归档") { workspace.change([item], action: "archive") }
                            .disabled(item.ownerId != nil || workspace.occupied(item))
                    }
                }
            }.padding(8)
        }
        .sheet(isPresented: $viewing) { AccountDetails(workspace: workspace, id: item.id) }
        .sheet(isPresented: $binding) { BindingSheet(workspace: workspace, account: item) }
        .sheet(isPresented: $composing) { TaskComposer(workspace: workspace, items: [item]) }
        .confirmationDialog("还原为实例并保留原目录？", isPresented: $restoring, titleVisibility: .visible) {
            Button("还原为实例") { workspace.run(["classify", item.id], input: Data(#"{"restore":true}"#.utf8)) }
        }
    }

    private var subtitle: String {
        if let activity = workspace.jobs[item.id] ?? workspace.issues[item.id] { return activity }
        if item.hasLogin, workspace.quotaInfo(item)?.limits != nil, !workspace.quotaStatus(item).isEmpty {
            return workspace.quotaStatus(item)
        }
        let status = workspace.related(item).map { "已绑定 · " + $0.name } ??
            (item.hasLogin ? (item.binding == nil ? "需核验登录" : "未绑定") : "待授权")
        let mail = workspace.accounts[item.id]?.email ?? item.email
        return [mail == item.name ? nil : mail, workspace.accounts[item.id]?.workspace, status]
            .compactMap { $0 }.joined(separator: " · ")
    }
}

struct RoutesView: View {
    @ObservedObject var workspace: Workspace
    let edit: (Instance) -> Void
    @State private var search = ""
    @State private var pending: [String] = []
    @State private var confirming = false
    @State private var running: Set<String> = []
    @State private var results: [String: String] = [:]
    @State private var manager = false
    @State private var accountMode = false

    // Match Store.effective so the endpoint tested is also the one shown.
    private func background(_ item: Instance) -> (label: String, route: String) {
        let account = item.isAccount == true ? item : workspace.related(item)
        let unit = item.isAccount == true ? workspace.related(item) : item
        let own = account?.options ?? Options()
        let assigned = own.taskProxy.isEmpty ? own.proxy : own.taskProxy
        let client = unit?.options ?? Options()
        let inherited = client.taskProxy.isEmpty ? client.proxy : client.taskProxy
        let value = assigned.isEmpty ? inherited : assigned
        let prefix: String
        if accountMode && assigned.isEmpty { prefix = unit == nil ? "" : "跟随实例 · " }
        else if !accountMode && !assigned.isEmpty { prefix = "账号指定 · " }
        else if !accountMode && client.taskProxy.isEmpty { prefix = "跟随客户端 · " }
        else { prefix = "" }
        let name = value.isEmpty ? "跟随系统" : (value == "direct" ? "直连" : ProxyEngine.label(value))
        return (value.isEmpty ? name : prefix + name, value)
    }

    private var routes: [Instance] {
        let all = accountMode ? workspace.library.filter { !$0.options.archived } : workspace.active
        return all.filter { item in
            search.isEmpty || [item.name, item.email ?? "", item.options.group, item.options.route, background(item).label]
                .contains { $0.localizedCaseInsensitiveContains(search) }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("代理管理").font(.largeTitle.bold())
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "route-title"))
                    #endif
                Spacer()
                Button("内核与节点…") { manager = true }.buttonStyle(.borderedProminent)
            }
            HStack {
                Picker("代理范围", selection: $accountMode) {
                    Text("实例").tag(false)
                    Text("账号").tag(true)
                }.pickerStyle(.segmented).labelsHidden().fixedSize()
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "route-scope"))
                    #endif
                TextField("搜索名称、分组或代理地址", text: $search).textFieldStyle(.roundedBorder)
            }
            Text(accountMode ? "账号代理用于授权、额度和后台任务，绑定后优先于实例的后台代理。" :
                 "更改客户端代理后请重启实例。后台代理在下次执行任务时生效。")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            List(routes) { item in
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Image(systemName: accountMode ? "person.crop.circle" : "rectangle.stack").foregroundStyle(.secondary)
                        Text(item.name).font(.headline).lineLimit(1)
                        Spacer()
                        Button("配置…") { edit(item) }
                    }
                    if item.isAccount != true { route(item, "客户端", "client", item.options.route, item.options.proxy) }
                    let task = background(item)
                    route(item, accountMode ? "账号代理" : "后台任务", "task", task.label, task.route)
                }.padding(.vertical, 8)
            }.listStyle(.inset).overlay {
                if routes.isEmpty { Text(search.isEmpty ? (accountMode ? "还没有账号" : "还没有实例") : "没有匹配的结果").foregroundStyle(.secondary) }
            }
        }.padding(24).disabled(workspace.busy)
        .sheet(isPresented: $manager) { NodeManager() }
        .confirmationDialog("通过所选节点检测出口 IP？", isPresented: $confirming, titleVisibility: .visible) {
            Button("检测出口") { check(pending) }
        } message: {
            Text("会通过代理访问 api.ipify.org，服务方可看到出口地址。请求不携带账号或登录信息。")
        }
    }

    private func route(_ item: Instance, _ title: String, _ scope: String, _ label: String, _ value: String) -> some View {
        let key = item.id + scope + value
        return VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(title).frame(width: 72, alignment: .leading)
                Text(label).lineLimit(1).foregroundStyle(.secondary).textSelection(.enabled)
                Spacer()
                if running.contains(key) {
                    ProgressView().controlSize(.small)
                } else if !value.isEmpty && value != "direct" {
                    Button("测试端口") { check(["check-proxy", item.id, scope, key]) }
                    Button("检测出口…") { pending = ["proxy-ip", item.id, scope, key]; confirming = true }
                }
            }
            if let result = results[key] {
                Text(result).font(.caption).textSelection(.enabled).foregroundStyle(.secondary)
            }
        }
    }

    private func check(_ request: [String]) {
        guard request.count == 4, let key = request.last, running.insert(key).inserted else { return }
        let arguments = Array(request.prefix(3))
        results[key] = nil
        Task {
            defer { running.remove(key) }
            do {
                let result = try await Task.detached { try Runtime.call(arguments) }.value
                results[key] = try JSONDecoder().decode([String: String].self, from: result)["message"]
            } catch { results[key] = error.localizedDescription }
        }
    }
}
