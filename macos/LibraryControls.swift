import SwiftUI

struct RouteEditor: View {
    let title: String
    let inherit: String
    @Binding var address: String
    @Binding var custom: Bool
    @State private var nodes: [ProxyNode] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(title).frame(width: 70, alignment: .leading)
                Picker(title, selection: Binding(
                    get: { address.hasPrefix("node:") ? 3 : (custom || (!address.isEmpty && address != "direct") ? 2 : (address.isEmpty ? 0 : 1)) },
                    set: { choice in
                        custom = choice == 2
                        address = choice == 3 ? (nodes.first?.route ?? "") : ["", "direct", "127.0.0.1:7890"][choice]
                    }
                )) {
                    Text(inherit).tag(0)
                    Text("直连").tag(1)
                    Text("HTTP 代理").tag(2)
                    if !nodes.isEmpty || address.hasPrefix("node:") { Text("节点").tag(3) }
                }.pickerStyle(.segmented).labelsHidden()
            }
            if address.hasPrefix("node:") {
                Picker("选择节点", selection: $address) {
                    if !nodes.contains(where: { $0.route == address }) { Text("节点缺失").tag(address) }
                    ForEach(nodes) { node in Text(node.name).tag(node.route) }
                }.padding(.leading, 78)
            } else if custom || (!address.isEmpty && address != "direct") {
                TextField("IP:端口 或 localhost:端口", text: $address)
                    .autocorrectionDisabled().padding(.leading, 78)
            }
        }.onAppear { custom = !address.isEmpty && address != "direct" && !address.hasPrefix("node:") }
        .task { nodes = await Task.detached { (try? ProxyEngine.shared.status().nodes) ?? [] }.value }
    }
}

struct TagEditor: View {
    @Binding var tags: [String]
    @Binding var text: String

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                TextField("新标签", text: $text).onSubmit { if valid { append() } }
                Button("添加标签", action: append).disabled(!valid)
            }
            if !tags.isEmpty {
                ScrollView(.horizontal) {
                    HStack {
                        ForEach(tags, id: \.self) { tag in
                            Button { tags.removeAll { $0 == tag } } label: {
                                Label(tag, systemImage: "xmark.circle")
                            }.help("移除标签 \(tag)")
                        }
                    }.padding(.vertical, 2)
                }.fixedSize(horizontal: false, vertical: true)
            }
        }
    }
    private var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var valid: Bool {
        !trimmed.isEmpty && trimmed != "降智" && trimmed.unicodeScalars.count <= 48 && tags.count < 32 &&
            !tags.contains(where: { $0.caseInsensitiveCompare(trimmed) == .orderedSame })
    }
    private func append() {
        tags.append(trimmed)
        text = ""
    }
}

struct LibraryScope: Equatable {
    var group: String?
    var tag: String?
    var quality = 0
    var status = 0

    func matches(_ item: Instance, info: Account?, failed: Bool) -> Bool {
        let options = item.options
        if options.archived != (status == 4) { return false }
        if let group, group != options.group { return false }
        if let tag, !options.tags.contains(tag) { return false }
        if quality == 1 && !options.flagged || quality == 2 && options.flagged { return false }
        switch status {
        case 1: return item.pid != nil
        case 2: return item.pid == nil && item.ownerId == nil && info?.limits != nil
        case 3: return (info?.limits?.short ?? 100) <= 10 || (info?.limits?.week ?? 100) <= 10 || info?.limits?.allowed == false
        case 5: return !item.hasLogin && info == nil
        case 6: return failed
        case 7: return options.favorite
        case 8: return item.ownerId != nil
        case 9: return item.ownerId == nil
        default: return true
        }
    }
}

struct LibraryFilters: View {
    @Binding var scope: LibraryScope
    let items: [Instance]

