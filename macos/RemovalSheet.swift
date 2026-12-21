import SwiftUI

struct RemovalSheet: View {
    @ObservedObject var workspace: Workspace
    let item: Instance

    var body: some View {
        let reason = workspace.removalBlock(item)
        VStack(alignment: .leading, spacing: 16) {
            Label("删除已归档的实例？", systemImage: "trash").font(.title2.bold())
            Text(item.name).font(.headline).lineLimit(3).textSelection(.enabled)
            VStack(alignment: .leading, spacing: 10) {
                Label("会话、配置和桌面数据将移到废纸篓。", systemImage: "folder")
                Label("移除实例，清除它的恢复规则和日志。", systemImage: "list.bullet")
                Label("保留项目文件夹、账号库和本机私密资料。", systemImage: "checkmark.shield")
                Text((item.workdir as NSString).abbreviatingWithTildeInPath)
                    .lineLimit(2).truncationMode(.middle).help(item.workdir)
                    .font(.callout).foregroundStyle(.secondary).padding(.leading, 24)
            }.labelStyle(.titleAndIcon)
            Text(reason ?? "删除后无法从归档菜单恢复该实例。")
                .foregroundStyle(reason == nil ? Color.secondary : .orange)
                .fixedSize(horizontal: false, vertical: true)
            Divider()
            HStack {
                Spacer()
                Button("取消") { workspace.removal = nil }
                    .keyboardShortcut(.cancelAction).accessibilityIdentifier("remove-cancel")
                    #if LAYOUT_TEST
                    .background(SidebarProbe(key: "remove-cancel"))
                    #endif
                Button("删除实例", role: .destructive) { workspace.removeArchived(item) }
                    .disabled(reason != nil).accessibilityIdentifier("remove-confirm")
                    #if LAYOUT_TEST
                    .background(SidebarProbe(key: "remove-confirm"))
                    #endif
            }
        }.padding(24).frame(width: 440, alignment: .leading)
    }
}
