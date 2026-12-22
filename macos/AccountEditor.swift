import SwiftUI

struct AccountDetails: View {
    @ObservedObject var workspace: Workspace
    let id: String
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("账号详情").font(.title2.bold())
                Spacer()
                Button("完成") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            if let row = workspace.library.first(where: { $0.id == id }) {
                HStack {
                    Label(row.name, systemImage: "person.crop.circle").font(.headline).lineLimit(1)
                        .textSelection(.enabled).truncationMode(.middle)
                    Spacer()
                    Text(workspace.related(row).map { "已绑定 · " + $0.name } ?? "未绑定")
                        .foregroundStyle(.secondary).lineLimit(1)
                }
                if let date = QualityMark.date(row) {
                    Label("\(row.options.flagged ? "降智" : "没降智") · 最近标记于 \(QualityMark.label(date))", systemImage: "flag")
                        .font(.callout).foregroundStyle(.secondary)
                }
                ScrollView { AccountView(workspace: workspace, item: row).padding(.trailing, 6) }
            }
        }.padding(22).frame(width: 570, height: 524)
    }
}

struct AccountEditor: View {
    @Environment(\.dismiss) private var dismiss
    @State var draft: Draft
    @ObservedObject var workspace: Workspace
    var unit: Instance?
    @State private var tagText = ""
    @State private var custom = false
    @State private var problem: String?

    private var row: Instance? { workspace.library.first { $0.id == draft.original } }
    private var email: String { (draft.email ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }

    @State private var editingTags = false
    @State private var editingDetails = false
    @State private var editingSecrets = false
    @State private var authorize = true
    private var adding: Bool { draft.original == nil }
    private var groups: [String] {
        Set(workspace.library.map(\.options.group).filter { !$0.isEmpty }).sorted()
    }

    private var inheritedRoute: String {
        guard let unit else { return "跟随绑定实例" }
        let task = unit.options.taskProxy
        let route = task.isEmpty ? unit.options.proxy : task
        let label = route.isEmpty ? "默认网络" : (route == "direct" ? "直连" : ProxyEngine.label(route))
        return "跟随实例  ·  " + label
    }

    var body: some View {
        let title = unit.map { "账号资料  ·  " + $0.name } ?? "账号资料"
        DockEditor(title: adding ? "添加账号" : title,
                   submit: adding ? (authorize ? "添加并授权" : "添加账号") : "保存资料",
                   disabled: !email.contains("@") || !tagText.isEmpty || (custom && draft.options.taskProxy.isEmpty),
                   message: problem, warning: true, notice: "私密资料可能以明文保存在本机，请勿共享。", save: save) {
            DockField("登录邮箱") {
                TextField("登录邮箱", text: Binding(get: { draft.email ?? "" }, set: { draft.email = $0 }))
                    .autocorrectionDisabled().disabled(row?.hasLogin == true && row?.email != nil).dockInput()
            }
            DockField("显示名称") {
                TextField("留空使用邮箱", text: $draft.name).dockInput()
            }
            DockField("账号分组") {
                HStack {
                    TextField("未分组", text: $draft.options.group)
                    Menu {
                        Button("未分组") { draft.options.group = "" }
                        ForEach(groups, id: \.self) { group in Button(group) { draft.options.group = group } }
                    } label: {
                        Image(systemName: "chevron.down").font(.caption).foregroundStyle(DockInk.muted)
                    }.menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).accessibilityLabel("选择分组")
                }.dockInput()
            }
            DockField("标签") {
                Button { editingTags = true } label: {
                    HStack {
                        Text(draft.options.tags.isEmpty ? "添加标签" : draft.options.tags.joined(separator: "、")).lineLimit(1)
                        Spacer()
                        Image(systemName: "tag").foregroundStyle(DockInk.muted)
                    }.dockInput().contentShape(Rectangle())
                }.buttonStyle(.plain).popover(isPresented: $editingTags) {
                    TagEditor(tags: $draft.options.tags, text: $tagText).padding(16).frame(width: 358)
                }
            }
            DockField("账号代理") {
                DockRouteField(inherit: inheritedRoute, forward: unit != nil, address: $draft.options.taskProxy, custom: $custom)
            }
            HStack {
                Button("本机私密资料", systemImage: "lock") { editingSecrets = true }
                    .disabled(!email.contains("@")).padding(.leading, 8)
                Spacer()
                Button { editingDetails = true } label: {
                    Image(systemName: "ellipsis").frame(width: 30, height: 30).contentShape(Rectangle())
                }.help("备注、置顶和标记").accessibilityLabel("更多账号选项").popover(isPresented: $editingDetails) {
                    VStack(alignment: .leading, spacing: 12) {
                        TextField("备注", text: $draft.options.note, axis: .vertical).lineLimit(2...4).textFieldStyle(.roundedBorder)
                        Toggle("置顶", isOn: $draft.options.favorite)
                        Toggle("标记降智", isOn: $draft.options.flagged)
                        if adding { Toggle("添加后打开授权窗口", isOn: $authorize) }
                    }.padding(18).frame(width: 335)
                }
            }.buttonStyle(.plain).foregroundStyle(DockInk.blue).frame(height: 37)
        } extra: { EmptyView() }
        .disabled(workspace.busy).interactiveDismissDisabled(workspace.busy)
        .sheet(isPresented: $editingSecrets) { LoginFieldEditor(email: email.lowercased()) }
        .onAppear { if draft.options.taskProxy.isEmpty { draft.options.taskProxy = draft.options.proxy } }
    }

