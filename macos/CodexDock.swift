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

// By default closing the window leaves the app running. Quit handling must
// outlive the dashboard, including when the user quits from the menu bar.
@MainActor
final class DockDelegate: NSObject, NSApplicationDelegate {
    weak var workspace: Workspace?

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        guard UserDefaults.standard.object(forKey: "keepRunning") as? Bool == false, let workspace else { return false }
        return !workspace.busy && workspace.launching.isEmpty && workspace.jobs.isEmpty &&
            workspace.batch.isEmpty && workspace.recoveryTasks.isEmpty && workspace.loginWindows.isEmpty &&
            workspace.pendingLogWrites.isEmpty && workspace.desktopProgress.isEmpty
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
        .defaultSize(width: 1280, height: 800)
        .windowStyle(.hiddenTitleBar)
        .commands {
            CommandMenu("工作台") {
                Button("实例总览") { workspace.selection = "overview" }.keyboardShortcut("0")
                Button("账号库") { workspace.selection = "library" }.keyboardShortcut("1")
                Button("代理管理") { workspace.selection = "routes" }.keyboardShortcut("2")
                Button("任务记录") { workspace.selection = "activities" }.keyboardShortcut("3")
                Button("会话总览") { workspace.selection = "sessions" }.keyboardShortcut("4")
                Button("会话恢复") { workspace.selection = "recovery" }.keyboardShortcut("5")
                Button("用量统计") { workspace.selection = "usage" }.keyboardShortcut("6")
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
        }.menuBarExtraStyle(.window)
    }
}

struct Dashboard: View {
    @ObservedObject var workspace: Workspace
    @State private var editor: Draft?
    @State private var organizing: Instance?
    @State private var binding: Instance?
    @ObservedObject private var updates = Updates.shared

