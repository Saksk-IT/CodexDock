import SwiftUI
import Network
import UniformTypeIdentifiers

struct LibraryView: View {
    @ObservedObject var workspace: Workspace
    let edit: (Draft) -> Void
    @State private var search = ""
    @State private var scope = LibraryScope()
    @State private var managing = false
    @State private var managed: [Instance] = []
    @State private var sort = 1
    @State private var marked: Set<String> = []
    @State private var exportScope: ExportScope?
    @State private var importing = false
    @State private var receipt: RefreshProgress?
    @State private var watchingRefresh = false
    @State private var tasks = false
    @State private var width: CGFloat = 0
    @AppStorage("libraryCards") private var cards = true
    private var wide: Bool { width >= 790 }

    private var accountTabs: some View {
        let keys = [0, 8, 2, 5]
        let names = zip(["全部", "已绑定", "备用", "待处理"], keys).map { title, key in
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
            case 1, 2: return SharedCore.accountSortKey(limits?.shortReset, reset: true, descending: sort == 2, now: now)
            case 3: return SharedCore.accountSortKey(limits?.short)
            default: return SharedCore.accountSortKey(limits?.week)
            }
        }
        return matching.sorted { key($0) < key($1) }
    }

    private func table(_ visible: [Instance], _ selected: [Instance]) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Toggle(
                    "全选",
                    isOn: Binding(
                        get: { selected.count == visible.count },
                        set: { marked = $0 ? Set(visible.map(\.id)) : [] })
                )
                .labelsHidden().toggleStyle(DockCheckStyle(partial: !selected.isEmpty && selected.count < visible.count)).frame(width: 20)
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
    }

    private func header(_ visible: [Instance], selected: [Instance], targets: [Instance]) -> some View {
        HStack(spacing: 10) {
            Text("账号库").font(.system(size: 26, weight: .bold)).frame(height: 35)
                #if LAYOUT_TEST
                .background(LayoutProbe(name: "library-title"))
                #endif
            if width >= 570 { Text("\(workspace.library.count) 个账号").foregroundStyle(DockInk.muted) }
            Spacer(minLength: 0)
            Button("导入", systemImage: "tray.and.arrow.up") { importing = true }
                .buttonStyle(DockButton(width: 92))
            if wide {
                Button("导出", systemImage: "tray.and.arrow.down") {
                    exportScope = ExportScope(visible: visible, selected: selected)
                }.buttonStyle(DockButton(width: 92)).disabled(visible.isEmpty)
            }
            Button(selected.isEmpty ? "刷新验证" : "刷新所选", systemImage: "arrow.clockwise") {
                workspace.enqueue(targets)
                watchingRefresh = workspace.refreshSummary?.finished == false
            }.buttonStyle(DockButton(width: 116)).disabled(targets.isEmpty || workspace.state?.cli == nil)
            Button("添加账号", systemImage: "plus") { edit(.account()) }
                .buttonStyle(DockButton(kind: .main, width: 116))
        }
    }

    private func filters(_ visible: [Instance], _ selected: [Instance]) -> some View {
        HStack(spacing: 10) {
            LibraryFilters(scope: $scope, sort: $sort, items: workspace.library, wide: wide)
            Spacer(minLength: 0)
            Menu {
                Button("新建批量任务…") { tasks = true }.disabled(visible.isEmpty || scope.status == 4)
                Button(!visible.isEmpty && selected.count == visible.count ? "取消全选" : "全选") {
                    marked = selected.count == visible.count ? [] : Set(visible.map(\.id))
                }.disabled(visible.isEmpty)
                Button("编辑所选账号…") { managed = selected; managing = true }.disabled(selected.isEmpty)
                Button(selected.isEmpty ? "导出当前结果…" : "导出所选账号…") {
                    exportScope = ExportScope(visible: visible, selected: selected)
                }.disabled(visible.isEmpty)
                if !workspace.batch.isEmpty { Button("停止排队") { workspace.cancelQueue() } }
            } label: {
                Text(selected.isEmpty ? "批量任务" : "已选 \(selected.count) · 批量任务")
                    .foregroundStyle(DockInk.blue).fontWeight(.medium).lineLimit(1)
            }.menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).padding(.trailing, width > 870 ? 34 : 0)
            HStack(spacing: 0) {
                ForEach([true, false], id: \.self) { mode in
                    Button { cards = mode } label: {
                        Image(systemName: mode ? "square.grid.2x2" : "list.bullet")
                            .foregroundStyle(cards == mode ? DockInk.blue : DockInk.muted)
                            .frame(width: 34, height: 28)
                            .background(cards == mode ? DockInk.panel : .clear, in: RoundedRectangle(cornerRadius: 6))
                            .contentShape(Rectangle())
                    }.buttonStyle(.plain).help(mode ? "账号墙" : "列表视图")
                        .accessibilityLabel(mode ? "账号墙" : "列表视图")
                        .accessibilityAddTraits(cards == mode ? .isSelected : [])
                        #if LAYOUT_TEST
                        .background(SidebarProbe(key: mode ? "wall-mode" : "table-mode"))
                        #endif
                }
            }.padding(3).background(DockInk.line, in: RoundedRectangle(cornerRadius: 8))
        }
    }

    var body: some View {
        let visible = rows
        let selected = visible.filter { marked.contains($0.id) }
        let targets = (selected.isEmpty ? visible : selected).filter { $0.hasLogin && !$0.options.archived }
        VStack(alignment: .leading, spacing: 0) {
            header(visible, selected: selected, targets: targets)
            HStack(spacing: 8) {
                accountTabs
                Spacer(minLength: 0)
                DockSearchField(prompt: width >= 640 ? "搜索账号、实例、标签或备注" : "搜索账号", text: $search)
                    .frame(maxWidth: 290)
            }.background(alignment: .bottom) { DockInk.line.frame(height: 1) }.padding(.top, 20)
            filters(visible, selected).padding(.top, 18).padding(.bottom, 22)
            RefreshSummary(workspace: workspace)
            if visible.isEmpty {
                ContentUnavailableView(workspace.library.isEmpty ? "还没有账号" : "没有匹配的账号", systemImage: "person.2",
                    description: Text(workspace.library.isEmpty ? "添加邮箱或导入账号文件，授权后即可绑定实例。" : "试试清除搜索或调整筛选条件。"))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if cards {
                let count = width >= 720 ? 3 : (width >= 450 ? 2 : 1)
                let gap: CGFloat = width >= 900 ? 16 : 10
                ScrollView {
                    LazyVGrid(columns: Array(repeating: GridItem(.flexible(minimum: 0), spacing: gap), count: count), spacing: gap) {
                        ForEach(visible) { item in
                            LibraryRow(workspace: workspace, item: item, marked: $marked) { edit(Draft(item)) }
                        }
                    }
                }
            } else {
                if width < 870 {
                    ScrollView(.horizontal) { table(visible, selected).frame(width: 880) }
                } else {
                    table(visible, selected)
                }
                Spacer(minLength: 10)
                HStack {
                    Text("显示 \(visible.count) / \(workspace.library.count) 个账号").foregroundStyle(DockInk.muted)
                    Spacer()
                    Button("查看任务记录  ›") { workspace.selection = "activities" }.buttonStyle(.plain).foregroundStyle(DockInk.blue)
                }.font(.system(size: 13))
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .pageInset()
        .disabled(workspace.busy)
        .sheet(isPresented: $managing) {
            BatchEditor(workspace: workspace, items: managed) { marked.removeAll() }
        }
        .sheet(isPresented: $tasks) { TaskComposer(workspace: workspace, items: selected.isEmpty ? visible : selected, chooseAccounts: selected.isEmpty) }
        .sheet(isPresented: $importing) { ImportAccounts(workspace: workspace, imported: showImported) }
        .sheet(item: $exportScope) { scope in ExportAccounts(workspace: workspace, scope: scope) }
        .onChange(of: search) { marked.removeAll() }
        .onChange(of: scope) { marked.removeAll() }
        .onChange(of: workspace.refreshSummary?.finished) { _, finished in
            if watchingRefresh && finished == true {
                watchingRefresh = false
                receipt = workspace.refreshSummary
                workspace.refreshSummary = nil
            }
        }
        .sheet(item: $receipt) { result in
            RefreshReceipt(result: result) {
                receipt = nil
                workspace.openFailures = result.failed > 0
                workspace.selection = "activities"
            }
        }
    }

    private func showImported() {
        search = ""
        scope = LibraryScope()
        marked.removeAll()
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
            if !item.options.archived && workspace.related(item) == nil && item.binding != nil {
                Button("绑定实例…") { binding = true }.disabled(workspace.occupied(item))
            }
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
                            Capsule().fill(color)
                                .frame(width: (width - 72) * max(0, min(1, value / 100)), height: 5)
                        }
                }
            }
            if value != nil { Text(hint).font(.system(size: 11)).foregroundStyle(DockInk.muted) }
        }.frame(width: width, alignment: .leading)
    }

    private var tableRow: some View {
        let info = workspace.accounts[item.id]
        let previous = workspace.previousQuota(item)
        let status = previous == nil ? workspace.quotaStatus(item) : "重新授权"
        let trial = info?.skydive.flatMap { SharedCore.skydiveStatus($0, now: Date()) == nil ? $0.trial : nil }
        let labels =
            [
                info?.plan?.lowercased() == "plus" ? "Plus" : info?.plan, item.options.group.isEmpty ? nil : item.options.group,
                item.options.flagged ? "降智" : nil,
            ].compactMap { $0 } + item.options.tags
        return HStack(spacing: 8) {
            Toggle(
                item.name,
                isOn: Binding(
                    get: { marked.contains(item.id) },
                    set: { if $0 { marked.insert(item.id) } else { marked.remove(item.id) } })
            )
            .labelsHidden().toggleStyle(DockCheckStyle()).frame(width: 20)
            Button {
                viewing = true
            } label: {
                VStack(alignment: .leading, spacing: 4) {
                    Text(info?.email ?? item.email ?? item.name).fontWeight(.semibold).truncationMode(.middle)
                    Text(labels.joined(separator: "   ")).font(.system(size: 11)).foregroundStyle(DockInk.muted)
                }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }.buttonStyle(.plain).help(item.name + "\n" + subtitle)
            assignment.buttonStyle(.plain).frame(width: 120, alignment: .leading)
            if let previous {
                balance(previous.short, previous.caption, DockInk.muted, 132)
                balance(previous.week, previous.caption, DockInk.muted, 124)
                balance(previous.sky, "上次结果", DockInk.muted, 104)
            } else {
                balance(info?.limits?.short, SharedCore.accountCardHint(info?.limits?.short, reset: info?.limits?.shortReset, now: Date(),
                    wakeable: item.ownerId == nil && item.hasLogin && !item.options.archived &&
                        info?.limits.map { SharedCore.canWake($0, flagged: item.options.flagged, now: Date().timeIntervalSince1970) } == true), DockInk.palette[0], 132)
                balance(info?.limits?.week, SharedCore.accountCardHint(info?.limits?.week, reset: info?.limits?.weekReset, now: Date()), DockInk.palette[1], 124)
                balance(trial?.remaining, trial?.estimate ?? "", DockInk.blue, 104, text: trial?.percentage)
            }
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
        }.font(.system(size: 13)).lineLimit(1).padding(.horizontal, 16).frame(height: 57)
            .background(marked.contains(item.id) ? DockInk.tint : Color.clear)
    }

    @ViewBuilder private var assignment: some View {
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
                        if table, let idx = workspace.active.firstIndex(where: { $0.id == owner.id }) {
                            UnitNumber(number: idx + 1, size: 20)
                        }
                        Text(owner.name)
                    }
                }.help(owner.name)
            }
        } else if item.binding != nil {
            Button(table ? "备用" : "备用账号") { binding = true }.disabled(workspace.occupied(item)).help("绑定实例")
        } else {
            Text("未绑定").foregroundStyle(DockInk.muted)
        }
    }

    private func meter(_ title: String, _ value: Double?, _ color: Color, _ hint: String, text: String? = nil) -> some View {
        GeometryReader { geo in
            let compact = geo.size.width < 250
            HStack(spacing: 0) {
                Text(title).font(.system(size: compact ? 12 : 13)).foregroundStyle(DockInk.text)
                    .frame(width: compact ? 54 : 68, alignment: .leading)
                MeterLine(value: value, tone: color, height: 5).frame(width: geo.size.width * (compact ? 0.21 : 0.245))
                Text(text ?? percent(value)).font(.system(size: compact ? 13 : 14, weight: .bold))
                    .monospacedDigit().frame(width: compact ? 44 : 50, alignment: .trailing)
                Spacer(minLength: 4)
                Text(hint).font(.system(size: 12)).foregroundStyle(DockInk.muted).minimumScaleFactor(0.72).help(hint)
            }.frame(width: geo.size.width, height: 39)
        }.frame(height: 39)
            .accessibilityElement(children: .combine)
            #if LAYOUT_TEST
            .background(LayoutProbe(name: "wall-\(title)-\(item.id)"))
            #endif
    }

    private func meters(_ info: Account?, now: Date) -> some View {
        let q = info?.limits
        let wake = item.ownerId == nil && !item.options.archived && item.hasLogin &&
            q.map { SharedCore.canWake($0, flagged: item.options.flagged, now: now.timeIntervalSince1970) } == true
        let status = info?.skydive.flatMap { SharedCore.skydiveStatus($0, now: now) }
        let trial = status == nil ? info?.skydive?.trial : nil
        return VStack(spacing: 0) {
            meter("5 小时", q?.short, DockInk.palette[0],
                  SharedCore.accountCardHint(q?.short, reset: q?.shortReset, now: now, wakeable: wake))
            meter("本周", q?.week, DockInk.palette[1],
                  SharedCore.accountCardHint(q?.week, reset: q?.weekReset, now: now))
            meter("Skydive", trial?.remaining, DockInk.blue, trial?.estimate ?? status ?? "", text: trial?.percentage)
                .help(trial?.resetText ?? status ?? "暂无 Skydive 额度")
        }
    }

    private var card: some View {
        let info = workspace.quotaInfo(item)
        let email = info?.email ?? item.email ?? item.name
        let previous = workspace.previousQuota(item)
        let status = previous == nil ? workspace.quotaStatus(item) : "重新授权"
        let selected = marked.contains(item.id)
        return VStack(spacing: 0) {
            HStack(spacing: 8) {
                Toggle(email, isOn: Binding(get: { marked.contains(item.id) }, set: { on in
                    if on { marked.insert(item.id) } else { marked.remove(item.id) }
                })).labelsHidden().toggleStyle(DockCheckStyle())
                Button { viewing = true } label: {
                    Text(email).font(.system(size: 13, weight: .semibold)).truncationMode(.middle)
                        .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }.buttonStyle(.plain).help(email + "\n" + subtitle + "\n" + item.options.tags.joined(separator: " · "))
                if item.options.favorite { Image(systemName: "star.fill").foregroundStyle(.yellow) }
                if item.options.flagged || QualityMark.date(item) != nil {
                    Image(systemName: item.options.flagged ? "flag.fill" : "flag")
                        .foregroundStyle(item.options.flagged ? DockInk.orange : DockInk.muted)
                        .help((item.options.flagged ? "降智" : "没降智") +
                              (QualityMark.date(item).map { " · " + QualityMark.label($0) } ?? ""))
                }
                actions
            }.frame(height: 28).padding(.top, 12)
            HStack(spacing: 10) {
                if let plan = info?.plan, !plan.isEmpty {
                    Text(plan.lowercased() == "plus" ? "Plus" : plan)
                        .font(.system(size: 12, weight: .medium)).foregroundStyle(DockInk.blue)
                        .padding(.horizontal, 8).frame(height: 22).background(DockInk.tint, in: RoundedRectangle(cornerRadius: 6))
                }
                assignment.buttonStyle(.plain).foregroundStyle(DockInk.muted)
                    .frame(maxWidth: .infinity, alignment: .leading).truncationMode(.middle)
                HStack(spacing: 7) {
                    Circle().frame(width: 7, height: 7)
                    Text(status.isEmpty ? "已验证" : status).font(.system(size: 12, weight: .medium))
                }.foregroundStyle(status.isEmpty ? DockInk.palette[0] : DockInk.orange).help(subtitle)
            }.frame(height: 34)
            DockInk.line.frame(height: 1).padding(.top, 5)
            Group {
                if let previous {
                    VStack(spacing: 0) {
                        meter("5 小时", previous.short, DockInk.muted, previous.caption)
                        meter("本周", previous.week, DockInk.muted, previous.caption)
                        meter("Skydive", previous.sky, DockInk.muted, previous.caption)
                    }
                } else {
                    TimelineView(.periodic(from: .now, by: 60)) { tick in meters(info, now: tick.date) }
                }
            }.padding(.top, 6)
            Spacer(minLength: 0)
        }.font(.system(size: 13)).lineLimit(1).padding(.horizontal, 16)
            .frame(maxWidth: .infinity).frame(height: 214)
            .background(selected ? DockInk.tint : Color.clear, in: RoundedRectangle(cornerRadius: 12))
            .dockPanel().overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(selected ? DockInk.blue : .clear))
            #if LAYOUT_TEST
            .background(LayoutProbe(name: "wall-card-" + item.id))
            #endif
    }

    var body: some View {
        Group {
            if table { tableRow } else { card }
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
    @State private var nodeError = false
    @State private var measured = [String: Int]()
    @State private var testsShown = false
    @State private var systemProbe = false
    @State private var systemResult = ""
    @State private var systemBusy = false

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
        client = route ?? item.options.proxy
        taskRoute = item.options.taskProxy
        routeSheet = item
    }

    private func probe(_ item: Instance, _ value: String) {
        #if LAYOUT_TEST
        if workspace.layoutNetwork != nil { return }
        #endif
        if value.isEmpty {
            systemProbe = true
        } else if let node = nodes.first(where: { $0.route == value }) {
            manager = .check(node)
        } else if value == item.options.proxy && value != "direct" {
            pending = ["proxy-ip", item.id, "client", item.id + "client" + value]
            confirming = true
        }
    }

    private func checkSystemNetwork() {
        guard !systemBusy else { return }
        systemBusy = true
        systemResult = ""
        Task {
            defer { systemBusy = false }
            let configuration = URLSessionConfiguration.ephemeral
            configuration.httpShouldSetCookies = false
            configuration.urlCredentialStorage = nil
            configuration.timeoutIntervalForResource = 12
            let session = URLSession(configuration: configuration)
            defer { session.invalidateAndCancel() }
            let start = ProcessInfo.processInfo.systemUptime
            do {
                let (data, response) = try await session.data(from: URL(string: "https://api.ipify.org")!)
                guard (response as? HTTPURLResponse)?.statusCode == 200, data.count <= 128,
                      let ip = String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines),
                      IPv4Address(ip) != nil || IPv6Address(ip) != nil else {
                    throw LaunchError(message: "出口服务没有返回有效的 IP 地址。")
                }
                let elapsed = Int((ProcessInfo.processInfo.systemUptime - start) * 1000)
                measured[""] = elapsed
                systemResult = "出口 IP \(ip)，耗时 \(elapsed) 毫秒"
            } catch {
                measured[""] = nil
                systemResult = error.localizedDescription
            }
        }
    }

    private func networkRow(_ item: Instance, _ title: String, _ kind: String, _ value: String) -> some View {
        let used = workspace.currentNetwork(item) == value
        let selected = !used && value == item.options.proxy
        let tint = used ? DockInk.green : DockInk.blue
        let available = value != "direct" && (!value.hasPrefix("node:") ||
            (engine?.installed == true && nodes.contains { $0.route == value }))
        return HStack(spacing: 10) {
            Image(systemName: value.isEmpty ? "wifi" : "globe").foregroundStyle(DockInk.muted)
            Text(title).fontWeight(.semibold).frame(maxWidth: .infinity, alignment: .leading).help(title)
            Text(kind).foregroundStyle(DockInk.text).frame(maxWidth: .infinity, alignment: .leading)
            if !compact {
                Text(measured[value].map { "\($0) ms" } ?? (value.isEmpty ? "—" : "未检测"))
                    .frame(maxWidth: .infinity, alignment: .leading).foregroundStyle(DockInk.muted)
            }
            Group {
                if used || selected {
                    Text(used ? "当前使用" : "下次启动").font(.system(size: 12, weight: .medium)).foregroundStyle(tint)
                        .padding(.horizontal, 8).padding(.vertical, 4)
                        .background(tint.opacity(0.11), in: RoundedRectangle(cornerRadius: 5))
                } else { Text("—").foregroundStyle(DockInk.muted) }
            }.frame(maxWidth: .infinity, alignment: .leading)
            Button("检测出口") { probe(item, value) }
                .buttonStyle(.plain).foregroundStyle(DockInk.blue).disabled(!available || systemBusy)
                .frame(width: compact ? 74 : 112)
        }.padding(.horizontal, 20).frame(height: 60).lineLimit(1).font(.system(size: 13))
            .contentShape(Rectangle())
            .contextMenu {
                Button("设置代理") { choose(item, route: value) }
                Button("检测出口") { probe(item, value) }.disabled(!available || systemBusy)
            }
    }

    private func networkStatus(_ item: Instance) -> some View {
        let compactRow = compact
        let current = workspace.currentNetwork(item)
        let next = item.options.proxy
        return HStack(spacing: compactRow ? 12 : 28) {
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 14) {
                    Image(systemName: "globe").font(.title2).frame(width: 42, height: 42)
                        .foregroundStyle(DockInk.palette[0]).background(
                            DockInk.green.opacity(0.11), in: RoundedRectangle(cornerRadius: 10))
                    VStack(alignment: .leading, spacing: 8) {
                        Text("当前网络").font(.system(size: 12)).foregroundStyle(DockInk.muted)
                        Text(workspace.networkTitle(item)).font(.system(size: 19, weight: .bold))
                    }
                }
                Text("桌面版和 CLI 使用同一网络").font(.system(size: 12)).foregroundStyle(DockInk.muted)
            }.frame(maxWidth: .infinity, alignment: .leading)
            DockInk.line.frame(width: 1, height: 90)
            VStack(alignment: .leading, spacing: 12) {
                Text("下次启动").font(.system(size: 12)).foregroundStyle(DockInk.muted)
                Text(next.isEmpty ? "默认网络" : item.options.route).font(.system(size: 19, weight: .bold))
                Text(item.pid == nil ? "下次启动时应用" : "当前连接保持不变").font(.system(size: 12)).foregroundStyle(DockInk.muted)
            }.frame(maxWidth: .infinity, alignment: .leading)
            VStack(spacing: 18) {
                Button("设置代理", systemImage: "slider.horizontal.3") { choose(item) }
                    .buttonStyle(DockButton(width: compactRow ? 108 : 150))
                Button("检测出口", systemImage: "globe") { if let current { probe(item, current) } }
                    .buttonStyle(.plain).foregroundStyle(DockInk.blue)
                    .disabled(systemBusy || current == nil || current == "direct" ||
                        (current != next && current != "" && !nodes.contains(where: { $0.route == current })))
            }
        }.lineLimit(1).padding(.horizontal, compactRow ? 16 : 22).frame(height: 140).dockPanel()
    }

    private func instanceRoutes(_ item: Instance) -> some View {
        let task = background(item)
        return VStack(alignment: .leading, spacing: 20) {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    networkStatus(item)
                    HStack {
                        Text("可用网络").font(.system(size: 16, weight: .bold))
                        Text(nodeError ? "暂时无法读取本机节点" : "默认网络和 \(nodes.count) 个代理节点")
                            .font(.system(size: 12)).foregroundStyle(DockInk.muted)
                    }.padding(.top, 10)
                    VStack(spacing: 0) {
                        HStack(spacing: 10) {
                            Text("网络名称").frame(maxWidth: .infinity, alignment: .leading)
                            Text("协议").frame(maxWidth: .infinity, alignment: .leading)
                            if !compact { Text("最近检测").frame(maxWidth: .infinity, alignment: .leading) }
                            Text("使用情况").frame(maxWidth: .infinity, alignment: .leading)
                            Text("操作").frame(width: compact ? 74 : 112)
                        }.font(.system(size: 12, weight: .medium)).foregroundStyle(DockInk.muted)
                            .padding(.horizontal, 20).frame(height: 44).background(DockInk.rail)
                        networkRow(item, "默认网络", "跟随系统", "")
                        if !item.options.proxy.isEmpty && !nodes.contains(where: { $0.route == item.options.proxy }) {
                            DockInk.line.frame(height: 1).padding(.horizontal, 16)
                            networkRow(item, item.options.route, item.options.proxy == "direct"
                                ? "直连" : item.options.proxy.hasPrefix("node:") ? "节点缺失" : "HTTP", item.options.proxy)
                        }
                        ForEach(nodes) { node in
                            DockInk.line.frame(height: 1).padding(.horizontal, 16)
                            networkRow(item, node.name, node.kind, node.route)
                        }
                    }.clipShape(RoundedRectangle(cornerRadius: 12)).dockPanel()
                    if !systemResult.isEmpty { Text(systemResult).textSelection(.enabled).foregroundStyle(DockInk.muted) }
                    if !item.options.proxy.isEmpty || !task.route.isEmpty {
                        if let status = results[item.id + "client" + item.options.proxy] {
                            Text(status).textSelection(.enabled).foregroundStyle(DockInk.muted)
                        }
                    }
                }
            }
            HStack {
                Label("设置只影响「\(item.name)」。账号任务使用独立代理时，仍按账号设置连接。", systemImage: "info.circle")
                    .foregroundStyle(DockInk.muted).font(.system(size: 12))
                Spacer(minLength: 4)
                if !item.options.proxy.isEmpty || !task.route.isEmpty {
                    Button { testsShown = true } label: { Image(systemName: "ellipsis").frame(width: 26, height: 20) }
                        .buttonStyle(.plain).foregroundStyle(DockInk.muted)
                        .help("后台任务与端口检测").accessibilityLabel("后台任务与端口检测")
                        .popover(isPresented: $testsShown) {
                            VStack(alignment: .leading, spacing: 14) {
                                Text("后台任务与端口检测").font(.headline)
                                route(item, "客户端", "client", item.options.route, item.options.proxy)
                                route(item, "后台任务", "task", task.label, task.route)
                            }.padding(18).frame(width: 460)
                        }
                }
            }
        }
        .onGeometryChange(for: Bool.self) { $0.size.width < 670 } action: { compact = $0 }
        .task(id: manager?.id) {
            guard manager == nil else { return }
            await loadNodes()
        }
        .confirmationDialog("通过默认网络检测出口 IP？", isPresented: $systemProbe, titleVisibility: .visible) {
            Button("检测出口") { checkSystemNetwork() }
        } message: {
            Text("将使用系统网络设置访问 api.ipify.org，服务方可看到出口地址。请求不携带账号或登录信息。")
        }
    }

    private func loadNodes() async {
        #if LAYOUT_TEST
        if let sample = workspace.layoutNetwork {
            engine = sample
            nodes = sample.nodes
            return
        }
        #endif
        let status = await Task.detached { try? ProxyEngine.shared.status() }.value
        guard !Task.isCancelled else { return }
        engine = status
        nodes = status?.nodes ?? []
        nodeError = status == nil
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
                        : "\(nodes.count) 个节点  ·  系统路由  ·  Apple Silicon"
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
            if !compact { Text(columns[1]).frame(width: 126, alignment: .leading) }
            Text(columns[2]).frame(maxWidth: .infinity, alignment: .leading)
            Text(columns[3]).frame(width: compact ? 90 : 176, alignment: .leading)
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
                        .frame(width: 126, alignment: .leading).foregroundStyle(DockInk.muted)
                } else if !compact {
                    HStack(spacing: 6) {
                        Circle().frame(width: 7, height: 7)
                        Text(running ? "运行中" : "已停止")
                    }.frame(width: 126, alignment: .leading).foregroundStyle(running ? DockInk.green : DockInk.muted)
                }
                let current = workspace.currentNetwork(item)
                let changed = running && current != item.options.proxy
                let next = item.options.proxy.isEmpty ? "默认网络" : item.options.route
                let title = accountMode ? workspace.related(item)?.name ?? "—" : workspace.networkTitle(item)
                Text(title).frame(maxWidth: .infinity, alignment: .leading).help(title)
                let detail = accountMode ? task.label : !running ? "使用所选节点" : changed ? next : "保持当前网络"
                Text(detail).help(detail).frame(width: compact ? 90 : 176, alignment: .leading)
                    .foregroundStyle(!accountMode && changed ? DockInk.blue : DockInk.muted)
                Button("设置代理", systemImage: "globe") {
                    if accountMode { edit(item) } else { choose(item) }
                }.buttonStyle(DockButton(width: 104))
            }.lineLimit(1).frame(minHeight: 48)
            if accountMode && !task.route.isEmpty && task.route != "direct" {
                route(item, "账号代理", "task", task.label, task.route)
            }
        }.padding(.horizontal, 18).padding(.vertical, 16)
            .contextMenu {
                if !accountMode { Button("查看网络与检测端口") { workspace.selection = item.id; workspace.detailTab = 3 } }
            }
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
                            if !compact { Text(node.kind).frame(width: 126, alignment: .leading) }
                            Text(port.map(String.init) ?? "—").frame(maxWidth: .infinity, alignment: .leading)
                            Text(port == nil ? "已停止" : "运行中").foregroundStyle(
                                port == nil ? DockInk.muted : DockInk.green
                            )
                            .frame(width: compact ? 90 : 176, alignment: .leading)
                            Button("检测出口") { manager = .check(node) }.buttonStyle(DockButton(width: 104))
                                .disabled(engine?.installed != true)
                        }.padding(.horizontal, 18).lineLimit(1).frame(height: 64)
                    }
                } else {
                    routeColumns(accountMode ? ["账号", "绑定状态", "绑定实例", "后台任务"] : ["实例", "运行状态", "当前网络", "下次启动"])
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
                    ["运行中的实例将在下次启动时使用新节点，当前连接保持不变。", "未指定账号代理时，后台任务使用绑定实例的网络。", "节点配置以明文保存在本机，请勿共享数据目录。"][routeTab],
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
                    $0.size.width < 758
                } action: {
                    compact = $0
                }
                .task(id: manager?.id) {
                    guard manager == nil else { return }
                    await loadNodes()
                }
                HStack {
                    Text("账号任务优先使用专用节点，其次跟随绑定实例。").foregroundStyle(DockInk.muted)
                    Spacer()
                    Button("查看任务记录  ›") { workspace.selection = "activities" }
                        .buttonStyle(.plain).foregroundStyle(DockInk.blue)
                }.font(.system(size: 12)).padding(.bottom, 8)
            }
        }.padding(.horizontal, unit == nil ? 32 : 0).padding(.top, unit == nil ? 13 : 0).padding(.bottom, 18)
            .disabled(workspace.busy)
            .sheet(item: $routeSheet) { item in
                InstanceRoutePanel(workspace: workspace, item: item, nodes: nodes, client: $client, backgroundRoute: $taskRoute)
            }
            .sheet(item: $manager) { entry in
                NodeManager(entry: entry) { key, duration in measured[key] = duration }
            }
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
                let start = ProcessInfo.processInfo.systemUptime
                let result = try await Task.detached { try Runtime.call(arguments) }.value
                results[key] = try JSONDecoder().decode([String: String].self, from: result)["message"]
                if arguments.first == "proxy-ip", let unit, key == unit.id + "client" + unit.options.proxy {
                    measured[unit.options.proxy] = Int((ProcessInfo.processInfo.systemUptime - start) * 1000)
                }
            } catch { results[key] = error.localizedDescription }
        }
    }
}
