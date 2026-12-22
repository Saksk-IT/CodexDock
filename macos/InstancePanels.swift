import SwiftUI

struct DockSheetHeader: View {
    @Environment(\.dismiss) private var dismiss
    let title: String

    var body: some View {
        HStack {
            Text(title).font(.system(size: 20, weight: .bold)).lineLimit(1).truncationMode(.middle).help(title)
            Spacer()
            Button { dismiss() } label: {
                Image(systemName: "xmark").font(.system(size: 14)).frame(width: 26, height: 26)
            }.buttonStyle(.plain).foregroundStyle(DockInk.muted).accessibilityLabel("关闭")
        }.padding(.horizontal, 26).frame(height: 68)
        DockInk.line.frame(height: 1)
    }
}

struct InstancePanel<Content: View>: View {
    @Environment(\.dismiss) private var dismiss
    let title: String
    var width: CGFloat = 610
    let height: CGFloat
    var action = "保存设置"
    var buttonWidth: CGFloat = 110
    var disabled = false
    var save: (() -> Void)?
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(spacing: 0) {
            DockSheetHeader(title: title)
            VStack(alignment: .leading, spacing: 0) { content() }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .padding(.horizontal, 28)
            DockInk.line.frame(height: 1)
            HStack(spacing: 10) {
                Spacer()
                if let save {
                    Button("取消") { dismiss() }.buttonStyle(DockButton(width: 76)).keyboardShortcut(.cancelAction)
                    Button(action, action: save).buttonStyle(DockButton(kind: .main, width: buttonWidth))
                        .keyboardShortcut(.defaultAction).disabled(disabled)
                } else {
                    Button("完成") { dismiss() }.buttonStyle(DockButton(kind: .main, width: 96)).keyboardShortcut(.cancelAction)
                }
            }.padding(.horizontal, 24).frame(height: 67)
        }.font(.system(size: 13)).foregroundStyle(DockInk.ink).frame(width: width, height: height)
            .background(DockInk.panel)
    }
}

struct InstanceOptionsPanel: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    let folders: Bool
    @Environment(\.dismiss) private var dismiss
    @State private var project: String?
    @State private var terminal = false
    @State private var problem: String?
    @State private var details = false

    private var caption: String {
        if folders { return "只更改此实例的启动目录，已有项目文件和本地会话仍留在原处。" }
        let client = workspace.state?.desktop.map { URL(fileURLWithPath: $0).lastPathComponent }
        return (client.map { "当前使用本机的 \($0)。" } ?? "未检测到桌面应用。") + "单独启动 CLI 时会沿用该实例的目录与账号。"
    }

    var body: some View {
        InstancePanel(title: (folders ? "工作目录" : "客户端") + "  ·  " + item.name, height: 422,
                      disabled: workspace.busy, save: save) {
            HStack(spacing: 12) {
                if let index = workspace.active.firstIndex(where: { $0.id == item.id }) {
                    UnitNumber(number: index + 1, size: 28)
                }
                Text(item.name).font(.system(size: 16, weight: .semibold))
                Spacer()
                Text(workspace.quotaInfo(item)?.email ?? workspace.related(item)?.email ?? "未绑定")
                    .foregroundStyle(DockInk.muted).padding(.trailing, 10)
            }.lineLimit(1).truncationMode(.middle).frame(height: 65)
            DockInk.line.frame(height: 1)
            Text(folders ? "启动时打开的目录" : "启动方式")
                .font(.system(size: 14, weight: .medium)).frame(height: 20).padding(.top, 24).padding(.bottom, 15)
            if folders {
                Button {
                    let panel = NSOpenPanel()
                    panel.canChooseDirectories = true
                    panel.canChooseFiles = false
                    panel.allowsMultipleSelection = false
                    if let project { panel.directoryURL = URL(fileURLWithPath: project) }
                    if panel.runModal() == .OK { project = panel.url?.path }
                } label: {
                    HStack {
                        Text(project.map { URL(fileURLWithPath: $0).lastPathComponent } ?? "使用独立工作目录")
                            .lineLimit(1).truncationMode(.middle)
                        Spacer()
                        Image(systemName: "folder").foregroundStyle(DockInk.muted)
                    }.padding(.horizontal, 12).frame(height: 40).dockPanel(8).contentShape(Rectangle())
                }.buttonStyle(.plain).foregroundStyle(DockInk.text).help(project ?? "选择项目目录")
                    .contextMenu { Button("还原默认") { project = nil }.disabled(project == nil) }
            } else {
                DockMenuField(title: terminal ? "Codex CLI" : "Codex 桌面版", width: 554, height: 40) {
                    Button("Codex 桌面版") { terminal = false }
                    Button("Codex CLI") { terminal = true }
                }
            }
            Spacer()
            Button { details = true } label: {
                HStack(spacing: 10) {
                    Image(systemName: problem == nil ? "info.circle" : "exclamationmark.circle")
                        .foregroundStyle(problem == nil ? DockInk.muted : DockInk.orange).font(.system(size: 15))
                    Text(problem ?? caption).foregroundStyle(DockInk.text).lineLimit(2)
                    Spacer(minLength: 0)
                }.padding(.horizontal, 14).frame(height: 46)
                    .background(DockInk.rail, in: RoundedRectangle(cornerRadius: 9)).contentShape(Rectangle())
            }.buttonStyle(.plain).help(problem ?? "查看路径与 Skydive 说明").padding(.bottom, 35)
                .popover(isPresented: $details) {
                    if let state = workspace.state {
                        InstancePaths(state: state, item: item, folders: folders).padding(24).frame(width: 620)
                    }
                }
        }.onAppear { terminal = item.prefersTerminal; project = item.project }
            .interactiveDismissDisabled(workspace.busy).disabled(workspace.busy)
    }

    private func save() {
        guard let current = workspace.active.first(where: { $0.id == item.id }), current.home == item.home else {
            problem = "实例已更改，请重新打开设置。"
            return
        }
        if folders {
            guard current.project == item.project else { problem = "工作目录已更改，请重新打开设置。"; return }
            var draft = Draft(current)
            draft.project = project
            workspace.configure(draft) { message in
                if let message { problem = message } else { dismiss() }
            }
        } else {
            UserDefaults.standard.set(terminal, forKey: "terminalLaunch." + current.id)
            workspace.objectWillChange.send()
            dismiss()
        }
    }
}

