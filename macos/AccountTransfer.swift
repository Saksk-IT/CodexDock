import SwiftUI
import UniformTypeIdentifiers

struct DockReceipt: View {
    @Environment(\.dismiss) private var dismiss
    let title: String
    let icon: String
    let summary: String
    let detail: String
    let action: String
    let proceed: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            DockSheetHeader(title: title)
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 16) {
                    Image(systemName: icon).font(.system(size: 20)).foregroundStyle(DockInk.blue).frame(width: 22)
                    Text(summary).font(.system(size: 14, weight: .semibold)).lineLimit(2).help(summary)
                }.frame(height: 40)
                Text(detail).font(.system(size: 13)).foregroundStyle(DockInk.muted).lineLimit(2).help(detail)
            }.padding(.horizontal, 28).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            DockInk.line.frame(height: 1)
            HStack(spacing: 10) {
                Spacer()
                Button("返回") { dismiss() }.buttonStyle(DockButton(width: 76)).keyboardShortcut(.cancelAction)
                Button(action, action: proceed).buttonStyle(DockButton(kind: .main, width: 135)).keyboardShortcut(.defaultAction)
            }.padding(.horizontal, 24).frame(height: 67)
        }.foregroundStyle(DockInk.ink).frame(width: 594, height: 260).background(DockInk.panel)
    }
}

struct RefreshReceipt: View {
    let result: RefreshProgress
    let review: () -> Void
    private var summary: String {
        var text = "已检查 \(result.completed - result.cancelled) 个账号，其中 \(result.completed - result.failed - result.cancelled) 个成功"
        if result.loginRequired > 0 { text += "，\(result.loginRequired) 个需要重新授权" }
        if result.failed > result.loginRequired { text += "，\(result.failed - result.loginRequired) 个失败" }
        if result.cancelled > 0 { text += "，\(result.cancelled) 个已取消" }
        return text + "。"
    }
    var body: some View {
        DockReceipt(title: "额度刷新结束", icon: "arrow.triangle.2.circlepath", summary: summary,
                    detail: result.loginRequired > 0 ? "登录已失效的账号保留上次结果并标明更新时间。" : "可在任务记录中查看失败或已取消的操作。",
                    action: result.failed > 0 ? "查看失败记录" : "查看任务记录", proceed: review)
    }
}

struct ExportScope: Identifiable {
    let id = UUID()
    let visible: [Instance]
    let selected: [Instance]
}

struct ExportAccounts: View {
    @ObservedObject var workspace: Workspace
    let scope: ExportScope
    @Environment(\.dismiss) private var dismiss
    @State private var allVisible = false
    @State private var includeDetails = true
    @State private var password = false
    @State private var seed = false
    @State private var confirm = false
    @State private var problem: String?
    private var filtered: Bool { allVisible || scope.selected.isEmpty }
    private var items: [Instance] { filtered ? scope.visible : scope.selected }
    private var scopeName: String {
        (filtered ? "当前筛选结果" : "已选账号") + " · \(items.count) 个账号"
    }

    var body: some View {
        DockEditor(title: "导出账号", submit: "核对并导出", disabled: items.isEmpty,
                   message: problem, warning: true, notice: "导出文件可能包含可直接登录的明文凭据。请妥善保存。", save: {
            guard items.count <= 500 else { problem = "每次最多导出 500 个账号，请缩小筛选范围。"; return }
            confirm = true
        }) {
            DockField("导出范围") {
                DockMenuField(title: scopeName, width: 420) {
                    if !scope.selected.isEmpty {
                        Button("已选账号 · \(scope.selected.count) 个账号") { allVisible = false; problem = nil }
                    }
                    Button("当前筛选结果 · \(scope.visible.count) 个账号") { allVisible = true; problem = nil }
                }
            }
            DockField("文件格式") { Text("JSON").frame(maxWidth: .infinity, alignment: .leading).dockInput() }
            VStack(alignment: .leading, spacing: 8) {
                Text("附加资料").font(.system(size: 14, weight: .medium)).frame(height: 37)
                EditorCheck(title: "分组、标签和备注", checked: $includeDetails)
                EditorCheck(title: "本机密码", checked: $password)
                EditorCheck(title: "验证器密钥", checked: $seed)
            }
        } extra: { EmptyView() }
        .disabled(workspace.busy).interactiveDismissDisabled(workspace.busy)
        .sheet(isPresented: $confirm) {
            DockReceipt(title: "确认导出 \(items.count) 个账号？", icon: "tray.and.arrow.down",
                        summary: "导出前核对登录身份，排除不匹配的记录。",
                        detail: "文件可能包含可直接登录的明文凭据，请保存在安全位置。", action: "选择位置", proceed: export)
        }
    }