    var body: some View {
        let available = items.filter { $0.options.archived == (scope.status == 4) }
        let groups = Dictionary(grouping: available, by: { $0.options.group })
        let tags = Dictionary(grouping: available.flatMap { $0.options.tags }, by: { $0 })
        HStack(spacing: 10) {
            Picker("账号标记", selection: $scope.quality) {
                Text("不限标记").tag(0)
                Text("已标记降智").tag(1)
                Text("未标记降智").tag(2)
            }.frame(width: 112)
            Picker("分组", selection: $scope.group) {
                Text("全部分组").tag(String?.none)
                ForEach(groups.keys.sorted(), id: \.self) { key in
                    Text("\(key.isEmpty ? "未分组" : key) (\(groups[key]?.count ?? 0))").tag(Optional(key))
                }
                if let selected = scope.group, groups[selected] == nil {
                    Text("\(selected.isEmpty ? "未分组" : selected) (0)").tag(Optional(selected))
                }
            }
            Picker("标签", selection: $scope.tag) {
                Text("全部标签").tag(String?.none)
                ForEach(tags.keys.sorted(), id: \.self) { key in
                    Text("\(key) (\(tags[key]?.count ?? 0))").tag(Optional(key))
                }
                if let selected = scope.tag, tags[selected] == nil {
                    Text("\(selected) (0)").tag(Optional(selected))
                }
            }
            Button("重置筛选") { scope = LibraryScope() }.disabled(scope == LibraryScope())
        }.labelsHidden().lineLimit(1)
    }
}

struct BatchEditor: View {
    @ObservedObject var workspace: Workspace
    let items: [Instance]
    let saved: () -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var action = "setGroup"
    @State private var value = ""
    @State private var problem: String?
    @State private var confirmation = false
    @State private var custom = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("批量管理 \(items.count) 个账号").font(.title2.bold())
            Text(items.map(\.name).joined(separator: "、")).foregroundStyle(.secondary).lineLimit(2)
            Picker("操作", selection: $action) {
                Group {
                    Text("设置分组").tag("setGroup")
                    Text("添加标签").tag("addTag")
                    Text("移除标签").tag("removeTag")
                    Text("清空普通标签").tag("clearTags")
                    Text("置顶").tag("pin")
                    Text("取消置顶").tag("unpin")
                    Text("标记降智").tag("flag")
                    Text("取消降智标记").tag("unflag")
                }
                Text("设置账号代理").tag("setTaskProxy")
                if items.first?.options.archived == true {
                    Text("恢复归档").tag("restore")
                } else {
                    Text("归档").tag("archive")
                }
            }.onChange(of: action) { value = ""; problem = nil; custom = false }
            if action == "setGroup" {
                TextField("分组名称，留空取消分组", text: $value)
            } else if action == "addTag" || action == "removeTag" {
                TextField("标签名称", text: $value)
            } else if action == "setProxy" || action == "setTaskProxy" {
                RouteEditor(title: "代理", inherit: action == "setProxy" ? "跟随系统" : "跟随客户端", address: $value, custom: $custom)
                    .id(action)
                Text("下次授权或执行账号任务时生效，客户端代理由实例设置。").foregroundStyle(.secondary)
            } else if action == "archive" {
                Text("已绑定的账号请先解绑。归档后保留登录资料，可在“已归档”中恢复。").foregroundStyle(.secondary)
            }
            if let problem { Text(problem).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true) }
            HStack {
                Spacer()
                Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("应用更改") { confirmation = true }.keyboardShortcut(.defaultAction)
                    .disabled(items.isEmpty || items.count > 500 || (custom && value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
            }
            if items.count > 500 { Text("每批最多 500 个账号，请缩小筛选范围。") }
        }
        .padding(24).frame(width: 460).disabled(workspace.busy)
        .interactiveDismissDisabled(workspace.busy)
        .confirmationDialog("将此更改应用到所选的 \(items.count) 个账号？", isPresented: $confirmation, titleVisibility: .visible) {
            Button("确认应用") {
                workspace.change(items, action: action, value: value) { message in
                    if let message { problem = message } else { saved(); dismiss() }
                }
            }
        }
    }
}