struct InstanceQuotaReceipt: View {
    let item: Instance
    let account: Account

    var body: some View {
        InstancePanel(title: "额度已刷新", height: 372) {
            HStack(spacing: 12) {
                Image(systemName: "checkmark.circle").font(.system(size: 19)).foregroundStyle(DockInk.green)
                Text(account.email).font(.system(size: 16, weight: .semibold)).truncationMode(.middle)
                Spacer()
                Text(item.name).font(.system(size: 12)).foregroundStyle(DockInk.muted)
                    .padding(.horizontal, 9).frame(height: 24).background(DockInk.rail, in: RoundedRectangle(cornerRadius: 6))
            }.lineLimit(1).frame(height: 71)
            DockInk.line.frame(height: 1)
            HStack(spacing: 41) {
                metric("5 小时剩余", account.limits?.short, DockInk.palette[0])
                metric("本周剩余", account.limits?.week, DockInk.palette[1])
                metric("Skydive 剩余", account.skydive?.trial?.remaining, DockInk.fill, account.skydive?.trial?.percentage)
            }.frame(width: 529).padding(.top, 19)
            Spacer()
            let date = Date(timeIntervalSince1970: account.updated)
            let day = Calendar.current.isDateInToday(date) ? "今天" : date.formatted(date: .numeric, time: .omitted)
            Text("本次仅刷新该账号   ·   \(day) \(date.formatted(date: .omitted, time: .standard))")
                .foregroundStyle(DockInk.muted).padding(.bottom, 21)
        }
    }

    private func metric(_ title: String, _ value: Double?, _ color: Color, _ label: String? = nil) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title).foregroundStyle(DockInk.muted)
            Text(label ?? percent(value)).font(.system(size: 24, weight: .semibold))
            MeterLine(value: value, tone: color)
        }
    }
}

struct InstanceActionReceipt: View {
    let item: Instance
    let email: String
    let located: Bool

    var body: some View {
        let folder = URL(fileURLWithPath: item.workdir).lastPathComponent
        InstancePanel(title: (located ? "已定位窗口" : "已请求启动 CLI") + "  ·  " + item.name, width: 608, height: 272) {
            HStack(spacing: 16) {
                Image(systemName: located ? "viewfinder" : "chevron.right.2")
                    .font(.system(size: 17)).foregroundStyle(DockInk.blue).frame(width: 22)
                Text(email).font(.system(size: 14, weight: .medium)).lineLimit(1).truncationMode(.middle)
            }.frame(height: 22).padding(.top, 33)
            Text(located ? "已将 \(folder) 的桌面窗口带到前台，保留当前会话。" :
                    "已请求在 \(folder) 中打开终端。使用此实例的账号与网络。")
                .lineLimit(2).foregroundStyle(DockInk.muted).padding(.top, 24)
        }
    }
}

