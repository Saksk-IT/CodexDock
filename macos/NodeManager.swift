import SwiftUI
import UniformTypeIdentifiers

struct NodeManager: View {
    enum Entry: Identifiable {
        case settings, importFile, check(ProxyNode)

        var id: String {
            switch self {
            case .settings: return "settings"
            case .importFile: return "import"
            case .check(let node): return "check-" + node.id
            }
        }
    }

    var entry: Entry = .settings
    var onMeasurement: (String, Int) -> Void = { _, _ in }
    @Environment(\.dismiss) private var dismiss
    @State private var state = EngineStatus()
    @State private var working = false
    @State private var info = ""
    @State private var search = ""
    @State private var selection: ProxyNode?
    @State private var operation = ""
    @State private var confirm = false
    @State private var downloading = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Mihomo 代理内核").font(.title2.bold())
                Text(state.installed ? "v1.19.33 · arm64" : "尚未安装").foregroundStyle(.secondary)
                Spacer()
                if working { ProgressView().controlSize(.small) }
                Button("完成") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            Text("仅监听本机，不修改系统代理。按节点启动，退出工作台时停止。请先退出相关客户端，再停止内核。")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            HStack {
                Menu("安装内核") {
                    Button("下载并安装…") { downloading = true }
                    Button("从本地 GZ 安装…") { choose(yaml: false) }
                }.fixedSize()
                Button("导入 YAML…") { choose(yaml: true) }
                Spacer()
                Button("刷新") { run("node-status") { "" } }
            }
            if !state.nodes.isEmpty {
                HStack {
                    TextField("搜索节点名称或协议", text: $search).textFieldStyle(.roundedBorder)
                    Text("\(state.ports.count) / \(state.nodes.count) 运行中").font(.callout).foregroundStyle(.secondary)
                }
            }
            let visible = state.nodes.filter { node in
                search.isEmpty || node.name.localizedCaseInsensitiveContains(search) || node.kind.localizedCaseInsensitiveContains(search)
            }
            if visible.isEmpty {
                ContentUnavailableView {
                    Label(state.nodes.isEmpty ? "尚未导入节点" : "没有匹配的节点", systemImage: "network")
                } description: {
                    Text(state.nodes.isEmpty ? "导入 Clash 或 Mihomo YAML 后，可分别为实例和账号分配节点。" : "试试其他名称或协议。")
                } actions: {
                    if !state.nodes.isEmpty { Button("清除搜索") { search = "" } }
                }
            } else {
                List(visible) { node in
                    HStack {
                        VStack(alignment: .leading) {
                            Text(node.name).lineLimit(1).help(node.name)
                            Text(node.kind + (state.ports[node.id].map { "  ·  127.0.0.1:\($0)" } ?? "  ·  已停止"))
                                .foregroundStyle(.secondary).font(.caption)
                        }
                        Spacer()
                        if state.ports[node.id] == nil {
                            Button("启动") {
                                run("node-start") { "已在本机端口 \(try ProxyEngine.shared.start(node.id)) 启动。" }
                            }.disabled(!state.installed)
                        } else { Button("停止…") { ask("停止内核", node) } }
                        MoreActions(title: "节点操作") {
                            Button("检测出口…") { ask("检测出口", node) }.disabled(!state.installed)
                            Button("删除节点…", role: .destructive) { ask("删除节点", node) }
                        }
                    }.padding(.vertical, 5)
                }
            }
            Text(info.isEmpty ? "节点配置以明文保存在本机，请勿共享数据目录。" : info)
                .textSelection(.enabled).lineLimit(3).frame(minHeight: 36, alignment: .topLeading)
        }.frame(width: 566, height: 420).padding(22).disabled(working)
        .interactiveDismissDisabled(working)
        .task {
            await Task.yield()
            guard !Task.isCancelled else { return }
            switch entry {
            case .settings:
                run("node-status") { "" }
            case .importFile:
                choose(yaml: true)
                if !working { run("node-status") { "" } }
            case .check(let node):
                run("node-status", onSuccess: { ask("检测出口", node) }) { "" }
            }
        }
        .confirmationDialog("从 GitHub 下载 Mihomo v1.19.33？", isPresented: $downloading, titleVisibility: .visible) {
            Button("下载并校验") {
                run("node-download") {
                    let (file, response) = try await URLSession.shared.download(from: ProxyEngine.download)
                    defer { try? FileManager.default.removeItem(at: file) }
                    guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw LaunchError(message: "内核下载失败，请使用本地安装。") }
                    try ProxyEngine.shared.install(file)
                    return "安装完成，压缩包和内核摘要均已核对。"
                }
            }
        } message: { Text("下载约 21 MB。将核对官方压缩包与解压后的程序，安装到本机应用支持目录。") }
        .confirmationDialog("\(operation) · \(selection?.name ?? "")", isPresented: $confirm, titleVisibility: .visible) {
            Button("确认\(operation)") {
                guard let node = selection else { return }
                let action = operation
                run(action == "删除节点" ? "node-remove" : (action == "停止内核" ? "node-stop" : "node-check")) {
                    if action == "删除节点" { try ProxyEngine.shared.remove(node); return "已删除。" }
                    if action == "停止内核" { ProxyEngine.shared.stop(node.id); return "已停止，请在重启客户端前重新启动节点。" }
                    let port = try ProxyEngine.shared.start(node.id)
                    let data = try Runtime.call(["node-probe", String(port)])
                    let result = try JSONDecoder().decode([String: String].self, from: data)
                    return result["message"] ?? "检测失败"
                }
            }
        } message: {
            Text(operation == "检测出口" ? "将通过节点访问 api.ipify.org，服务方可见出口 IP。" : "请确保相关客户端和任务已退出。")
        }
    }

    private func ask(_ action: String, _ node: ProxyNode) {
        selection = node
        operation = action
        confirm = true
    }

    private func choose(yaml: Bool) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = yaml ? [.yaml] : [.gzip]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        run(yaml ? "node-import" : "node-install") {
            if yaml { return try ProxyEngine.shared.addNodes(url) }
            try ProxyEngine.shared.install(url)
            return "安装完成，压缩包和内核摘要均已核对。"
        }
    }

    private func run(
        _ kind: String, onSuccess: (() -> Void)? = nil,
        _ action: @escaping @Sendable () async throws -> String
    ) {
        guard !working else { return }
        working = true
        let request = UUID(), start = ProcessInfo.processInfo.systemUptime
        Journal.shared.add(kind, "start", request: request)
        Task {
            defer { working = false }
            do {
                let (message, next) = try await Task.detached {
                    let message = try await action()
                    return (message, try ProxyEngine.shared.status())
                }.value
                state = next
                info = message
                onSuccess?()
                let elapsed = ProcessInfo.processInfo.systemUptime - start
                if kind == "node-check", let node = selection { onMeasurement(node.route, Int(elapsed * 1000)) }
                Journal.shared.add(kind, request: request, elapsed: elapsed)
            } catch {
                info = error.localizedDescription
                Journal.shared.add(kind, "failed", error: info, request: request,
                                   elapsed: ProcessInfo.processInfo.systemUptime - start)
            }
        }
    }
}