    private func export() {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.json]
        panel.nameFieldStringValue = "CodexDock-accounts.json"
        guard panel.runModal() == .OK, let path = panel.url?.path else { return }
        confirm = false
        // Retain the exact scope reviewed even if the table refreshed while the panel was open.
        guard !workspace.busy, items.allSatisfy({ saved in
            workspace.library.contains { $0.id == saved.id && $0.email == saved.email && $0.binding == saved.binding }
        }) else { problem = "账号资料已变化，请返回账号库重新选择。"; return }
        do {
            var request: [String: Any] = ["path": path, "ids": items.map(\.id), "includeDetails": includeDetails]
            if password || seed {
                request["credentials"] = try workspace.exportCredentials(for: items, password: password, seed: seed)
            }
            workspace.run(["export"], input: try JSONSerialization.data(withJSONObject: request)) { message in
                if let message { problem = message } else { dismiss() }
            }
        } catch { problem = error.localizedDescription }
    }
}

struct ImportAccounts: View {
    private struct Preview: Decodable {
        let total: Int
        let privateFields: Bool
    }
    @ObservedObject var workspace: Workspace
    let imported: () -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var files: [URL] = []
    @State private var verify = UserDefaults.standard.bool(forKey: "verifyImported")
    @State private var checking = false
    @State private var preview: Preview?
    @State private var confirm = false
    @State private var paste = false
    @State private var problem: String?
    private var selection: String {
        if files.isEmpty { return "选择 JSON 或 JSONL 账号文件" }
        return files.count == 1 ? files[0].lastPathComponent : "已选择 \(files.count) 个文件"
    }

    var body: some View {
        DockEditor(title: "导入账号", submit: checking ? "检查中…" : "检查文件", disabled: files.isEmpty,
                   message: problem, warning: true, notice: "仅导入可信来源的文件，登录资料可能包含敏感信息。", save: inspect) {
            HStack(spacing: 0) {
                Text("账号文件").fontWeight(.semibold).foregroundStyle(DockInk.blue)
                    .frame(maxWidth: .infinity, minHeight: 32).background(DockInk.panel, in: RoundedRectangle(cornerRadius: 7))
                Button { paste = true } label: {
                    Text("粘贴文本").frame(maxWidth: .infinity, minHeight: 32).contentShape(Rectangle())
                }.buttonStyle(.plain)
            }.padding(3).background(DockInk.rail, in: RoundedRectangle(cornerRadius: 8))
            VStack(spacing: 14) {
                Image(systemName: "tray.and.arrow.up").font(.system(size: 25)).foregroundStyle(DockInk.blue)
                Text(selection).lineLimit(1).truncationMode(.middle).font(.system(size: 15, weight: .medium))
                Button("选择文件", systemImage: "folder", action: choose).buttonStyle(DockButton(width: 116))
            }.frame(maxWidth: .infinity).frame(height: 164).background(DockInk.paper, in: RoundedRectangle(cornerRadius: 10))
                .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(DockInk.line, style: StrokeStyle(dash: [5, 4])))
            VStack(alignment: .leading, spacing: 9) {
                EditorCheck(title: "导入后核对登录身份", checked: $verify)
                Text("核对通过后才可用于账号绑定。重名和身份冲突会单独列出。").foregroundStyle(DockInk.muted)
            }
        } extra: { EmptyView() }
        .disabled(workspace.busy || checking).interactiveDismissDisabled(workspace.busy || checking)
        .sheet(isPresented: $paste) {
            EmailImportView(workspace: workspace) {
                paste = false
                imported()
                dismiss()
            }
        }
        .sheet(isPresented: $confirm) {
            if let preview {
                DockReceipt(title: "检查导入结果", icon: "tray.and.arrow.up",
                            summary: "已检查 \(files.count) 个文件，共 \(preview.total) 条账号记录。",
                            detail: preview.privateFields ? "文件含密码或验证器密钥。确认后会在本机明文保存缺失的私密资料。" :
                                "保留已有登录资料。重复记录会合并，身份冲突时请核对原文件。",
                            action: "导入 \(preview.total) 个账号", proceed: commit)
            }
        }
    }

    private func choose() {
        let panel = NSOpenPanel()
        panel.message = "请选择自己的账号 JSON、JSONL 或 auth.json。每批最多 100 个文件、500 个账号，共 32 MB。"
        panel.prompt = "选择文件"
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.showsHiddenFiles = true
        guard panel.runModal() == .OK else { return }
        files = panel.urls
        problem = nil
        preview = nil
    }

    private func inspect() {
        guard !files.isEmpty && !checking else { return }
        checking = true
        let paths = files.map(\.path)
        Task {
            defer { checking = false }
            do {
                let data = try await Task.detached {
                    let input = try JSONEncoder().encode(["paths": paths])
                    return try Runtime.call(["preview-import"], input: input)
                }.value
                preview = try JSONDecoder().decode(Preview.self, from: data)
                confirm = true
            } catch { problem = error.localizedDescription }
        }
    }

    private func commit() {
        confirm = false
        do {
            let input = try JSONEncoder().encode(["paths": files.map(\.path)])
            workspace.run(["import"], input: input, verifyImported: verify) { message in
                if let message { problem = message } else { imported(); dismiss() }
            }
        } catch { problem = error.localizedDescription }
    }
}
