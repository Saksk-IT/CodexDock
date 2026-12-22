import SwiftUI

struct RouteEditor: View {
    let title: String
    let inherit: String
    @Binding var address: String
    @Binding var custom: Bool
    @State private var nodes: [ProxyNode] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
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
        if let group, group != options.group { return false }
        if let tag, !options.tags.contains(tag) { return false }
        return SharedCore.matches(item, info: info, failed: failed, scope: self)
    }
}

struct DockMenuField<Content: View>: View {
    let title: String
    let width: CGFloat
    var forward = false
    var height: CGFloat = 35
    @ViewBuilder let content: () -> Content

    var body: some View {
        Menu(content: content) {
            HStack(spacing: 5) {
                Text(title).lineLimit(1).truncationMode(.middle)
                Spacer(minLength: 0)
                Image(systemName: forward ? "chevron.right" : "chevron.down").font(.system(size: 11)).foregroundStyle(DockInk.muted)
            }.font(.system(size: 13)).foregroundStyle(DockInk.text)
                .padding(.horizontal, 12).frame(width: width, height: height).dockPanel(8).contentShape(Rectangle())
        }.menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).help(title)
    }
}

struct DockSearchField: View {
    let prompt: String
    @Binding var text: String
    var body: some View {
        HStack(spacing: 7) {
            Image(systemName: "magnifyingglass")
            TextField("", text: $text, prompt: Text(prompt).foregroundColor(DockInk.muted))
                .textFieldStyle(.plain).foregroundStyle(DockInk.ink).accessibilityLabel(prompt)
            if !text.isEmpty {
                Button { text = "" } label: { Image(systemName: "xmark.circle.fill") }
                    .buttonStyle(.plain).help("清除搜索")
            }
        }.font(.system(size: 13)).foregroundStyle(DockInk.muted).padding(.horizontal, 10)
            .frame(height: 35).dockPanel(8)
    }
}

struct LibraryFilters: View {
    @Binding var scope: LibraryScope
    @Binding var sort: Int
    let items: [Instance]
    let wide: Bool
    private let statuses = ["全部账号", "桌面运行中", "备用", "低额度", "已归档", "待处理", "刷新异常", "已置顶", "已绑定", "未绑定"]
    private let qualities = ["全部标记", "降智", "正常"]
    private let sorting = ["默认排序", "5 小时重置时间 ↑", "5 小时重置时间 ↓", "5 小时剩余 ↓", "本周剩余 ↓"]

    private func choices(_ title: String, _ values: [String], _ selection: Binding<Int>) -> some View {
        Picker(title, selection: selection) {
            ForEach(values.indices, id: \.self) { i in Text(values[i]).tag(i) }
        }.pickerStyle(.inline)
    }

    private func names(_ title: String, _ names: [String], _ selection: Binding<String?>) -> some View {
        let counts = Dictionary(grouping: names, by: { $0 })
        let keys = Set(names).union([selection.wrappedValue].compactMap { $0 })
        return Picker(title, selection: selection) {
            Text(title).tag(String?.none)
            ForEach(keys.sorted(), id: \.self) { key in
                Text("\(key.isEmpty ? "未分组" : key) (\(counts[key]?.count ?? 0))").tag(Optional(key))
            }
        }.pickerStyle(.inline)
    }

    var body: some View {
        let available = items.filter { $0.options.archived == (scope.status == 4) }
        let groups = names("全部分组", available.map(\.options.group), $scope.group)
        let tags = names("全部标签", available.flatMap(\.options.tags), $scope.tag)
        let status = choices("账号状态", statuses, $scope.status)
        let quality = choices("账号标记", qualities, $scope.quality)
        let reset = Button("重置筛选") { scope = LibraryScope() }.disabled(scope == LibraryScope())
        if wide {
            DockMenuField(title: scope.group.map { $0.isEmpty ? "未分组" : $0 } ?? "全部分组", width: 118) { groups }
            DockMenuField(title: scope.tag ?? "全部标签", width: 118) { tags }
            let extra = ![0, 8, 2, 5].contains(scope.status)
            DockMenuField(title: extra ? statuses[scope.status] : qualities[scope.quality], width: 132) {
                quality
                Divider()
                Menu("账号状态") { status }
                reset
            }
        } else {
            DockMenuField(title: scope == LibraryScope() ? "筛选" : "已筛选", width: 83) {
                Menu("分组") { groups }
                Menu("标签") { tags }
                Menu("账号标记") { quality }
                Menu("账号状态") { status }
                reset
            }
        }
        DockMenuField(title: sorting[sort], width: wide ? 176 : 155) { choices("排序", sorting, $sort) }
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
