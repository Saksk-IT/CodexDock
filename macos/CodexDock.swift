import AppKit
import SwiftUI

@main
enum Entry {
    @MainActor static func main() throws {
        if CommandLine.arguments.dropFirst().elementsEqual(["--check-update-feed"]) {
            Task {
                do {
                    let key = try MacUpdate.publicKey(in: Bundle.main.bundleURL)
                    let release = try await ReleaseReader.latest(key: key)
                    print("Verified Mac update feed \(release.version)")
                    exit(0)
                } catch {
                    print("Mac update feed verification failed")
                    exit(1)
                }
            }
            dispatchMain()
        }
        if CommandLine.arguments.dropFirst().elementsEqual(["--smoke-test"]) {
            // Exercise the same bundle-relative helper, decoder and view as a Finder launch.
            _ = NSApplication.shared
            let appURL = Bundle.main.bundleURL
            try MacUpdate.validate(appURL, version: Updates.version, key: MacUpdate.publicKey(in: appURL))
            let workspace = Workspace()
            workspace.state = try Runtime.read()
            workspace.selection = workspace.state?.instances.first?.id
            let view = NSHostingView(rootView: Dashboard(workspace: workspace))
            let settings = NSHostingView(rootView: ClientSettings(workspace: workspace))
            let unsafeURL = Data(#"{"browser":"https://chatgpt.com.example.invalid/login"}"#.utf8)
            let safeURL = Data(#"{"browser":"https://auth.openai.com/"}"#.utf8)
            let isolated = ReplyImage.document("<script>sample()</script><svg><circle/></svg>")
            guard isolated?.contains("data:image/svg+xml;base64,") == true,
                  isolated?.contains("sample()") == false, ReplyImage.document("<svg>") == nil,
                  ReleaseReader.feed == "https://github.com/Saksk-IT/CodexDock/releases/latest/download/latest-macos-arm64.json",
                  !Release.valid("1.2.3/other"),
                  (try? Release.verified(Data(), key: Data())) == nil,
                  Dashboard.columnWidth(300, available: 800) == 220,
                  Dashboard.columnWidth(224.2, available: 940) == 224,
                  Dashboard.columnWidth(130, available: 940) == 184,
                  (try? Runtime.loginURL(unsafeURL)) == nil, (try? Runtime.loginURL(safeURL)) != nil,
                  view.fittingSize.width > 0, settings.fittingSize.height > 0 else {
                throw LaunchError(message: "工作台或客户端设置布局失败")
            }
            for page in Workspace.pages {
                workspace.selection = page
                let panel = NSHostingView(rootView: Dashboard(workspace: workspace))
                panel.frame = NSRect(x: 0, y: 0, width: 800, height: 540)
                panel.layoutSubtreeIfNeeded()
                guard panel.fittingSize.height > 0 else { throw LaunchError(message: "页面布局失败") }
            }
            if let item = workspace.state?.instances.last {
                let draft = try JSONEncoder().encode(Draft(item))
                guard let fields = try JSONSerialization.jsonObject(with: draft) as? [String: Any],
                      fields["id"] as? String == item.id else { throw LaunchError(message: "编辑实例编号不匹配") }
                let row = NSHostingView(rootView: AccountView(workspace: workspace, item: item))
                guard row.fittingSize.width > 0 else { throw LaunchError(message: "账号页布局失败") }
            }
            print("CodexDock UI OK (\(workspace.state?.instances.count ?? 0))")
            return
        }
        #if RECOVERY_TEST && !LAYOUT_TEST
        // Read existing per-instance opt-outs and desktop paths. Keep new
        // test UI preferences in the test bundle's own defaults domain.
        UserDefaults.standard.addSuite(named: "io.github.saksk-it.CodexDock")
        #endif
        DockApp.main()
    }
}

// Closing the window leaves the menu bar app running. Quit handling must
// outlive the dashboard, including when the user quits from the menu bar.
@MainActor
final class DockDelegate: NSObject, NSApplicationDelegate {
    weak var workspace: Workspace?

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    func applicationWillTerminate(_ notification: Notification) {
        if let workspace { Updates.shared.install(automatic: true, workspace: workspace) }
        ProxyEngine.shared.stop()
        Journal.shared.flush()
    }
}

struct DockApp: App {
    #if RECOVERY_TEST
    private let windowName = "CodexDock · 切号测试版"
    #else
    private let windowName = "CodexDock"
    #endif
    @NSApplicationDelegateAdaptor(DockDelegate.self) private var delegate
    @StateObject private var workspace = Workspace(awaitingPermissions: AccessSetup.onLaunch)
    @State private var accessGuide = false
    @AppStorage("showMenuBar") private var showMenuBar = true
    #if LAYOUT_TEST
    @Environment(\.openWindow) private var openWindow
    #endif

    var body: some Scene {
        Window(windowName, id: "workspace") {
            Dashboard(workspace: workspace)
                #if LAYOUT_TEST
                .preferredColorScheme(workspace.layoutDark ? .dark : .light)
                .onAppear { LayoutTest.start(workspace, openWindow: openWindow) }
                #else
                .onAppear {
                    if delegate.workspace == nil {
                        delegate.workspace = workspace
                        Journal.shared.add("startup")
                        #if RECOVERY_TEST
                        workspace.selection = "recovery"
                        if !NSRunningApplication.runningApplications(withBundleIdentifier: "io.github.saksk-it.CodexDock").isEmpty {
                            workspace.notice = "检测到其他版本的工作台。请先退出另一个 CodexDock，避免两个版本同时操作同一实例。"
                        }
                        #endif
                    }
                    if workspace.awaitingPermissions {
                        accessGuide = true
                        return
                    }
                    workspace.restoreHistory()
                    if let issue = UserDefaults.standard.string(forKey: "lastUpdateProblem") {
                        workspace.notice = issue
                        UserDefaults.standard.removeObject(forKey: "lastUpdateProblem")
                    }
                    workspace.run()
                }
                .sheet(isPresented: $accessGuide, onDismiss: {
                    workspace.finishAccessGuide()
                }) { AccessGuide(firstLaunch: true) }
                .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
                    guard NSApp.modalWindow == nil, NSApp.keyWindow?.sheetParent == nil else { return }
                    workspace.run()
                }
                #endif
        }
        .defaultSize(width: 1000, height: 700)
        .windowToolbarStyle(.unified(showsTitle: false))
        .commands {
            CommandMenu("工作台") {
                Button("实例总览") { workspace.selection = "overview" }.keyboardShortcut("0")
                Button("账号库") { workspace.selection = "library" }.keyboardShortcut("1")
                Button("代理管理") { workspace.selection = "routes" }.keyboardShortcut("2")
                Button("任务记录") { workspace.selection = "activities" }.keyboardShortcut("3")
                Button("会话总览") { workspace.selection = "sessions" }.keyboardShortcut("4")
                Button("会话恢复") { workspace.selection = "recovery" }.keyboardShortcut("5")
                Divider()
                Button("刷新全部额度") { workspace.enqueue(workspace.refreshTargets) }
                    .keyboardShortcut("r", modifiers: [.command, .shift])
            }
        }
        Settings { ClientSettings(workspace: workspace) }
        MenuBarExtra(isInserted: $showMenuBar) {
            DockMenu(workspace: workspace)
        } label: {
            MenuLabel(workspace: workspace)
        }
    }
}

struct Dashboard: View {
    @ObservedObject var workspace: Workspace
    @State private var editor: Draft?
    @State private var organizing: Instance?
    @State private var binding: Instance?
    @ObservedObject private var updates = Updates.shared