    @AppStorage("showSidebar") private var showSidebar = true
    @AppStorage("sidebarWidth") private var sidebarWidth = 211.0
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
                .onTapGesture(count: 2) { sidebarWidth = 211 }
                .onHover { over in
                    if over { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() }
                }
        }.zIndex(1)
    }

    @AppStorage("completedTour") private var completed = false
    @State private var step: Int?
    @State private var example: Workspace?
    @State private var collapsedInTour = false
    private var shown: Workspace { example ?? workspace }
    private var expanded: Bool { step == nil ? showSidebar : !collapsedInTour }

    private func tour(_ n: Int) {
        collapsedInTour = false
        guard n < 6 else {
            completed = true
            step = nil
            example = nil
            return
        }
        example = Workspace.tourExample(step: n)
        step = n
    }

    private func focus(_ n: Int, _ size: CGSize, _ left: CGFloat) -> CGRect {
        let x = left + 32
        let card = size.width - left - 64
        let columns = max(1, Int((card + 16) / 308))
        switch n {
        case 0: return CGRect(x: (size.width + left) / 2 - 142, y: size.height / 2 + 14, width: 284, height: 45)
        case 1: return CGRect(x: 14, y: min(440, size.height - 185), width: left - 28, height: 76)
        case 2: return CGRect(x: x, y: 178, width: (card + 16) / CGFloat(columns) - 16, height: min(436, size.height - 185))
        case 3: return CGRect(x: x, y: 109, width: 340, height: 46)
        case 4: return CGRect(x: 14, y: 212, width: left - 28, height: 36)
        default: return CGRect(x: left - 46, y: 7, width: 30, height: 28)
        }
    }

    var body: some View {
        GeometryReader { geometry in
            let width = Self.columnWidth(sidebarWidth, available: geometry.size.width)
            let rail = expanded ? Self.columnWidth(width + drag, available: geometry.size.width) : 79
            HStack(spacing: 0) {
                sidebar.frame(width: rail).background(DockInk.rail)
                separator(available: geometry.size.width)
                    .allowsHitTesting(expanded)
                    #if LAYOUT_TEST
                        .background(LayoutProbe(name: "divider"))
                    #endif
                detail.id(step).dockControls().frame(maxWidth: .infinity, maxHeight: .infinity)
                    .padding(.top, 40).clipped()
            }
            .overlay(alignment: .topLeading) {
                Button {
                    showSidebar.toggle()
                } label: {
                    Image(systemName: "sidebar.left").frame(width: 30, height: 28).contentShape(Rectangle())
                }.buttonStyle(DockPlain()).foregroundStyle(DockInk.muted)
                    .keyboardShortcut("s", modifiers: [.control, .command])
                    .help(showSidebar ? "收起侧栏" : "展开侧栏")
                    #if LAYOUT_TEST
                        .background(LayoutProbe(name: "sidebar-toggle"))
                    #endif
                    .spotlight(5)
                    .offset(x: expanded ? rail - 45 : rail + 15, y: 7)
            }
            .overlay(alignment: .topTrailing) {
                if step == nil && (workspace.busy || !workspace.jobs.isEmpty || !workspace.launching.isEmpty) {
                    ProgressView().controlSize(.small).frame(width: 32, height: 32)
                        .accessibilityLabel("正在刷新或执行任务")
                        #if LAYOUT_TEST
                        .background(SidebarProbe(key: "toolbar-progress"))
                        #endif
                        .padding(.trailing, 30)
                }
            }
            .environment(\.dockTourPreview, step != nil)
            .accessibilityHidden(step != nil)
            .disabled(step != nil)
            .overlayPreferenceValue(SpotlightAnchors.self) { anchors in
                if let step {
                    GeometryReader { proxy in
                        let fallback = focus(step, geometry.size, rail + 1)
                        let measured = anchors[step].map { proxy[$0] } ?? fallback
                        let target = measured.intersects(CGRect(origin: .zero, size: proxy.size)) ? measured : fallback
                        TourOverlay(step: step, area: target, collapsed: $collapsedInTour, move: tour)
                    }
                }
            }
        }
        .background(DockInk.paper).foregroundStyle(DockInk.ink).tint(DockInk.blue)
        .ignoresSafeArea(.container, edges: .top)
        .frame(minWidth: 800, minHeight: 540)
        .onChange(of: workspace.state != nil, initial: true) {
            #if !LAYOUT_TEST && !RECOVERY_TEST
            if workspace.state != nil && !workspace.awaitingPermissions && !completed && step == nil { tour(0) }
            #endif
        }
        .onChange(of: workspace.newInstanceRequested && step == nil && !workspace.awaitingPermissions, initial: true) { _, requested in
            guard requested else { return }
            workspace.newInstanceRequested = false
            if editor == nil { editor = Draft() }
        }
        .onReceive(NotificationCenter.default.publisher(for: .replayDockTour)) { _ in tour(0) }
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

    private func destination(_ key: String, _ title: String, _ symbol: String, count: Int = 0) -> some View {
        DockRow(label: title, icon: symbol, expanded: expanded, selected: shown.selection == key, badge: count) {
            workspace.selection = key
        }
        #if LAYOUT_TEST
        .background(SidebarProbe(key: key).allowsHitTesting(false))
        #endif
        .accessibilityIdentifier("workspace.\(key)")
    }

    private var sidebar: some View {
        let workspace = shown
        return VStack(spacing: 0) {
            HStack(spacing: 10) {
                DockLogo()
                if expanded {
                    Text("CodexDock").font(.system(size: 19, weight: .bold)).foregroundStyle(DockInk.ink)
                    Spacer(minLength: 0)
                }
            }.frame(height: 30).padding(.horizontal, 8).padding(.top, 54).padding(.bottom, 18)
            ScrollViewReader { reader in
            ScrollView {
                VStack(spacing: 0) {
                    if expanded {
                        Text("工作台").frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.leading, 12).frame(height: 30)
                    } else {
                        Divider().padding(.horizontal, 10).frame(height: 30)
                    }
                    VStack(spacing: 4) {
                        destination("overview", "实例总览", "square.grid.2x2").id("overview-row")
                        destination("library", "账号库", "person.2")
                        destination(
                            "activities", "任务记录", "clock.arrow.circlepath",
                            count: workspace.tutorial && !workspace.active.isEmpty ? 2 : workspace.jobs.count + workspace.batch.count
                        ).spotlight(4)
                        destination("sessions", "会话总览", "bubble.left")
                        destination("recovery", "会话恢复", "arrow.counterclockwise.circle")
                        destination("usage", "用量统计", "chart.bar")
                        destination("routes", "代理管理", "network")
                    }
                    Divider().padding(.horizontal, 8).padding(.top, 20).padding(.bottom, 9)
                    VStack(spacing: 0) {
                        HStack {
                            if expanded { Text("我的实例"); Spacer(minLength: 0) }
                            Button {
                                editor = Draft()
                            } label: {
                                Image(systemName: "plus").frame(width: 22, height: 28).contentShape(Rectangle())
                            }.buttonStyle(DockPlain()).keyboardShortcut("n").disabled(workspace.busy).help("新建实例")
                        }.frame(height: 36).padding(.horizontal, 12)
                        if workspace.active.isEmpty && expanded {
                            Button("＋ 新建实例") { editor = Draft() }.buttonStyle(DockPlain())
                                .foregroundStyle(DockInk.blue).frame(maxWidth: .infinity, alignment: .leading).padding(12)
                        }
                    }.spotlight(1).id("instance-create")

                    ForEach(Array(workspace.active.enumerated()), id: \.element.id) { index, item in
                        DockRow(
                            label: item.name, icon: "", expanded: expanded,
                            selected: workspace.selection == item.id, number: index + 1, running: item.pid != nil
                        ) {
                            workspace.selection = item.id
                        }.padding(.vertical, 1)
                            #if LAYOUT_TEST
                                .background(SidebarProbe(key: item.id).allowsHitTesting(false))
                            #endif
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
            .scrollIndicators(.hidden)
            .onChange(of: step) { _, page in
                if page == 1 { reader.scrollTo("instance-create", anchor: .bottom) }
                if page == 0 || page == 2 || page == 4 { reader.scrollTo("overview-row", anchor: .top) }
            }
            }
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
            destination("settings", updates.tag == nil ? "设置" : "有新版本", "slider.horizontal.3")
                .overlay(alignment: .trailing) {
                    if expanded { Text("⌘ ,").padding(.trailing, 16).allowsHitTesting(false) }
                }
                .padding(.bottom, 12)
            Divider().padding(.horizontal, 8)
            HStack(spacing: 9) {
                Button {
                    workspace.run()
                } label: {
                    Image(systemName: "checkmark.shield").font(.system(size: 15))
                }
                .buttonStyle(.plain).keyboardShortcut("r").disabled(workspace.busy).foregroundStyle(DockInk.green).help(
                    "刷新本机数据")
                if expanded { Text("本机存储"); Spacer(minLength: 0); Text("v" + Updates.version) }
            }.padding(.horizontal, 14).frame(height: 60)
        }.padding(.horizontal, expanded ? 12 : 22).font(.system(size: 12, weight: .medium)).foregroundStyle(
            DockInk.muted)
    }

    @ViewBuilder private var detail: some View {
            let workspace = shown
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
                InstanceOverview(workspace: workspace, create: { editor = Draft() }, edit: { editor = $0 },touring:step != nil)
            } else if workspace.selection == "usage" {
                UsagePage(workspace: workspace)
            } else if workspace.selection == "settings" {
                ClientSettings(workspace: workspace, embedded: true)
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
    @State private var profile: Instance?
    @State private var dialog: Panel?
    @State private var refreshed: Account?
    @State private var mode = "关闭"
    @State private var headingWidth: CGFloat = 0
    private enum Panel: String, Identifiable {
        case client = "客户端", folder = "工作目录", account = "授权与额度详情", usage = "用量统计", rule = "实例恢复规则"
        case located = "已定位窗口", terminal = "已请求启动 CLI", quota = "额度已刷新"
        var id: String { rawValue }
    }
    private var account: Account? { workspace.quotaInfo(item) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            heading
            DockTabs(names: ["账号与额度", "最近会话", "会话恢复", "网络代理"], index: $workspace.detailTab).spotlight(3)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(alignment: .bottom) { DockInk.line.frame(height: 1) }.padding(.top, 21)
            Group {
                switch workspace.detailTab {
                case 1: SessionView(workspace: workspace, item: item, local: true)
                case 2: RecoveryBoard(workspace: workspace, items: [item], item: item, scoped: true)
                case 3: RoutesView(workspace: workspace, unit: item) { _ in edit() }
                default: accountPage
                }
            }.padding(.top, 21)
        }.pageInset().disabled(workspace.busy)
            .sheet(isPresented: $picking) { BindingSheet(workspace: workspace, unit: item) }
            .sheet(item: $profile) { bound in
                if let current = workspace.current, current.id == item.id,
                    let linked = workspace.related(current), linked.id == bound.id
                {
                    AccountEditor(draft: Draft(linked), workspace: workspace, unit: current)
                } else {
                    Text("账号绑定已更改，请重新打开资料。").padding(30)
                }
            }
            .sheet(item: $dialog) { panel in
                switch panel {
                case .usage:
                    InstanceUsagePanel(workspace: workspace, item: item)
                case .rule:
                    RecoverySettings(workspace: workspace, item: item, selected: [])
                case .folder, .client:
                    InstanceOptionsPanel(workspace: workspace, item: item, folders: panel == .folder)
                case .located, .terminal:
                    InstanceActionReceipt(item: item, email: account?.email ?? workspace.related(item)?.email ?? "未绑定账号",
                                          located: panel == .located)
                case .quota:
                    if let refreshed { InstanceQuotaReceipt(item: item, account: refreshed) }
                case .account:
                    InstancePanel(title: panel.rawValue + "  ·  " + item.name, width: 680, height: 530) {
                        ScrollView { AccountView(workspace: workspace, item: item).padding(.vertical, 16) }
                    }
                }
            }
            .task(id:workspace.recoveryRevision) {
                if workspace.tutorial { mode = "多会话恢复"; return }
                do {
                    let scope = RecoveryPlan.scope(item.id)
                    mode = RecoveryPlan.enabled(scope) ? try RecoveryPlan.load(scope)?.options.mode.rawValue ?? "关闭" : "关闭"
                }
                catch { mode = "待核对" }
            }
    }

    private var heading: some View {
        let operation = workspace.desktopProgress[item.id]
        return HStack(spacing: 10) {
            Text(item.name).font(.system(size: 26, weight: .bold)).lineLimit(1).truncationMode(.middle).help(item.name)
                .frame(height: 35)
                #if LAYOUT_TEST
                .background(LayoutProbe(name:"instance-title"))
                #endif
            if let operation {
                HStack { ProgressView().controlSize(.small); Text(operation.rawValue).lineLimit(1) }
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name:"desktop-progress"))
                    #endif
            } else {
                Text(workspace.desktopStatus(item)).lineLimit(1).foregroundStyle(DockInk.muted).help(
                    workspace.desktopHint(item))
            }
            Spacer(minLength: 0)
            if headingWidth >= 625 {
                controls.labelStyle(.titleAndIcon).fixedSize()
            } else {
                controls.labelStyle(.iconOnly).fixedSize()
            }
        }.onGeometryChange(for: CGFloat.self) { $0.size.width } action: { headingWidth = $0 }
    }

    private func showResult(_ panel: Panel) {
        guard workspace.current?.id == item.id, workspace.current?.accountId == item.accountId,
              dialog == nil, profile == nil, !picking else { return }
        dialog = panel
    }

    private var controls: some View {
        HStack(spacing: 10) {
            Button("启动 CLI", systemImage: "terminal") {
                workspace.run(["terminal", item.id]) { error in
                    if let error { workspace.error = error } else { showResult(.terminal) }
                }
            }
                .buttonStyle(DockButton(width: headingWidth >= 625 ? 103 : 39)).disabled(state.cli == nil).help("启动 CLI")
            Button(item.accountId == nil ? "选择账号" : "切换账号", systemImage: "arrow.left.arrow.right") { picking = true }
                .buttonStyle(DockButton(width: headingWidth >= 625 ? 119 : 39)).disabled(!workspace.readyForSwitch(item)).help("切换账号")
            Button(item.pid == nil ? "启动实例" : "定位窗口", systemImage: item.pid == nil ? "play" : "viewfinder") {
                if item.pid == nil { workspace.openInstance(item) }
                else { workspace.openDesktop(item) { showResult(.located) } }
            }
                .buttonStyle(DockButton(kind: .main, width: headingWidth >= 625 ? 116 : 39)).disabled(
                    !workspace.canOpenInstance(item)
                )
                .help(item.pid == nil ? "启动实例" : "定位窗口")
            DesktopControls(workspace: workspace, item: item, edit: edit).frame(width: 39, height: 35).dockPanel(8)
                #if LAYOUT_TEST
                .background(LayoutProbe(name: "instance-actions"))
                #endif
        }
    }

    private var accountPage: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(spacing: 20) {
                    VStack(spacing: 0) {
                        identity.frame(height: 72)
                        Divider()
                        balances
                    }.padding(.horizontal, 24).dockPanel()
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 20) {
                            chart.frame(minWidth: 370); information.frame(width: 364)
                        }
                        VStack(spacing: 20) {
                            chart; information
                        }
                    }
                }
            }
            RefreshFooter(workspace:workspace,item:item).padding(.top,10)
        }
    }

    private var identity: some View {
        let linked = workspace.related(item)
        let mail = account?.email ?? linked?.email ?? "未绑定账号"
        let status = workspace.quotaStatus(item)
        return HStack(spacing: 12) {
            Button {
                dialog = .account
            } label: {
                HStack {
                    Image(systemName: "person.crop.circle").font(.title2).foregroundStyle(DockInk.blue)
                    Text(mail).font(.system(size: 16, weight: .semibold)).lineLimit(1).truncationMode(.middle)
                }
            }.buttonStyle(.plain).help("授权与额度详情")
            if let plan = account?.plan {
                Text(plan.lowercased() == "plus" ? "Plus" : plan).foregroundStyle(DockInk.blue).padding(.vertical, 4).padding(.horizontal, 8).background(
                    DockInk.tint, in: RoundedRectangle(cornerRadius: 6))
            }
            Text(status.isEmpty ? "✓ 已验证" : status).foregroundStyle(status.isEmpty ? DockInk.green : DockInk.muted)
                .lineLimit(1)
            Spacer(minLength: 0)
            Button("账号资料", systemImage: "pencil") {
                if let linked, linked.isAccount == true { profile = linked } else { dialog = .account }
            }.buttonStyle(DockButton())
            Button("刷新额度", systemImage: "arrow.clockwise") {
                workspace.enqueue([item]) { info in
                    refreshed = info
                    showResult(.quota)
                }
            }
                .buttonStyle(DockButton()).disabled(!item.hasLogin || workspace.occupied(item) || state.cli == nil)
        }.lineLimit(1)
    }

    private var balances: some View {
        let q = account?.limits
        let trial = account?.skydive?.trial
        return HStack(spacing: 18) {
            metric("5 小时剩余", q?.short, q?.shortReset, DockInk.palette[0])
            Divider()
            metric("本周剩余", q?.week, q?.weekReset, DockInk.palette[1])
            Divider()
            metric("Skydive 剩余", trial?.remaining, trial?.resetAt, DockInk.fill, trial)
                #if LAYOUT_TEST
                    .background(SidebarProbe(key: "account-skydive"))
                #endif
        }.frame(height: 152).padding(.vertical, 26)
    }

    private func metric(
        _ title: String, _ value: Double?, _ reset: Double?, _ color: Color, _ trial: SkydiveQuota.Trial? = nil
    ) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title).font(.system(size: 14, weight: .semibold))
            HStack(alignment: .lastTextBaseline) {
                Text(trial?.percentage ?? percent(value)).font(.system(size: 28, weight: .bold)).foregroundStyle(
                    DockInk.ink)
                if let trial { Text(trial.estimate) }
            }
            MeterLine(value: value, tone: color)
            Spacer(minLength: 0)
            Text(resetCaption(reset))
            Text(
                trial != nil
                    ? "试用余额单独计算"
                    : (reset.map { Date(timeIntervalSince1970: $0).formatted(date: .abbreviated, time: .shortened) }
                        ?? "—")
            ).font(.system(size: 12))
        }.lineLimit(1).minimumScaleFactor(0.72).foregroundStyle(DockInk.muted).frame(
            maxWidth: .infinity, alignment: .leading)
    }

    private var chart: some View {
        VStack(spacing: 30) {
            HStack {
                Text("近 7 天用量").font(.system(size: 16, weight: .bold))
                Spacer()
                Button("用量统计  〉") { dialog = .usage }.buttonStyle(.link)
            }
            WeekBars(values: SharedCore.week(account?.daily))
        }.padding(23).frame(height: 246).dockPanel()
    }

    private var information: some View {
        VStack(spacing: 0) {
            HStack {
                Text("实例信息").font(.system(size: 16, weight: .bold))
                Spacer()
                Button("编辑", systemImage: "pencil", action: edit).buttonStyle(.link)
            }.padding(.bottom, 13)
            entry("客户端", item.prefersTerminal ? "Codex CLI" : (state.desktop == nil ? "未检测到" : "Codex 桌面版")) { dialog = .client }
            Divider()
            entry("工作目录", URL(fileURLWithPath: item.workdir).lastPathComponent) { dialog = .folder }
            Divider()
            entry("代理", item.options.proxy.isEmpty ? "默认网络" : item.options.route) { workspace.detailTab = 3 }
            Divider()
            entry("自动恢复", mode) { dialog = .rule }
        }.padding(.horizontal, 22).frame(height: 246).dockPanel()
    }
    private func entry(_ name: String, _ value: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack {
                Text(name).foregroundStyle(DockInk.muted)
                Spacer()
                Text(value).lineLimit(1).truncationMode(.middle).help(value)
                Image(systemName: "chevron.right").font(.caption).foregroundStyle(DockInk.muted)
            }.frame(height: 42).contentShape(Rectangle())
        }.buttonStyle(.plain)
    }

}