    private func save() {
        draft.email = email.lowercased()
        draft.name = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
        draft.options.taskProxy = draft.options.taskProxy.trimmingCharacters(in: .whitespacesAndNewlines)
        draft.options.proxy = ""
        let previous = Set(workspace.library.map(\.id))
        workspace.configure(draft) { message in
            if let message { problem = message; return }
            dismiss()
            guard adding && authorize, let created = workspace.library.first(where: {
                !previous.contains($0.id) && $0.email?.lowercased() == draft.email && !$0.hasLogin
            }) else { return }
            Task { @MainActor in workspace.openLogin(created) }
        }
    }
}

extension Workspace {
    func bindingInput(_ item: Instance, account: Instance?) throws -> Data {
        var fields: [String: Any] = [:]
        if item.hasLogin {
            guard let stamp = item.binding, item.accountId != nil else {
                throw LaunchError(message: "原登录当前无法核实。请先刷新并确认账号。")
            }
            fields["first"] = stamp
        }
        if let account {
            guard SharedCore.bindingIssue(account, busy: false) == nil, let stamp = account.binding else {
                throw LaunchError(message: "请选择已授权且未绑定的账号。")
            }
            fields["account"] = account.id
            fields["second"] = stamp
        } else { fields["unbind"] = true }
        return try JSONSerialization.data(withJSONObject: fields)
    }
}

struct ClassifySheet: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    @Environment(\.dismiss) private var dismiss
    @State private var email = ""
    @State private var message: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("将旧版空实例移入账号库").font(.headline)
            Text("仅用于旧版误建的账号。会保留名称、分组及原目录，并从“我的实例”中移除。已有项目、登录或会话的实例不会变更。")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            TextField("账号邮箱", text: $email)
            if let message { Text(message).foregroundStyle(.red) }
            HStack {
                Spacer()
                Button("取消") { dismiss() }
                Button("移入账号库") {
                    do {
                        let data = try JSONEncoder().encode(["email": email])
                        workspace.run(["classify", item.id], input: data) { problem in
                            if let problem { message = problem } else { dismiss() }
                        }
                    } catch { message = error.localizedDescription }
                }.disabled(!email.contains("@"))
            }
        }.frame(width: 380).padding(20).disabled(workspace.busy)
    }
}