    @AppStorage("showSidebar") private var showSidebar = true
    @AppStorage("sidebarWidth") private var sidebarWidth = 220.0
    @GestureState private var drag = 0.0

    static func columnWidth(_ preferred: Double, available: Double) -> Double {
        min(max(preferred.rounded(), 184), max(184, min(300, available - 580)))
    }

    private func separator(available: Double) -> some View {
        Divider().overlay {
            Color.clear.frame(width: 8).contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 2, coordinateSpace: .global)
                    .updating($drag) { gesture, value, _ in value = gesture.translation.width }
                    .onEnded { gesture in
                        let width = Self.columnWidth(sidebarWidth, available: available)
                        sidebarWidth = Self.columnWidth(width + gesture.translation.width, available: available)
                    })
                .onTapGesture(count: 2) { sidebarWidth = 220 }
                .onHover { over in
                    if over { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() }
                }
        }.zIndex(1)
    }

    var body: some View {
        // Only this divider draws the sidebar seam. Detail views cannot move
        // it when their content or intrinsic widths change.
        GeometryReader { geometry in
            let available = geometry.size.width
            let width = Self.columnWidth(sidebarWidth, available: available)
            HStack(spacing: 0) {
                if showSidebar {
                    sidebar.frame(width: Self.columnWidth(width + drag, available: available))
                    separator(available: available)
                        #if LAYOUT_TEST
                        .background(LayoutProbe(name: "divider"))
                        #endif
                }
                detail.dockControls().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .frame(minWidth: 800, minHeight: 540)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if let notice = workspace.notice {
                HStack {
                    Image(systemName: "info.circle")
                    Text(notice)
                    Spacer()
                    Button("知道了") { workspace.notice = nil }.buttonStyle(.borderless)
                }.padding(.horizontal, 14).padding(.vertical, 9).background(.bar)
                    .task(id: notice) {
                        try? await Task.sleep(for: .seconds(7))
                        if !Task.isCancelled && workspace.notice == notice { workspace.notice = nil }
                    }
            }
        }
        .toolbar {
            ToolbarItem(placement: .navigation) {
                Button { showSidebar.toggle() } label: {
                    Label("显示或隐藏侧栏", systemImage: "sidebar.left")
                }.keyboardShortcut("s", modifiers: [.control, .command])
            }
            ToolbarItem { Spacer() }
            ToolbarItemGroup(placement: .primaryAction) {
                if !showSidebar {
                    Menu {
                        Button("实例总览") { workspace.selection = "overview" }
                        Button("账号库") { workspace.selection = "library" }
                        Button("代理管理") { workspace.selection = "routes" }
                        Button("任务记录") { workspace.selection = "activities" }
                        Button("会话总览") { workspace.selection = "sessions" }
                        Button("会话恢复") { workspace.selection = "recovery" }
                        Divider()
                        ForEach(workspace.active) { item in
                            Button(item.name) { workspace.selection = item.id }
                        }
                        Button("新建实例…") { editor = Draft() }
                    } label: { Label("切换页面", systemImage: "rectangle.stack") }
                }
                if workspace.busy || !workspace.jobs.isEmpty || !workspace.launching.isEmpty {
                    ProgressView().controlSize(.small)
                        .padding(.leading, 10)
                        .accessibilityLabel("正在刷新或执行任务")
                        #if LAYOUT_TEST
                        .background(SidebarProbe(key: "toolbar-progress"))
                        #endif
                }
                SettingsLink {
                    Label(updates.tag == nil ? "设置" : "有新版本", systemImage: updates.tag == nil ? "gearshape" : "arrow.down.circle.fill")
                }
                Button { workspace.run() } label: { Label("刷新", systemImage: "arrow.clockwise") }
                    .keyboardShortcut("r").disabled(workspace.busy)
            }
        }
        .sheet(item: $editor) { draft in
            if draft.email != nil { AccountEditor(draft: draft, workspace: workspace) }
            else { InstanceEditor(draft: draft, workspace: workspace) }
        }
        .sheet(item: $organizing) { item in ClassifySheet(workspace: workspace, item: item) }
        .sheet(item: $binding) { item in BindingSheet(workspace: workspace, unit: item) }
        .sheet(item: $workspace.report) { event in ReplyView(event: event) }
        .sheet(item: $workspace.removal) { item in
            RemovalSheet(workspace: workspace, item: item)
        }
        .alert(item: $workspace.forcedExit) { request in
            Alert(title: Text("强制退出「\(request.item.name)」\(request.restart ? "并重启" : "")？"),
                  message: Text("窗口尚未正常退出。此实例的未保存工作及正在运行的任务可能丢失。确认保存后，将结束此实例仍在运行的桌面版和关联的 Skydive。"),
                  primaryButton: .destructive(Text(request.restart ? "强制退出并重启" : "强制退出")) {
                    workspace.openDesktop(request.item, action: request.restart ? .restart : .quit, confirmed: request)
                  }, secondaryButton: .cancel(Text("继续等待")))
        }
        .alert(item: $workspace.unbinding) { target in
            Alert(title: Text("解除「\(target.name)」的账号绑定？"),
                  message: Text("最新登录将保存在账号库，项目、会话和配置留在原实例。"),
                  primaryButton: .default(Text("解除绑定")) {
                    do { workspace.run(["bind", target.id], input: try workspace.bindingInput(target, account: nil)) }
                    catch { workspace.error = error.localizedDescription }
                  }, secondaryButton: .cancel(Text("取消")))
        }
        .alert("操作未完成", isPresented: Binding(
            get: { workspace.error != nil },
            set: { if !$0 { workspace.error = nil } }
        )) { Button("好", role: .cancel) {} } message: { Text(workspace.error ?? "") }
    }

    private func navigationItem(_ title: String, symbol: String) -> some View {
        HStack(spacing: 10) {
            Image(systemName: symbol).imageScale(.large).frame(width: 18)
            Text(title)
        }.padding(.vertical, 4)
    }

    // Use an explicit destination for the entire row. A changing count must
    // never wrap the selection tag or become a separate click target.
    private func destination(_ key: String, _ title: String, _ symbol: String, count: Int = 0) -> some View {
        Button {
            workspace.selection = key
        } label: {
            HStack(spacing: 8) {
                navigationItem(title, symbol: symbol)
                Spacer(minLength: 0)
                if count > 0 {
                    Text(count.formatted()).font(.caption.weight(.medium)).monospacedDigit()
                        .padding(.horizontal, 6).padding(.vertical, 1)
                        .background(.primary.opacity(0.12), in: Capsule())
                }
            }
            .frame(maxWidth: .infinity, minHeight: 30, alignment: .leading)
            .contentShape(Rectangle())
            #if LAYOUT_TEST
            .background(SidebarProbe(key: key).allowsHitTesting(false))
            #endif
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
        .accessibilityValue(count > 0 ? "\(count) 项任务" : "")
        .accessibilityIdentifier("workspace.\(key)")
        .tag(key)
    }

    private var sidebar: some View {
        VStack(spacing: 0) {
            List(selection: $workspace.selection) {
                Section("工作台") {
                    destination("overview", "实例总览", "square.grid.2x2")
                    destination("library", "账号库", "person.2")
                    destination("routes", "代理管理", "network")
                    destination("activities", "任务记录", "clock.arrow.circlepath",
                                count: workspace.jobs.count + workspace.batch.count)
                    destination("sessions", "会话总览", "bubble.left.and.bubble.right")
                    destination("recovery", "会话恢复", "arrow.counterclockwise.circle")
                }
                Section("我的实例") {
                    ForEach(workspace.active) { item in
                        HStack(spacing: 10) {
                            Image(systemName: item.options.favorite ? "star.fill" : "rectangle.stack")
                                .imageScale(.large).frame(width: 18)
                            Text(item.name).lineLimit(1)
                            Spacer()
                            if let operation = workspace.desktopProgress[item.id] {
                                ProgressView().controlSize(.small).accessibilityLabel(operation.rawValue)
                            } else if item.pid != nil {
                                Circle().fill(.green).frame(width: 7, height: 7)
                                    .accessibilityLabel(workspace.desktopStatus(item)).help(workspace.desktopHint(item))
                            }
                        }
                        .padding(.vertical, 5).tag(item.id)
                        .contextMenu {
                            Button("编辑实例") { editor = Draft(item) }
                            Button(item.options.favorite ? "取消置顶" : "置顶") {
                                workspace.update(item) { $0.favorite.toggle() }
                            }
                            Button(item.pid == nil ? "启动桌面版" : "定位窗口") { workspace.openDesktop(item) }
                                .disabled(workspace.state?.desktop == nil || workspace.launching.contains(item.id))
                            Button(item.accountId == nil ? "选择账号…" : "切换账号…") { binding = item }
                                .disabled(!workspace.readyForSwitch(item))
                            if item.accountId != nil {
                                Button("解除账号绑定…") { workspace.requestUnbind(item) }
                                    .disabled(item.pid != nil || workspace.occupied(item))
                            }
                            Button("刷新额度") { workspace.enqueue([item]) }.disabled(!item.hasLogin)
                            if !item.hasLogin && item.project == nil && item.pid == nil {
                                Button("移入账号库…") { organizing = item }
                            }
                            Button("归档实例") { workspace.change([item], action: "archive") }
                                .disabled(item.pid != nil || workspace.jobs[item.id] != nil)
                        }
                    }
                }
            }
            .listStyle(.sidebar)
            Divider()
            if let archived = workspace.state?.instances.filter({ $0.options.archived }), !archived.isEmpty {
                Menu("已归档实例（\(archived.count)）") {
                    ForEach(archived) { item in
                        Menu(item.name) {
                            Button("恢复") { workspace.change([item], action: "restore") }
                            Button("删除实例…", role: .destructive) { workspace.removal = item }
                        }
                    }
                }.padding(.horizontal, 12).padding(.top, 8)
                #if LAYOUT_TEST
                .background(SidebarProbe(key: "archived-menu"))
                #endif
            }
            HStack {
                Button { editor = Draft() } label: {
                    navigationItem("新建实例", symbol: "plus.circle")
                        .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.plain).keyboardShortcut("n")
                .padding(.horizontal, 16).padding(.vertical, 10).disabled(workspace.busy)
            }
        }
    }

    @ViewBuilder private var detail: some View {
            if workspace.state == nil {
                if workspace.initialLoadFailed {
                    ContentUnavailableView {
                        Label("未能读取实例", systemImage: "exclamationmark.triangle")
                    } actions: {
                        Button("重试") { workspace.run() }
                    }
                } else {
                    ProgressView("正在读取实例和账号…")
                }
            } else if workspace.selection == "overview" {
                InstanceOverview(workspace: workspace) { editor = Draft() }
            } else if workspace.selection == "recovery" {
                RecoveryHub(workspace: workspace)
            } else if workspace.selection == "library" {
                LibraryView(workspace: workspace) { editor = $0 }
            } else if workspace.selection == "routes" {
                RoutesView(workspace: workspace) { editor = Draft($0) }
            } else if workspace.selection == "activities" {
                ActivitiesView(workspace: workspace)
            } else if workspace.selection == "sessions" {
                SessionsOverview(workspace: workspace)
            } else if let item = workspace.current, let state = workspace.state {
                InstanceView(workspace: workspace, state: state, item: item) {
                    editor = Draft(item)
                }.id(item.id)
            } else if workspace.busy {
                ProgressView("正在读取实例…")
            } else {
                ContentUnavailableView {
                    Label("创建第一个实例", systemImage: "rectangle.stack.badge.plus")
                } description: {
                    Text("每个实例使用独立的 Codex 目录。首次启动后，在对应窗口登录。")
                } actions: {
                    Button("新建实例") { editor = Draft() }.buttonStyle(.borderedProminent)
                }
            }
    }
}

private struct InstanceView: View {
    @ObservedObject var workspace: Workspace
    let state: Snapshot
    let item: Instance
    let edit: () -> Void
    @State private var picking = false

    var body: some View {
        let operation = workspace.desktopProgress[item.id]
        let starting = operation != nil
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 8) {
                Text(item.name).font(.largeTitle.bold()).lineLimit(1).help(item.name)
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "instance-title"))
                    #endif
                if item.pid != nil && !starting {
                    Label(workspace.desktopStatus(item), systemImage: "checkmark.circle.fill").foregroundStyle(.green)
                        .help(workspace.desktopHint(item))
                }
                Spacer()
                Button("编辑实例", action: edit).disabled(starting)
                if item.pid != nil && !starting {
                    DesktopControls(workspace: workspace, item: item)
                }
            }
            HStack(spacing: 8) {
                Button { workspace.openDesktop(item) } label: {
                    Label(item.pid == nil ? "启动桌面版" : "定位窗口", systemImage: "macwindow")
                }.buttonStyle(.borderedProminent).disabled(state.desktop == nil || starting)
                Button { picking = true } label: {
                    Label(item.accountId == nil ? "选择账号" : "切换账号", systemImage: "person.2")
                }.disabled(!workspace.readyForSwitch(item))
                Button { workspace.run(["terminal", item.id]) } label: {
                    Label("启动 CLI", systemImage: "terminal")
                }.disabled(state.cli == nil)
                Button("恢复会话", systemImage: "arrow.counterclockwise") { workspace.detailTab = 1 }.disabled(state.cli == nil)
            }
            if let operation {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text(operation.rawValue).font(.callout)
                }
                .accessibilityElement(children: .combine)
                #if LAYOUT_TEST
                .background(LayoutProbe(name: "desktop-progress"))
                #endif
            }
            Picker("实例详情", selection: $workspace.detailTab) {
                Text("账号与额度").tag(0)
                Text("会话").tag(1)
                Text("目录与客户端").tag(2)
            }.pickerStyle(.segmented).labelsHidden()
            if workspace.detailTab == 1 {
                SessionView(workspace: workspace, item: item)
            } else {
                ScrollView {
                    if workspace.detailTab == 0 {
                        AccountView(workspace: workspace, item: item)
                    } else {
                        paths
                    }
                }
            }
        }
        .padding(24).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .disabled(workspace.busy)
        .sheet(isPresented: $picking) { BindingSheet(workspace: workspace, unit: item) }
    }

    private var paths: some View {
        VStack(alignment: .leading, spacing: 20) {
                GroupBox {
                    VStack(spacing: 12) {
                        PathRow(title: "项目目录", path: item.workdir)
                        Divider()
                        PathRow(title: "实例目录", path: item.home)
                    }.padding(10)
                } label: { Label("本机目录", systemImage: "folder") }
                GroupBox {
                    VStack(spacing: 12) {
                        PathRow(title: "桌面版", path: state.desktop, error: state.desktopError)
                        Divider()
                        PathRow(title: "Codex CLI", path: state.cli, error: state.cliError)
                    }.padding(10)
                } label: { Label("客户端", systemImage: "app.dashed") }
                HStack(alignment: .top, spacing: 12) {
                    Image(systemName: "info.circle").foregroundStyle(.secondary)
                    VStack(alignment: .leading, spacing: 6) {
                        Text("使用 Skydive").font(.headline)
                        Text("在此实例的 ChatGPT 侧栏底部打开 Skydive。在此实例换号、退出或重启时，会一并关闭已确认归属的 Skydive。需要 macOS 26 或更高版本及可用账号。")
                            .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                        Link("查看 OpenAI 使用说明", destination: URL(string: "https://help.openai.com/en/articles/20001745")!)
                    }
                }
        }
    }
}