struct InstancePaths: View {
    let state: Snapshot
    let item: Instance
    let folders: Bool
    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
                if folders {
                GroupBox {
                    VStack(spacing: 12) {
                        PathRow(title: "项目目录", path: item.workdir)
                        Divider()
                        PathRow(title: "实例目录", path: item.home)
                    }.padding(10)
                } label: { Label("本机目录", systemImage: "folder") }
                } else {
                GroupBox {
                    VStack(spacing: 12) {
                        PathRow(title: "桌面版", path: state.desktop, error: state.desktopError)
                        Divider()
                        PathRow(title: "Codex CLI", path: state.cli, error: state.cliError)
                    }.padding(10)
                } label: { Label("客户端", systemImage: "app.dashed") }
                }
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

struct PathRow: View {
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

    @State private var advanced = false
    @State private var terminal = false
    @State private var startAfter = true
    @State private var candidate: Instance?
    @State private var binding: Instance?
    private var adding: Bool { draft.original == nil }
    private var scoped: Bool { !adding && workspace.selection == draft.original }
    private var unit: Instance? { existing.first { $0.id == draft.original } }
    private var submit: String { adding ? (startAfter ? "创建并启动" : "创建实例") : "保存设置" }
    private var invalid: Bool {
        name.isEmpty || name.unicodeScalars.count > 64 || duplicate || draft.options.group.unicodeScalars.count > 48 ||
        draft.options.note.unicodeScalars.count > 500 || !tagText.isEmpty || missingRoute ||
        (adding && startAfter && (terminal ? workspace.state?.cli == nil : workspace.state?.desktop == nil))
    }

