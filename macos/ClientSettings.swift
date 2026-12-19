import SwiftUI
import UniformTypeIdentifiers

struct ClientSettings: View {
    @ObservedObject var workspace: Workspace
    @AppStorage("CODEXDOCK_DESKTOP") private var desktop = ""
    @AppStorage("CODEXDOCK_CLI") private var cli = ""

    var body: some View {
        Form {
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
        .frame(width: 520, height: 310)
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
