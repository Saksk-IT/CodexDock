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
    @State private var tagText = ""
    @State private var custom = false
    @State private var problem: String?

    private var row: Instance? { workspace.library.first { $0.id == draft.original } }
    private var email: String { (draft.email ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Label(draft.original == nil ? "添加账号" : "编辑账号", systemImage: "person.crop.circle")
                .font(.title2.bold())
            Text("账号保存在账号库。完成授权后，可以将它绑定到一个实例。")
                .foregroundStyle(.secondary)
            Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: 10) {
                GridRow {
                    Text("邮箱").frame(width: 64, alignment: .leading)
                    TextField("登录邮箱", text: Binding(get: { draft.email ?? "" }, set: { draft.email = $0 }))
                        .autocorrectionDisabled().disabled(row?.hasLogin == true && row?.email != nil)
                }
                GridRow { Text("别名"); TextField("留空使用邮箱", text: $draft.name) }
                GridRow { Text("分组"); TextField("可选", text: $draft.options.group) }
                GridRow { Text("备注"); TextField("可选", text: $draft.options.note, axis: .vertical).lineLimit(2...4) }
            }.textFieldStyle(.roundedBorder)
            HStack {
                Toggle("置顶", isOn: $draft.options.favorite)
                Toggle("标记降智", isOn: $draft.options.flagged)
            }.padding(.leading, 78)
            TagEditor(tags: $draft.options.tags, text: $tagText).padding(.leading, 78)
            Divider()
            RouteEditor(title: "账号代理", inherit: "跟随实例或系统", address: $draft.options.taskProxy, custom: $custom)
            Text("用于账号授权、刷新和后台任务。桌面版和终端继续使用实例的客户端代理。")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            if let problem { Text(problem).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true) }
            HStack {
                Spacer()
                Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
                Button(draft.original == nil ? "添加账号" : "保存") {
                    draft.email = email.lowercased()
                    draft.name = draft.name.trimmingCharacters(in: .whitespacesAndNewlines)
                    draft.options.taskProxy = draft.options.taskProxy.trimmingCharacters(in: .whitespacesAndNewlines)
                    draft.options.proxy = ""
                    workspace.configure(draft) { message in
                        if let message { problem = message } else { dismiss() }
                    }
                }.keyboardShortcut(.defaultAction)
                    .disabled(!email.contains("@") || !tagText.isEmpty || (custom && draft.options.taskProxy.isEmpty))
            }
        }
        .padding(22).frame(width: 500).disabled(workspace.busy).interactiveDismissDisabled(workspace.busy)
        .onAppear {
            if draft.options.taskProxy.isEmpty { draft.options.taskProxy = draft.options.proxy }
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
