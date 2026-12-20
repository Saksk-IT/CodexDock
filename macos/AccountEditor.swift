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
                    Text("邮箱")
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
            }
            TagEditor(tags: $draft.options.tags, text: $tagText)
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
    func recommended(_ account: Instance) -> Double {
        guard account.binding != nil, !account.options.flagged, let info = accounts[account.id],
              info.binding == account.binding, Date().timeIntervalSince1970 - info.updated < 600,
              let quota = info.limits, let short = quota.short, let week = quota.week,
              quota.allowed != false else { return -1 }
        return min(short, week)
    }

    func bindingInput(_ item: Instance, account: Instance?) throws -> Data {
        var fields: [String: Any] = [:]
        if item.hasLogin {
            guard let stamp = item.binding, item.accountId != nil else {
                throw LaunchError(message: "原登录当前无法核实。请先刷新并确认账号。")
            }
            fields["first"] = stamp
        }
        if let account {
            guard account.isAccount == true, account.ownerId == nil, let stamp = account.binding else {
                throw LaunchError(message: "请选择已授权且未绑定的账号。")
            }
            fields["account"] = account.id
            fields["second"] = stamp
        } else { fields["unbind"] = true }
        return try JSONSerialization.data(withJSONObject: fields)
    }
}

struct BindingSheet: View {
    @ObservedObject var workspace: Workspace
    var unit: Instance?
    var account: Instance?
    @Environment(\.dismiss) private var dismiss
    @State private var selection: String?
    @State private var problem: String?
    @State private var search = ""
    @State private var confirming = false
    @State private var checkedID: String?
    @State private var checkFailure: String?
    @State private var attempt = 0

    private var choices: [Instance] {
        let all = unit == nil ? workspace.active : workspace.pool.sorted { left, right in
            let l = workspace.recommended(left), r = workspace.recommended(right)
            if l > 0 || r > 0 { return l > r }
            if l == 0 || r == 0 { return l < r }
            return left.options.favorite && !right.options.favorite
        }
        return all.filter { row in
            search.isEmpty || [row.name, row.email, row.options.group, workspace.accounts[row.id]?.email]
                .compactMap { $0 }.contains { $0.localizedCaseInsensitiveContains(search) }
        }
    }
    private var target: Instance? {
        if let unit { return workspace.active.first { $0.id == unit.id } }
        return choices.first { $0.id == selection }
    }
    private var incoming: Instance? {
        if let account { return workspace.pool.first { $0.id == account.id } }
        return choices.first { $0.id == selection }
    }
    private var ready: Bool {
        checkedID == target?.id && checkFailure == nil &&
            target.map(available) == true && incoming.map(available) == true && problem == nil
    }

    @MainActor private func checkTarget() async {
        checkedID = nil
        checkFailure = nil
        problem = nil
        guard let id = target?.id else { return }
        #if LAYOUT_TEST
        checkedID = id
        #else
        do {
            _ = try await Task.detached(priority: .userInitiated) {
                try Runtime.call(["binding-status", id])
            }.value
            guard !Task.isCancelled, target?.id == id else { return }
            checkedID = id
        } catch {
            guard !Task.isCancelled, target?.id == id else { return }
            checkFailure = error.localizedDescription
        }
        #endif
    }