struct InstanceRoutePanel: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    let nodes: [ProxyNode]
    @Binding var client: String
    @Binding var backgroundRoute: String
    @Environment(\.dismiss) private var dismiss
    @State private var expanded = false
    @State private var customClient = false
    @State private var customTask = false
    @State private var problem: String?

    private var invalid: Bool {
        (customClient && client.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            || (customTask && backgroundRoute.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }

    var body: some View {
        InstancePanel(title: "设置实例代理  ·  " + item.name, width: 600, height: 574, action: "下次启动使用",
                      buttonWidth: 132, disabled: invalid || workspace.busy, save: save) {
            HStack(spacing: 12) {
                if let i = workspace.active.firstIndex(where: { $0.id == item.id }) {
                    UnitNumber(number: i + 1, size: 28)
                }
                Text(item.name).font(.system(size: 16, weight: .semibold)).lineLimit(1).truncationMode(.middle)
                Spacer()
                RecoveryBadge(workspace.desktopStatus(item), active: item.pid != nil)
            }.frame(height: 76)
            HStack(spacing: 10) {
                Text("当前网络").foregroundStyle(DockInk.muted).frame(width: 100, alignment: .leading)
                Text(workspace.networkTitle(item)).lineLimit(1)
            }.padding(.bottom, 22)
            DockInk.line.frame(height: 1)
            HStack {
                Text("下次启动时使用").font(.system(size: 16, weight: .semibold))
                Spacer()
                Button { expanded = true } label: {
                    Image(systemName: "ellipsis").frame(width: 28, height: 28).contentShape(Rectangle())
                }.buttonStyle(.plain).foregroundStyle(DockInk.muted).help("直连、HTTP 代理和后台任务")
                    .accessibilityLabel("更多代理设置")
                    .popover(isPresented: $expanded) {
                        VStack(spacing: 16) {
                            RouteEditor(title: "客户端", inherit: "跟随系统", address: $client, custom: $customClient)
                            RouteEditor(title: "后台任务", inherit: "跟随客户端", address: $backgroundRoute, custom: $customTask)
                        }.padding(20).frame(width: 480)
                    }
            }.frame(height: 55)
            ScrollView {
                VStack(spacing: 3) {
                    choice("默认网络", "跟随系统", "")
                    if !client.isEmpty && !nodes.contains(where: { $0.route == client }) {
                        choice(client == "direct" ? "直连" : ProxyEngine.label(client),
                               client == "direct" ? "直连" : (client.hasPrefix("node:") ? "节点缺失" : "HTTP"), client)
                    }
                    ForEach(nodes) { node in choice(node.name, node.kind, node.route) }
                }
            }
            HStack(spacing: 10) {
                Image(systemName: "info.circle").font(.system(size: 15)).foregroundStyle(DockInk.muted)
                Text(problem ?? "只更改「\(item.name)」的网络。当前连接保持不变。")
                    .lineLimit(2).foregroundStyle(problem == nil ? DockInk.text : DockInk.orange)
                Spacer(minLength: 0)
            }.padding(.horizontal, 14).frame(height: 46).background(DockInk.rail, in: RoundedRectangle(cornerRadius: 9))
                .padding(.top, 10).padding(.bottom, 17)
        }.disabled(workspace.busy).interactiveDismissDisabled(workspace.busy)
    }

    private func choice(_ title: String, _ kind: String, _ value: String) -> some View {
        let selected = value == client
        return Button { client = value; customClient = false; problem = nil } label: {
            HStack(spacing: 15) {
                Image(systemName: selected ? "largecircle.fill.circle" : "circle")
                    .font(.system(size: 15)).foregroundStyle(selected ? DockInk.blue : DockInk.muted)
                Text(title).font(.system(size: 14, weight: .medium)).lineLimit(1)
                Spacer()
                Text(kind).foregroundStyle(DockInk.muted)
            }.padding(.horizontal, 16).frame(height: 43).contentShape(Rectangle())
                .background(selected ? DockInk.tint.opacity(0.6) : Color.clear, in: RoundedRectangle(cornerRadius: 8))
                .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(selected ? DockInk.blue.opacity(0.25) : Color.clear))
        }.buttonStyle(.plain).accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func save() {
        guard let current = workspace.active.first(where: { $0.id == item.id }), current.home == item.home,
              current.options.proxy == item.options.proxy, current.options.taskProxy == item.options.taskProxy else {
            problem = "实例或代理设置已变化，请重新打开设置。"
            return
        }
        var draft = Draft(current)
        draft.options.proxy = client.trimmingCharacters(in: .whitespacesAndNewlines)
        draft.options.taskProxy = backgroundRoute.trimmingCharacters(in: .whitespacesAndNewlines)
        workspace.configure(draft) { message in
            if let message { problem = message } else { dismiss() }
        }
    }
}
