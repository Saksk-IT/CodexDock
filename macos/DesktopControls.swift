import SwiftUI

struct DesktopControls: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    @State private var restart = false
    @State private var quit = false

    var body: some View {
        MoreActions(title: "桌面版操作") {
            Button("重启桌面版…", systemImage: "arrow.clockwise") { restart = true }
            Button("退出桌面版…", systemImage: "power", role: .destructive) { quit = true }
        }
        .disabled(workspace.busy || workspace.launching.contains(item.id) || workspace.recoveryTasks[item.id] != nil)
        .confirmationDialog("重启「\(item.name)」？", isPresented: $restart, titleVisibility: .visible) {
            Button("重启实例") { workspace.openDesktop(item, action: .restart) }
            Button("取消", role: .cancel) {}
        } message: { Text("请先保存工作。将关闭此实例的 Skydive 和桌面版，再按原项目和当前代理设置启动桌面版。") }
        .confirmationDialog("退出「\(item.name)」？", isPresented: $quit, titleVisibility: .visible) {
            Button("退出实例", role: .destructive) { workspace.openDesktop(item, action: .quit) }
            Button("取消", role: .cancel) {}
        } message: { Text("请先保存工作。仅退出此实例的桌面版和关联的 Skydive，保留账号绑定和项目。") }
    }
}