private struct PathRow: View {
    let title: String
    let path: String?
    var error: String? = nil

    var body: some View {
        HStack(spacing: 12) {
            Text(title).frame(width: 72, alignment: .leading).fixedSize()
            if let path {
                Text((path as NSString).abbreviatingWithTildeInPath)
                    .lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary)
                    .textSelection(.enabled).help(path)
                Spacer(minLength: 0)
                let available = FileManager.default.fileExists(atPath: path)
                Button {
                    NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
                } label: { Image(systemName: "arrow.up.forward.square").frame(width: 22, height: 22).contentShape(Rectangle()) }
                    .buttonStyle(.plain).fixedSize().foregroundStyle(.secondary).disabled(!available)
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: title))
                    #endif
                    .accessibilityLabel("在访达中显示\(title)")
                    .help(available ? "在访达中显示" : "首次启动时创建目录")
            } else {
                Text(error ?? "未找到").foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                Spacer()
            }
        }
    }
}

struct Draft: Identifiable, Encodable {
    var id: String { original ?? "new" }
    enum CodingKeys: String, CodingKey {
        case original = "id", name, project, options, email
    }
    var options: Options
    var original: String?
    var name: String
    var project: String?
    var email: String?

    static func account() -> Draft {
        var draft = Draft()
        draft.email = ""
        return draft
    }

