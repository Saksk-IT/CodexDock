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
    @State private var wide = false
    @State private var cards = false

    private var accountTabs: some View {
        let keys = [0, 8, 9, 5]
        let names = zip(["全部", "已绑定", "未绑定", "待登录"], keys).map { title, key in
            let test = LibraryScope(status: key)
            let n = workspace.library.filter {
                test.matches($0, info: workspace.accounts[$0.id], failed: workspace.issues[$0.id] != nil)
            }.count
            return "\(title)  \(n)"
        }
        return DockTabs(
            names: names,
            index: Binding(
                get: { keys.firstIndex(of: scope.status) ?? -1 }, set: { scope.status = keys[$0] }
            ))
    }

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
        let targets = (selected.isEmpty ? visible : selected).filter { $0.hasLogin && !$0.options.archived }
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("账号库").font(.system(size: 26, weight: .bold)).frame(height: 35)
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "library-title"))
                    #endif
                Text("\(visible.count) 个账号").foregroundStyle(DockInk.muted)
                Spacer()
                Menu {
                    Button("账号文件…", action: chooseFiles)
                    Button("邮箱清单…") { addingEmails = true }
                } label: {
                    Label("导入", systemImage: "square.and.arrow.up")
                }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                .padding(.horizontal, 16).frame(height: 35).dockPanel(8)
                if wide {
                    Button("导出", systemImage: "square.and.arrow.down") { exporting = true }
                        .buttonStyle(DockButton()).disabled(selected.isEmpty).help("先勾选要导出的账号")
                    Button(selected.isEmpty ? "刷新验证" : "刷新所选", systemImage: "arrow.clockwise") {
                        workspace.enqueue(targets)
                    }
                    .buttonStyle(DockButton()).disabled(targets.isEmpty || workspace.state?.cli == nil)
                }
                Button("添加账号", systemImage: "plus") { edit(.account()) }.buttonStyle(
                    DockButton(kind: .main, width: 116))
            }
            HStack(spacing: 8) {
                if wide {accountTabs; Spacer()}
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                    TextField("搜索账号", text: $search).textFieldStyle(.plain)
                        .help("搜索名称、邮箱、标签、备注或绑定的实例")
                    if !search.isEmpty {
                        Button { search = "" } label: { Image(systemName: "xmark.circle.fill") }.buttonStyle(.plain)
                            .foregroundStyle(.secondary).help("清除搜索")
                    }
                }.padding(.horizontal, 10).frame(minWidth: 90, maxWidth: wide ? 290 : 211).frame(height: 35).dockPanel(
                    8)
                if !wide { quality }
            }.background(alignment: .bottom) { if wide { DockInk.line.frame(height: 1) } }
            HStack(spacing: 10) {
                if wide {
                    LibraryFilters(scope: $scope, items: workspace.library).frame(maxWidth: 330)
                    quality
                }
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
                if !wide { Button { filters.toggle() } label: {
                    Image(systemName: filters || scope.group != nil || scope.tag != nil
                        ? "line.3.horizontal.decrease.circle.fill" : "line.3.horizontal.decrease.circle")
                        .foregroundStyle(filters ? Color.accentColor : .secondary)
                    }.help("筛选分组和标签").accessibilityLabel("更多筛选")
                }
                if wide {
                    Spacer(minLength: 0)
                    Button("批量任务") { tasks = true }.buttonStyle(.plain).foregroundStyle(DockInk.blue)
                        .disabled(selected.isEmpty || scope.status == 4)
                    Picker("显示方式", selection: $cards) {
                        Image(systemName: "square.grid.2x2").tag(true)
                        Image(systemName: "list.bullet").tag(false)
                    }.pickerStyle(.segmented).labelsHidden().frame(width: 76)
                }
            }
            if !wide && filters { LibraryFilters(scope: $scope, items: workspace.library) }
            else if !wide && (scope.group != nil || scope.tag != nil) {
                HStack {
                    Text([scope.group.map { $0.isEmpty ? "未分组" : $0 }, scope.tag]
                        .compactMap { $0 }.joined(separator: " · ")).lineLimit(1)
                    Button("清除") { scope.group = nil; scope.tag = nil }.buttonStyle(.link)
                }.font(.callout)
            }
            if !wide || cards || !selected.isEmpty || !workspace.batch.isEmpty { HStack {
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
                    if !wide && scope.status != 4 { Button("批量任务…") { tasks = true } }
                }
                if !wide {
                    Button(selected.isEmpty ? "刷新额度" : "刷新所选", systemImage:"arrow.clockwise") {workspace.enqueue(targets)}
                        .disabled(targets.isEmpty || workspace.state?.cli == nil)
                }
            }}
            RefreshSummary(workspace: workspace)
            if visible.isEmpty {
                ContentUnavailableView(workspace.library.isEmpty ? "还没有账号" : "没有匹配的账号", systemImage: "person.2",
                    description: Text(workspace.library.isEmpty ? "添加邮箱或导入账号文件，授权后即可绑定实例。" : "试试清除搜索或调整筛选条件。"))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if wide && !cards {
                VStack(spacing: 0) {
                    HStack(spacing: 8) {
                        Toggle(
                            "全选",
                            isOn: Binding(
                                get: { selected.count == visible.count },
                                set: { marked = $0 ? Set(visible.map(\.id)) : [] })
                        )
                        .labelsHidden().toggleStyle(.checkbox).frame(width: 20)
                        Text("账号与套餐").frame(maxWidth: .infinity, alignment: .leading)
                        Text("绑定实例").frame(width: 120, alignment: .leading)
                        Text("5 小时剩余").frame(width: 132, alignment: .leading)
                        Text("本周剩余").frame(width: 124, alignment: .leading)
                        Text("Skydive").frame(width: 104, alignment: .leading)
                        Text("状态").frame(width: 74, alignment: .leading)
                        Text("操作").frame(width: 60)
                    }.font(.system(size: 12, weight: .medium)).foregroundStyle(DockInk.muted)
                        .padding(.horizontal, 16).frame(height: 42).background(DockInk.rail)
                    ScrollView {
                        LazyVStack(spacing: 0) {
                            ForEach(visible) { item in
                                Divider()
                                LibraryRow(workspace: workspace, item: item, marked: $marked, table: true) {
                                    edit(Draft(item))
                                }
                            }
                        }
                    }.frame(maxHeight: CGFloat(visible.count) * 59 + 2)
                }.clipShape(RoundedRectangle(cornerRadius: 12)).dockPanel()
                Spacer(minLength: 0)
                HStack {
                    Text("显示 \(visible.count) / \(workspace.library.count) 个账号").foregroundStyle(DockInk.muted)
                    Spacer()
                    Button("查看任务记录  ›") { workspace.selection = "activities" }.buttonStyle(.plain).foregroundStyle(
                        DockInk.blue)
                }.font(.system(size: 13))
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
        .onGeometryChange(for: Bool.self) { $0.size.width >= 870 } action: { wide = $0 }
        .pageInset()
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

    private var quality: some View {
        Picker("账号标记", selection: $scope.quality) {
            Text(wide ? "全部标记" : "全部").tag(0)
            Text("降智").tag(1)
            Text("正常").tag(2)
        }.labelsHidden().fixedSize().help("正常表示未标记降智")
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

    private func chooseFiles() { workspace.chooseAccountFiles { showImported() } }
}

extension Workspace {
    func chooseAccountFiles(imported: @escaping () -> Void = {}) {
        let panel = NSOpenPanel()
        panel.message = "请选择自己的账号 JSON、JSONL 或 auth.json。每批最多 100 个文件、500 个账号，共 32 MB。"
        panel.prompt = "导入"
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.showsHiddenFiles = true
        guard panel.runModal() == .OK else { return }
        do {
            let input = try JSONEncoder().encode(["paths": panel.urls.map(\.path)])
            run(["import"], input: input) { [weak self] message in
                if let message { self?.error = message } else { imported() }
            }
        } catch { self.error = error.localizedDescription }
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
    var table = false
    let edit: () -> Void
    @State private var binding = false
    @State private var restoring = false
    @State private var composing = false
    @State private var viewing = false

    private var actions: some View {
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
            Button("账号任务…") { composing = true }.disabled(
                workspace.accounts[item.id]?.limits == nil || item.options.archived)
            Button(item.options.favorite ? "取消置顶" : "置顶") { workspace.update(item) { $0.favorite.toggle() } }
            if let owner = workspace.related(item) {
                Button("解除绑定…") { workspace.requestUnbind(owner) }.disabled(
                    owner.pid != nil || workspace.occupied(item))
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
    }

    private func balance(_ value: Double?, _ hint: String, _ color: Color, _ width: CGFloat, text: String? = nil)
        -> some View
    {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 5) {
                Text(text ?? percent(value)).font(.system(size: 13, weight: .semibold)).monospacedDigit()
                if let value {
                    Capsule().fill(DockInk.line).frame(width: width - 72, height: 5)
                        .overlay(alignment: .leading) {
                            Capsule().fill(value <= 10 ? DockInk.orange : color)
                                .frame(width: (width - 72) * max(0, min(1, value / 100)), height: 5)
                        }
                }
            }
            if value != nil { Text(hint).font(.system(size: 11)).foregroundStyle(DockInk.muted) }
        }.frame(width: width, alignment: .leading)
    }

    private var tableRow: some View {
        let info = workspace.accounts[item.id]
        let status = workspace.quotaStatus(item)
        let trial = info?.skydive?.trial
        let labels =
            [
                info?.plan, item.options.group.isEmpty ? nil : item.options.group,
                item.options.flagged ? "降智" : nil,
            ].compactMap { $0 } + item.options.tags
        return HStack(spacing: 8) {
            Toggle(
                item.name,
                isOn: Binding(
                    get: { marked.contains(item.id) },
                    set: { if $0 { marked.insert(item.id) } else { marked.remove(item.id) } })
            )
            .labelsHidden().toggleStyle(.checkbox).frame(width: 20)
            Button {
                viewing = true
            } label: {
                VStack(alignment: .leading, spacing: 4) {
                    Text(info?.email ?? item.email ?? item.name).fontWeight(.semibold).truncationMode(.middle)
                    Text(labels.joined(separator: "   ")).font(.system(size: 11)).foregroundStyle(DockInk.muted)
                }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }.buttonStyle(.plain).help(item.name + "\n" + subtitle)
            Group {
                if item.options.archived {
                    Button("恢复账号") { workspace.change([item], action: "restore") }
                } else if let owner = workspace.related(item) {
                    if owner.options.archived {
                        Button("恢复实例") { workspace.change([owner], action: "restore") }
                    } else {
                        Button {
                            workspace.selection = owner.id; workspace.detailTab = 0
                        } label: {
                            HStack(spacing: 7) {
                                if let idx = workspace.active.firstIndex(where: { $0.id == owner.id }) {
                                    UnitNumber(number: idx + 1, size: 20)
                                }
                                Text(owner.name)
                            }
                        }.help(owner.name)
                    }
                } else if item.binding != nil {
                    Button("备用") { binding = true }.disabled(workspace.occupied(item)).help("绑定实例")
                } else {
                    Text("未绑定").foregroundStyle(DockInk.muted)
                }
            }.buttonStyle(.plain).frame(width: 120, alignment: .leading)
            balance(info?.limits?.short, countdown(info?.limits?.shortReset, now: Date()), DockInk.green, 132)
            balance(info?.limits?.week, countdown(info?.limits?.weekReset, now: Date()), DockInk.palette[1], 124)
            balance(trial?.remaining, trial?.estimate ?? "", DockInk.blue, 104, text: trial?.percentage)
            Text(status.isEmpty ? "●  已验证" : status).font(.system(size: 12, weight: .medium))
                .foregroundStyle(status.isEmpty ? DockInk.green : DockInk.orange).frame(width: 74, alignment: .leading)
                .help(subtitle)
            HStack {
                Button {
                    if item.hasLogin { workspace.enqueue([item]) } else { workspace.openLogin(item) }
                } label: {
                    Image(systemName: item.hasLogin ? "arrow.clockwise" : "key")
                }
                .buttonStyle(.plain).help(item.hasLogin ? "刷新额度" : "授权账号")
                .disabled(workspace.state?.cli == nil || workspace.occupied(item) || item.options.archived)
                actions
            }.frame(width: 60)
        }.font(.system(size: 13)).lineLimit(1).padding(.horizontal, 16).frame(height: 58)
            .background(marked.contains(item.id) ? DockInk.tint : Color.clear)
    }

    var body: some View {
        let info = workspace.accounts[item.id]
        Group {
        if table {tableRow} else {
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
                actions
            }.padding(8)
        }
        }}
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
    var unit: Instance?
    let edit: (Instance) -> Void
    @State private var search = ""
    @State private var pending: [String] = []
    @State private var confirming = false
    @State private var running: Set<String> = []
    @State private var results: [String: String] = [:]
    @State private var manager: NodeManager.Entry?
    @State private var engine: EngineStatus?
    @State private var routeTab = 0
    @State private var compact = false
    private var accountMode: Bool { routeTab == 1 }
    @State private var nodes: [ProxyNode] = []
    @State private var routeSheet: Instance?
    @State private var client = ""
    @State private var taskRoute = ""
    @State private var customClient = false
    @State private var customTask = false
    @State private var nodeError = false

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
        if let unit { return [unit] }
        let all = accountMode ? workspace.library.filter { !$0.options.archived } : workspace.active
        return all.filter { item in
            search.isEmpty || [item.name, item.email ?? "", item.options.group, item.options.route, background(item).label]
                .contains { $0.localizedCaseInsensitiveContains(search) }
        }
    }

    private func choose(_ item: Instance, route: String? = nil) {
        customClient = false
        customTask = false
        client = route ?? item.options.proxy
        taskRoute = item.options.taskProxy
        routeSheet = item
    }

    private func networkRow(_ item: Instance, _ title: String, _ kind: String, _ value: String) -> some View {
        let selected = value == item.options.proxy
        return HStack(spacing: 12) {
            Image(systemName: value.isEmpty ? "wifi" : "globe").foregroundStyle(DockInk.muted)
            Text(title).fontWeight(.semibold).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
            Text(kind).foregroundStyle(DockInk.muted).frame(width: 100, alignment: .leading)
            Text(selected ? "已选择" : "—").foregroundStyle(selected ? DockInk.green : DockInk.muted).frame(width: 90)
            Button(selected ? "设置代理" : "选择网络") { choose(item, route: value) }
                .buttonStyle(.plain).foregroundStyle(DockInk.blue).frame(width: 86)
        }.padding(.horizontal, 20).frame(height: 58).font(.system(size: 13))
    }

    private func instanceRoutes(_ item: Instance) -> some View {
        let task = background(item)
        return ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack(spacing: 18) {
                    Image(systemName: "globe").font(.title2).frame(width: 40, height: 40)
                        .foregroundStyle(DockInk.green).background(
                            DockInk.green.opacity(0.11), in: RoundedRectangle(cornerRadius: 10))
                    VStack(alignment: .leading, spacing: 10) {
                        Text("客户端网络").foregroundStyle(DockInk.muted)
                        Text(item.options.proxy.isEmpty ? "默认网络" : item.options.route).font(
                            .system(size: 18, weight: .bold))
                        Text(item.pid == nil ? "下次启动时应用" : "更改后重启实例生效").font(.callout).foregroundStyle(DockInk.muted)
                    }.frame(maxWidth: .infinity, alignment: .leading)
                    Divider().frame(height: 88)
                    VStack(alignment: .leading, spacing: 10) {
                        Text("后台任务").foregroundStyle(DockInk.muted)
                        Text(task.label).font(.system(size: 16, weight: .bold))
                        Text("下次执行任务时应用").font(.callout).foregroundStyle(DockInk.muted)
                    }.frame(maxWidth: .infinity, alignment: .leading)
                    Button("设置代理", systemImage: "slider.horizontal.3") { choose(item) }.buttonStyle(DockButton())
                }.lineLimit(1).padding(22).frame(minHeight: 140).dockPanel()
                HStack {
                    Text("可用网络").font(.system(size: 16, weight: .bold))
                    Text(nodeError ? "暂时无法读取本机节点" : "默认网络和 \(nodes.count) 个代理节点").foregroundStyle(DockInk.muted)
                }
                VStack(spacing: 0) {
                    HStack(spacing: 12) {
                        Text("网络名称").frame(maxWidth: .infinity, alignment: .leading)
                        Text("协议").frame(width: 100, alignment: .leading)
                        Text("使用情况").frame(width: 90)
                        Text("操作").frame(width: 86)
                    }.font(.callout).foregroundStyle(DockInk.muted).padding(.horizontal, 20).frame(height: 42)
                        .background(DockInk.rail)
                    networkRow(item, "默认网络", "跟随系统", "")
                    if !item.options.proxy.isEmpty && !nodes.contains(where: { $0.route == item.options.proxy }) {
                        Divider()
                        networkRow(
                            item, item.options.route,
                            item.options.proxy == "direct"
                                ? "直连" : item.options.proxy.hasPrefix("node:") ? "节点缺失" : "HTTP", item.options.proxy)
                    }
                    ForEach(nodes) { node in
                        Divider()
                        networkRow(item, node.name, node.kind, node.route)
                    }
                }.clipShape(RoundedRectangle(cornerRadius: 12)).dockPanel()
                if !item.options.proxy.isEmpty || !task.route.isEmpty {
                    VStack(spacing: 12) {
                        route(item, "客户端", "client", item.options.route, item.options.proxy)
                        route(item, "后台任务", "task", task.label, task.route)
                    }.padding(16).dockPanel()
                }
                Label("设置只影响「\(item.name)」。账号任务使用独立代理时，仍按账号设置连接。", systemImage: "info.circle")
                    .foregroundStyle(DockInk.muted).font(.callout)
            }
        }.task(id: item.id) {
            let data = await Task.detached { (try? ProxyEngine.shared.status())?.nodes }.value
            guard !Task.isCancelled else { return }
            nodeError = data == nil
            nodes = data ?? []
        }
    }

    private func editRoutes(_ item: Instance) -> some View {
        VStack(alignment: .leading, spacing: 22) {
            Text("设置代理 · \(item.name)").font(.title2.bold())
            RouteEditor(title: "客户端", inherit: "跟随系统", address: $client, custom: $customClient)
            RouteEditor(title: "后台任务", inherit: "跟随客户端", address: $taskRoute, custom: $customTask)
            Text("客户端在下次启动时使用新设置。当前连接保持不变。").foregroundStyle(DockInk.muted)
            HStack {
                Spacer()
                Button("取消") { routeSheet = nil }.buttonStyle(DockButton()).keyboardShortcut(.cancelAction)
                Button("保存设置") {
                    guard let current = workspace.active.first(where: { $0.id == item.id }) else { return }
                    workspace.update(current) {
                        $0.proxy = client.trimmingCharacters(in: .whitespacesAndNewlines)
                        $0.taskProxy = taskRoute.trimmingCharacters(in: .whitespacesAndNewlines)
                    }
                    routeSheet = nil
                }.buttonStyle(DockButton(kind: .main))
                    .disabled(
                        workspace.busy
                            || (customClient && client.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            || (customTask && taskRoute.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
            }
        }.padding(26).frame(width: 575)
    }

    private var toolbar: some View {
        HStack(spacing: 10) {
            Text("代理管理").font(.system(size: 26, weight: .bold)).frame(height: 35)
                #if LAYOUT_TEST
                    .background(LayoutProbe(name: "route-title"))
                #endif
            Spacer(minLength: 0)
            Menu {
                ForEach(nodes) { node in
                    Button(node.name) { manager = .check(node) }.disabled(engine?.installed != true)
                }
                if nodes.isEmpty || engine?.installed != true {
                    Button(nodes.isEmpty ? "导入节点…" : "安装内核…") { manager = nodes.isEmpty ? .importFile : .settings }
                }
            } label: {
                Label("检测出口", systemImage: "globe")
            }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                .font(.system(size: 13, weight: .semibold)).foregroundStyle(DockInk.text)
                .padding(.horizontal, 16).frame(height: 35).dockPanel(8)
            Button("导入 YAML", systemImage: "square.and.arrow.down") { manager = .importFile }
                .buttonStyle(DockButton(kind: .main))
        }
    }

    private var scopes: some View {
        HStack(spacing: 12) {
            DockTabs(names: ["实例代理", "账号代理", "内核与节点"], index: $routeTab)
                #if LAYOUT_TEST
                    .background(LayoutProbe(name: "route-scope"))
                    .background(SidebarProbe(key: "route-tabs"))
                #endif
            Spacer(minLength: 0)
            HStack {
                Image(systemName: "magnifyingglass")
                TextField(["搜索实例或节点", "搜索账号或节点", "搜索节点或协议"][routeTab], text: $search)
                    .textFieldStyle(.plain)
                if !search.isEmpty {
                    Button {
                        search = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                    }
                    .buttonStyle(.plain).accessibilityLabel("清除搜索")
                }
            }.foregroundStyle(DockInk.muted).padding(.horizontal, 12).frame(maxWidth: 250, minHeight: 35)
                .dockPanel(8)
        }.overlay(alignment: .bottom) { DockInk.line.frame(height: 1).offset(y: 1) }
            .onChange(of: routeTab) { search = "" }
    }

    private var engineCard: some View {
        HStack(spacing: 16) {
            Image(systemName: "network").font(.title2).frame(width: 42, height: 42)
                .foregroundStyle(DockInk.green).background(
                    DockInk.green.opacity(0.11), in: RoundedRectangle(cornerRadius: 11))
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 14) {
                    Text("Mihomo").font(.system(size: 16, weight: .bold))
                    if let engine {
                        let tint = engine.installed ? DockInk.green : DockInk.muted
                        Text(engine.installed ? "已安装" : "未安装").font(.caption.bold()).foregroundStyle(tint)
                            .padding(.horizontal, 8).padding(.vertical, 3)
                            .background(tint.opacity(0.1), in: RoundedRectangle(cornerRadius: 5))
                    }
                }
                Text(
                    nodeError
                        ? "无法读取本机节点，请检查内核设置。"
                        : "\(nodes.count) 个节点  ·  \(engine?.ports.count ?? 0) 个运行中  ·  Apple Silicon"
                )
                .foregroundStyle(DockInk.muted)
            }
            Spacer(minLength: 0)
            Button("管理内核", systemImage: "slider.horizontal.3") { manager = .settings }.buttonStyle(DockButton())
        }.padding(.horizontal, 18).frame(minHeight: 86).dockPanel()
    }

    private var visibleNodes: [ProxyNode] {
        nodes.filter {
            search.isEmpty || $0.name.localizedCaseInsensitiveContains(search)
                || $0.kind.localizedCaseInsensitiveContains(search)
        }
    }

    private func routeColumns(_ columns: [String]) -> some View {
        HStack(spacing: 12) {
            Text(columns[0]).frame(maxWidth: .infinity, alignment: .leading)
            if !compact { Text(columns[1]).frame(width: 86, alignment: .leading) }
            Text(columns[2]).frame(maxWidth: .infinity, alignment: .leading)
            Text(columns[3]).frame(width: compact ? 86 : 120, alignment: .leading)
            Text("操作").frame(width: 104)
        }.padding(.horizontal, 18).frame(height: 42).font(.system(size: 12, weight: .semibold))
            .lineLimit(1).foregroundStyle(DockInk.muted).background(DockInk.rail)
    }

    private func assignment(_ item: Instance) -> some View {
        let task = background(item)
        let running = item.pid != nil
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                HStack(spacing: 8) {
                    if let index = workspace.active.firstIndex(where: { $0.id == item.id }) {
                        UnitNumber(number: index + 1, size: 28)
                    }
                    Text(item.name).fontWeight(.semibold).truncationMode(.middle).help(item.name)
                }.frame(maxWidth: .infinity, alignment: .leading)
                if !compact && accountMode {
                    Text(workspace.related(item) == nil ? "未绑定" : "已绑定")
                        .frame(width: 86, alignment: .leading).foregroundStyle(DockInk.muted)
                } else if !compact {
                    HStack(spacing: 6) {
                        Circle().frame(width: 7, height: 7)
                        Text(running ? "运行中" : "已停止")
                    }.frame(width: 86, alignment: .leading).foregroundStyle(running ? DockInk.green : DockInk.muted)
                }
                Text(
                    accountMode
                        ? workspace.related(item)?.name ?? "—"
                        : (item.options.proxy.isEmpty ? "默认网络" : item.options.route)
                )
                .frame(maxWidth: .infinity, alignment: .leading)
                Text(task.label).help(task.label).frame(width: compact ? 86 : 120, alignment: .leading).foregroundStyle(
                    DockInk.muted)
                Button("设置代理", systemImage: "globe") {
                    if accountMode { edit(item) } else { choose(item) }
                }.buttonStyle(DockButton(width: 104))
            }.lineLimit(1).frame(minHeight: 48)
            if !accountMode && !item.options.proxy.isEmpty && item.options.proxy != "direct" {
                route(item, "客户端", "client", item.options.route, item.options.proxy)
            }
            if !task.route.isEmpty && task.route != "direct" {
                route(item, accountMode ? "账号代理" : "后台任务", "task", task.label, task.route)
            }
        }.padding(.horizontal, 18).padding(.vertical, 14)
            #if LAYOUT_TEST
                .background(LayoutProbe(name: "route-assignment-" + item.id))
            #endif
    }

    private var assignments: some View {
        let isNode = routeTab == 2
        let rows = routes
        let matches = visibleNodes
        return VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 12) {
                Text(["实例分配", "账号分配", "代理节点"][routeTab]).font(.system(size: 16, weight: .bold))
                Text(["桌面版和 CLI 使用实例代理", "账号代理优先用于授权、额度查询和后台任务", "仅监听本机，不修改系统代理"][routeTab])
                    .font(.callout).foregroundStyle(DockInk.muted)
            }
            VStack(spacing: 0) {
                if isNode {
                    routeColumns(["节点名称", "协议", "本机端口", "运行状态"])
                    ForEach(matches) { node in
                        let port = engine?.ports[node.id]
                        Divider()
                        HStack(spacing: 12) {
                            Text(node.name).fontWeight(.semibold).frame(maxWidth: .infinity, alignment: .leading).help(
                                node.name)
                            if !compact { Text(node.kind).frame(width: 86, alignment: .leading) }
                            Text(port.map(String.init) ?? "—").frame(maxWidth: .infinity, alignment: .leading)
                            Text(port == nil ? "已停止" : "运行中").foregroundStyle(
                                port == nil ? DockInk.muted : DockInk.green
                            )
                            .frame(width: compact ? 86 : 120, alignment: .leading)
                            Button("检测出口") { manager = .check(node) }.buttonStyle(DockButton(width: 104))
                                .disabled(engine?.installed != true)
                        }.padding(.horizontal, 18).lineLimit(1).frame(height: 64)
                    }
                } else {
                    routeColumns(accountMode ? ["账号", "绑定状态", "绑定实例", "后台任务"] : ["实例", "运行状态", "客户端网络", "后台任务"])
                    ForEach(rows) { item in
                        Divider()
                        assignment(item)
                    }
                }
                if isNode ? matches.isEmpty : rows.isEmpty {
                    Text(!search.isEmpty ? "没有匹配的结果" : ["还没有实例", "还没有账号", "尚未导入节点"][routeTab])
                        .foregroundStyle(DockInk.muted).frame(maxWidth: .infinity, minHeight: 134)
                }
            }.clipShape(RoundedRectangle(cornerRadius: 12)).dockPanel()
            HStack {
                Label(
                    ["更改客户端代理后，请重启实例。后台代理在下次执行任务时生效。", "未指定账号代理时，后台任务使用绑定实例的网络。", "节点配置以明文保存在本机，请勿共享数据目录。"][routeTab],
                    systemImage: "info.circle")
                Spacer(minLength: 0)
                if !isNode {
                    Button("查看节点") { routeTab = 2 }.buttonStyle(.plain).foregroundStyle(DockInk.blue).fixedSize()
                }
            }.font(.callout).foregroundStyle(DockInk.muted).padding(14).background(
                DockInk.rail, in: RoundedRectangle(cornerRadius: 9))
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            if let unit {
                instanceRoutes(unit)
            } else {
                toolbar
                scopes
                ScrollView {
                    VStack(alignment: .leading, spacing: 26) {
                        engineCard
                        assignments
                            #if LAYOUT_TEST
                            .background(LayoutProbe(name: "route-table-\(routeTab)").id(routeTab))
                            #endif
                    }
                }
                .onGeometryChange(for: Bool.self) {
                    $0.size.width < 670
                } action: {
                    compact = $0
                }
                .task(id: manager?.id) {
                    guard manager == nil else { return }
                    let status = await Task.detached { try? ProxyEngine.shared.status() }.value
                    guard !Task.isCancelled else { return }
                    engine = status
                    nodes = status?.nodes ?? []
                    nodeError = status == nil
                }
            }
        }.padding(.horizontal, unit == nil ? 32 : 0).padding(.top, unit == nil ? 13 : 0).padding(.bottom, 18)
            .disabled(workspace.busy)
            .sheet(item: $routeSheet) { editRoutes($0) }
            .sheet(item: $manager) { NodeManager(entry: $0) }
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