    var body: some View {
        DockEditor(title: adding ? "新建实例" : (scoped ? "编辑实例  ·  \(unit?.name ?? name)" : "编辑实例"),
                   submit: submit, disabled: invalid, message: duplicate ? "此名称已被使用" : problem, scoped: scoped,
                   notice: scoped ? "项目和会话保留在本实例的目录中。代理设置在下次启动时生效。" : "项目和会话保存在独立的实例目录。",
                   save: save) {
            DockField("实例名称") { TextField("实例名称", text: $draft.name).dockInput() }
            DockField(scoped ? "客户端" : "启动方式") {
                DockMenuField(title: terminal ? "Codex CLI" : (scoped ? "Codex 桌面版" : "桌面版"),
                              width: scoped ? 434 : 420, forward: scoped) {
                    Button("桌面版") { terminal = false }
                    Button("Codex CLI") { terminal = true }
                }
            }
            DockField(scoped ? "工作目录" : "项目目录") {
                Button(action: folder) {
                    HStack {
                        Text(draft.project.map { URL(fileURLWithPath: $0).lastPathComponent } ?? "使用独立工作目录")
                            .lineLimit(1).truncationMode(.middle)
                        Spacer()
                        Image(systemName: "folder").foregroundStyle(DockInk.muted)
                    }.dockInput().contentShape(Rectangle())
                }.buttonStyle(.plain).help(draft.project ?? "选择项目目录")
                .contextMenu {
                    Button("选择项目…", action: folder)
                    Button("还原默认") { draft.project = nil }.disabled(draft.project == nil)
                }
            }
            DockField("绑定账号") { account }
            DockField("实例代理") {
                DockRouteField(inherit: "默认网络", address: $draft.options.proxy, custom: $clientProxy)
            }
            HStack {
                if adding {
                    EditorCheck(title: terminal ? "创建后启动 CLI" : "创建后启动桌面版", checked: $startAfter)
                } else { EditorCheck(title: "在侧栏置顶该实例", checked: $draft.options.favorite) }
                Spacer()
                Button { advanced = true } label: {
                    Image(systemName: "ellipsis").frame(width: 28, height: 28).contentShape(Rectangle())
                }.buttonStyle(.plain).foregroundStyle(DockInk.muted)
                    .help("分组、标签、备注和后台代理").accessibilityLabel("更多实例选项")
                    .popover(isPresented: $advanced) { extraOptions }
            }
        } extra: {
            if !scoped {
                Button("账号库") { dismiss(); workspace.selection = "library" }
                    .buttonStyle(.plain).foregroundStyle(DockInk.blue).padding(.trailing, 24)
            }
        }.disabled(workspace.busy).interactiveDismissDisabled(workspace.busy)
            .onAppear {
                terminal = unit?.prefersTerminal == true
                if adding && workspace.state?.desktop == nil { startAfter = false }
            }
            .sheet(item: $binding, onDismiss: { dismiss() }) { saved in
                BindingSheet(workspace: workspace, unit: saved, initialAccount: candidate?.id,
                             initialStart: adding && startAfter && !terminal, startTerminal: adding && startAfter && terminal)
            }
    }