    init(_ item: Instance? = nil) {
        email = item?.isAccount == true ? (item?.email ?? "") : nil
        options = item?.options ?? Options()
        original = item?.id
        name = item?.name ?? ""
        project = item?.project
    }
}

struct InstanceEditor: View {
    @Environment(\.dismiss) private var dismiss
    @State var draft: Draft
    @ObservedObject var workspace: Workspace
    @State private var problem: String?
    @State private var tagText = ""
    @State private var clientProxy = false
    @State private var backgroundProxy = false
    private var missingRoute: Bool {
        (clientProxy && draft.options.proxy.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty) ||
        (backgroundProxy && draft.options.taskProxy.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }
    private var existing: [Instance] { workspace.state?.instances ?? [] }

    private var name: String { draft.name.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var duplicate: Bool { existing.contains { $0.id != draft.original && $0.name == name } }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Label(draft.original == nil ? "新建实例" : "编辑实例", systemImage: "rectangle.stack")
                .font(.title2.bold())
            if draft.original == nil {
                Text("每个实例保留自己的项目和会话。创建后可从账号库绑定账号。")
                    .foregroundStyle(.secondary)
            }
            TextField("实例名称", text: $draft.name).textFieldStyle(.roundedBorder)
            if duplicate { Text("此名称已被使用").foregroundStyle(.red) }
            HStack {
                Text(draft.project ?? "使用独立工作目录").truncationMode(.middle).lineLimit(1)
                Spacer()
                if draft.project != nil { Button("还原默认") { draft.project = nil } }
                Button("选择项目…") {
                    let panel = NSOpenPanel()
                    panel.canChooseDirectories = true
                    panel.canChooseFiles = false
                    panel.allowsMultipleSelection = false
                    if panel.runModal() == .OK { draft.project = panel.url?.path }
                }
            }
            Divider()
            TextField("分组（可选）", text: $draft.options.group).textFieldStyle(.roundedBorder)
            TextField("备注（可选）", text: $draft.options.note, axis: .vertical).lineLimit(2...4).textFieldStyle(.roundedBorder)
            HStack {
                Toggle("置顶", isOn: $draft.options.favorite)
                Toggle("标记降智", isOn: $draft.options.flagged)
            }
            TagEditor(tags: $draft.options.tags, text: $tagText)
            RouteEditor(title: "客户端", inherit: "跟随系统", address: $draft.options.proxy, custom: $clientProxy)
            RouteEditor(title: "后台任务", inherit: "跟随客户端", address: $draft.options.taskProxy, custom: $backgroundProxy)
            Text("客户端代理在下次启动时生效。后台代理用于额度、授权和账号任务，浏览器使用自身的网络设置。")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            if let problem { Text(problem).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true) }
            HStack {
                Spacer()
                Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("保存") {
                    draft.name = name
                    draft.options.proxy = draft.options.proxy.trimmingCharacters(in: .whitespacesAndNewlines)
                    draft.options.taskProxy = draft.options.taskProxy.trimmingCharacters(in: .whitespacesAndNewlines)
                    workspace.configure(draft) { message in
                        if let message { problem = message } else { dismiss() }
                    }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(name.isEmpty || name.unicodeScalars.count > 64 || duplicate || draft.options.group.unicodeScalars.count > 48 ||
                          draft.options.note.unicodeScalars.count > 500 || !tagText.isEmpty || missingRoute)
            }
        }.padding(24).frame(width: 500).disabled(workspace.busy)
            .interactiveDismissDisabled(workspace.busy)
    }
}
