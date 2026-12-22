import SwiftUI

struct DockEditor<Fields: View, Extra: View>: View {
    @Environment(\.dismiss) private var dismiss
    let title: String
    let submit: String
    let disabled: Bool
    var message: String?
    var warning = false
    var scoped = false
    let notice: String
    let save: () -> Void
    @ViewBuilder let fields: () -> Fields
    @ViewBuilder let extra: () -> Extra

    var body: some View {
        VStack(spacing: 0) {
            DockSheetHeader(title: title)
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: scoped ? 22 : 21) { fields() }
                    .environment(\.dockScopedEditor, scoped)
                Spacer(minLength: 6)
                HStack(spacing: 10) {
                    Image(systemName: message == nil ? "info.circle" : "exclamationmark.circle")
                        .font(.system(size: 15)).foregroundStyle(warning || message != nil ? DockInk.orange : DockInk.muted)
                    Text(message ?? notice).foregroundStyle(DockInk.text).lineLimit(2).help(message ?? notice)
                    Spacer(minLength: 0)
                    if message == nil { extra() }
                }.padding(.horizontal, 14).frame(height: 46)
                    .background(warning || message != nil ? Color.orange.opacity(0.13) : DockInk.rail,
                                in: RoundedRectangle(cornerRadius: 9))
            }.padding(.horizontal, 28).padding(.top, 26).padding(.bottom, 29)
            DockInk.line.frame(height: 1)
            HStack(spacing: 10) {
                Spacer()
                Button("取消") { dismiss() }.buttonStyle(DockButton(width: 76)).keyboardShortcut(.cancelAction)
                Button(submit, action: save).buttonStyle(DockButton(kind: .main, width: scoped ? 110 : 125))
                    .keyboardShortcut(.defaultAction).disabled(disabled)
            }.padding(.horizontal, 24).frame(height: 67)
        }.font(.system(size: 13)).foregroundStyle(DockInk.ink)
            .frame(width: scoped ? 620 : 600, height: scoped ? 598 : 590).background(DockInk.panel)
    }
}

private struct ScopedEditorKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var dockScopedEditor: Bool {
        get { self[ScopedEditorKey.self] }
        set { self[ScopedEditorKey.self] = newValue }
    }
}

struct DockField<Content: View>: View {
    @Environment(\.dockScopedEditor) private var scoped
    let title: String
    @ViewBuilder let content: () -> Content
    init(_ title: String, @ViewBuilder content: @escaping () -> Content) {
        self.title = title
        self.content = content
    }

    var body: some View {
        HStack(spacing: 0) {
            Text(title).font(.system(size: 14, weight: .medium)).frame(width: scoped ? 130 : 124, alignment: .leading)
            content().frame(maxWidth: .infinity, alignment: .leading)
        }.foregroundStyle(DockInk.text).frame(height: 37)
    }
}

extension View {
    func dockInput() -> some View {
        textFieldStyle(.plain).padding(.horizontal, 12).frame(height: 37).dockPanel(8)
    }
}

struct DockRouteField: View {
    @Environment(\.dockScopedEditor) private var scoped
    let inherit: String
    var forward = false
    @Binding var address: String
    @Binding var custom: Bool
    @State private var nodes: [ProxyNode] = []
    private var value: String {
        if address.isEmpty { return inherit }
        if address == "direct" { return "直连" }
        return ProxyEngine.label(address)
    }

    var body: some View {
        if custom {
            HStack {
                TextField("IP:端口 或 localhost:端口", text: $address).autocorrectionDisabled()
                Button { address = ""; custom = false } label: { Image(systemName: "xmark.circle") }
                    .buttonStyle(.plain).help("还原默认网络")
            }.dockInput()
        } else {
            DockMenuField(title: value, width: scoped ? 434 : 420, forward: scoped || forward) {
                Button(inherit) { address = "" }
                Button("直连") { address = "direct" }
                Button("HTTP 代理…") {
                    if address.hasPrefix("node:") || address == "direct" { address = "" }
                    custom = true
                }
                if !nodes.isEmpty {
                    Divider()
                    ForEach(nodes) { node in Button(node.name) { address = node.route } }
                }
            }.task { nodes = await Task.detached { (try? ProxyEngine.shared.status().nodes) ?? [] }.value }
        }
    }
}

struct EditorCheck: View {
    let title: String
    @Binding var checked: Bool
    var body: some View {
        HStack(spacing: 10) {
            Toggle(title, isOn: $checked).labelsHidden().toggleStyle(DockCheckStyle())
            Button(title) { checked.toggle() }.buttonStyle(.plain)
        }.font(.system(size: 14)).foregroundStyle(DockInk.text).frame(height: 37)
    }
}