    private var account: some View {
        let linked = unit.flatMap { workspace.related($0) }
        let visible = candidate ?? linked
        return DockMenuField(title: visible?.email ?? visible?.name ?? "未绑定", width: scoped ? 434 : 420, forward: scoped) {
            Button(linked?.email ?? linked?.name ?? "未绑定") { candidate = nil }
            Divider()
            ForEach(workspace.pool) { row in
                Button(row.email ?? row.name) { candidate = row }
                    .disabled(SharedCore.bindingIssue(row, busy: workspace.occupied(row)) != nil)
            }
        }.help("更改账号需在保存后核对并确认。")
    }

    private var extraOptions: some View {
        VStack(alignment: .leading, spacing: 12) {
            if adding { Toggle("在侧栏置顶该实例", isOn: $draft.options.favorite) }
            TextField("分组（可选）", text: $draft.options.group)
            TextField("备注（可选）", text: $draft.options.note, axis: .vertical).lineLimit(2...4)
            Toggle("标记降智", isOn: $draft.options.flagged)
            TagEditor(tags: $draft.options.tags, text: $tagText)
            RouteEditor(title: "后台任务", inherit: "跟随客户端", address: $draft.options.taskProxy, custom: $backgroundProxy)
            Text("客户端代理在下次启动时生效。后台代理用于额度、授权和账号任务，浏览器使用自身的网络设置。")
                .foregroundStyle(DockInk.muted).fixedSize(horizontal: false, vertical: true)
        }.textFieldStyle(.roundedBorder).padding(18).frame(width: 448)
    }

    private func folder() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK { draft.project = panel.url?.path }
    }

    private func save() {
        draft.name = name
        draft.options.proxy = draft.options.proxy.trimmingCharacters(in: .whitespacesAndNewlines)
        draft.options.taskProxy = draft.options.taskProxy.trimmingCharacters(in: .whitespacesAndNewlines)
        let oldIDs = Set(existing.map(\.id))
        workspace.configure(draft) { message in
            if let message { problem = message; return }
            guard let saved = adding ? workspace.current : unit,
                  !adding || (!oldIDs.contains(saved.id) && saved.name == name) else {
                problem = "实例已保存，请重新打开实例核对启动设置。"
                return
            }
            UserDefaults.standard.set(terminal, forKey: "terminalLaunch." + saved.id)
            if candidate != nil {
                // Always keep the existing identity checks and restart confirmation.
                binding = saved
            } else {
                dismiss()
                if adding && startAfter { Task { @MainActor in workspace.openInstance(saved) } }
            }
        }
    }
}