    private func available(_ item: Instance) -> Bool {
        !workspace.occupied(item) && item.pid == nil && !item.options.archived &&
            (item.isAccount == true ? item.binding != nil && item.ownerId == nil : !item.hasLogin || item.accountId != nil)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(unit == nil ? "选择要绑定的实例" : "从账号库选择账号").font(.title2.bold())
            if unit != nil, let unit = target {
                Text("实例 · \(unit.name)    当前账号 · \(workspace.related(unit)?.name ?? "未绑定")")
                    .lineLimit(1).truncationMode(.middle)
            } else if let account {
                Text("账号 · \(account.email ?? account.name)").lineLimit(1)
            }
            HStack {
                TextField("搜索名称、邮箱或分组", text: $search).textFieldStyle(.roundedBorder)
                if unit != nil {
                    Button("刷新额度") { workspace.enqueue(workspace.pool.filter(\.hasLogin)) }
                        .disabled(workspace.state?.cli == nil)
                }
            }
            let rows = choices
            let best = rows.first { available($0) && workspace.recommended($0) > 0 }?.id
            List(rows, selection: $selection) { row in
                HStack(spacing: 10) {
                    Image(systemName: row.isAccount == true ? "person.crop.circle" : "rectangle.stack")
                    VStack(alignment: .leading) {
                        Text(row.name).fontWeight(.medium).lineLimit(1).truncationMode(.middle).help(row.name)
                        Text(detail(row)).font(.callout).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer()
                    if unit != nil, best == row.id { Text("推荐").foregroundStyle(.green) }
                    if row.options.flagged { Label("降智", systemImage: "flag.fill").foregroundStyle(.orange) }
                    if let limits = workspace.accounts[row.id]?.limits {
                        Text("5h \(percent(limits.short))   周 \(percent(limits.week))").monospacedDigit()
                    }
                }.tag(row.id).padding(.vertical, 4).disabled(!available(row))
            }
            .overlay {
                if rows.isEmpty {
                    Text(!search.isEmpty ? "没有匹配的结果" : (unit == nil ? "请先从侧栏新建实例" : "请先在账号库添加并授权一个未绑定账号"))
                        .foregroundStyle(.secondary)
                }
            }
            .onAppear { if unit != nil { selection = best } }
            Text("切换前请退出桌面版、终端和 Skydive。原账号会回到账号库，新账号可以访问实例中的项目和会话。")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            if let reason = problem ?? checkFailure {
                HStack(spacing: 12) {
                    Label(reason, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                    Button("重新检查") {
                        workspace.run { message in
                            if let message { problem = message } else { attempt += 1 }
                        }
                    }.fixedSize()
                }
            }
            HStack {
                if target != nil && checkedID == nil && checkFailure == nil {
                    ProgressView().controlSize(.small)
                    Text("正在检查实例占用…").foregroundStyle(.secondary)
                }
                Spacer()
                Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
                Button(target?.hasLogin == true ? "切换账号…" : "绑定账号…") { confirming = true }
                    .buttonStyle(.borderedProminent)
                    .disabled(!ready)
            }
        }.padding(20).frame(width: 560, height: 480)
        .task(id: "\(target?.id ?? "")-\(attempt)") { await checkTarget() }
        .onChange(of: incoming?.id) { _, _ in problem = nil }
        .disabled(workspace.busy).interactiveDismissDisabled(workspace.busy)
        .confirmationDialog("确认将「\(incoming?.name ?? "")」绑定到「\(target?.name ?? "")」？",
                            isPresented: $confirming, titleVisibility: .visible) {
            Button("确认绑定") {
                guard ready, let target, let incoming else { return }
                do {
                    let data = try workspace.bindingInput(target, account: incoming)
                    workspace.run(["bind", target.id], input: data) { message in
                        if let message { problem = message } else { dismiss() }
                    }
                } catch { problem = error.localizedDescription }
            }
        } message: { Text("此操作不会自动发送消息。原登录将保留在账号库。") }
    }

    private func detail(_ row: Instance) -> String {
        if row.pid != nil { return "运行中，请先退出" }
        if workspace.occupied(row) { return "任务中" }
        if row.isAccount == true {
            guard row.binding != nil else { return "请先授权" }
            let info = workspace.accounts[row.id]
            let labels = [row.email == row.name ? nil : row.email, info?.plan, info?.workspace,
                          row.options.group.isEmpty || (row.options.flagged && row.options.group == "降智") ? nil : row.options.group].compactMap { $0 }
            return labels.isEmpty ? "已授权 · 未绑定" : labels.joined(separator: " · ")
        }
        return workspace.related(row)?.name ?? (row.hasLogin ? "请先核对原登录" : "未绑定")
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
