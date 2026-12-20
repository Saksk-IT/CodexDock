import SwiftUI
import UniformTypeIdentifiers

struct ClientSettings: View {
    @ObservedObject var workspace: Workspace
    @AppStorage("CODEXDOCK_DESKTOP") private var desktop = ""
    @AppStorage("CODEXDOCK_CLI") private var cli = ""

    @AppStorage("showMenuBar") private var showMenuBar = true
    @AppStorage("refreshMinutes") private var refreshMinutes = 0

    var body: some View {
        TabView {
            preferences.tabItem { Label("常规", systemImage: "gearshape") }
            UpdateSettings().tabItem { Label("关于与更新", systemImage: "info.circle") }
        }.frame(width: 550, height: 535)
    }

    private var preferences: some View {
        Form {
            Section("常规") {
                Toggle("在菜单栏显示 5 小时剩余额度", isOn: $showMenuBar)
                Picker("后台刷新已登录的实例", selection: $refreshMinutes) {
                    Text("手动").tag(0)
                    Text("每 5 分钟").tag(5)
                    Text("每 15 分钟").tag(15)
                    Text("每 30 分钟").tag(30)
                    Text("每小时").tag(60)
                }
                Text("开启后，工作台运行时会依次查询未归档账号。刷新不会发送模型消息。")
                    .foregroundStyle(.secondary)
            }
            Section("桌面版") {
                picker($desktop, bundle: true)
                Text("选择含 Codex 的 ChatGPT.app 或 Codex.app。启动时会验证 OpenAI 签名。")
                    .foregroundStyle(.secondary)
            }
            Section("Codex CLI") {
                picker($cli, bundle: false)
                Text("仅选择来源可信的可执行文件。这个程序会使用所选实例的登录和会话目录。")
                    .foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .onChange(of: desktop) { workspace.run() }
        .onChange(of: cli) { workspace.run() }
        .disabled(workspace.busy)
    }

    private func picker(_ path: Binding<String>, bundle: Bool) -> some View {
        HStack {
            Text(path.wrappedValue.isEmpty ? "自动查找" : path.wrappedValue)
                .lineLimit(1).truncationMode(.middle).help(path.wrappedValue)
            Spacer()
            if !path.wrappedValue.isEmpty {
                Button("恢复自动") { path.wrappedValue = "" }
            }
            Button("选择…") {
                let panel = NSOpenPanel()
                panel.canChooseFiles = true
                panel.canChooseDirectories = false
                panel.treatsFilePackagesAsDirectories = !bundle
                panel.showsHiddenFiles = !bundle
                if bundle { panel.allowedContentTypes = [.applicationBundle] }
                if panel.runModal() == .OK, let url = panel.url {
                    path.wrappedValue = url.path
                }
            }
        }
    }
}
