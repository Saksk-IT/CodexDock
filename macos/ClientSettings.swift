import SwiftUI
import UniformTypeIdentifiers
import UserNotifications

struct SettingsPanel<Accessory: View, Content: View>: View {
    let title: String
    @ViewBuilder let accessory: () -> Accessory
    @ViewBuilder let content: () -> Content

    init(_ title: String, @ViewBuilder accessory: @escaping () -> Accessory = { EmptyView() },
         @ViewBuilder content: @escaping () -> Content) {
        self.title = title
        self.accessory = accessory
        self.content = content
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(title).font(.system(size: 16, weight: .bold))
                Spacer()
                accessory()
            }.frame(height: 55)
            content()
        }.padding(.horizontal, 22).padding(.bottom, 4).dockPanel()
            #if LAYOUT_TEST
            .background(LayoutProbe(name: "settings-panel-" + title))
            #endif
    }
}

struct SettingsLine<Content: View>: View {
    let name: String
    let detail: String
    @ViewBuilder let content: () -> Content
    init(_ name: String, _ detail: String, @ViewBuilder content: @escaping () -> Content) {
        self.name = name
        self.detail = detail
        self.content = content
    }
    var body: some View {
        DockInk.line.frame(height: 1)
        HStack(spacing: 16) {
            VStack(alignment: .leading, spacing: 5) {
                Text(name).font(.system(size: 14, weight: .semibold))
                Text(detail).font(.system(size: 12)).foregroundStyle(DockInk.muted).fixedSize(horizontal: false, vertical: true)
            }.padding(.vertical, 8)
            Spacer(minLength: 0)
            content().fixedSize(horizontal: true, vertical: false)
        }.frame(minHeight: 63)
    }
}

struct SettingsSwitch: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            Capsule().fill(configuration.isOn ? DockInk.fill : DockInk.muted.opacity(0.35))
                .frame(width: 36, height: 20)
                .overlay(alignment: configuration.isOn ? .trailing : .leading) {
                    Circle().fill(.white).frame(width: 16, height: 16).padding(2)
                }
        }.buttonStyle(.plain)
            .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label } }
    }
}

// Stage changes across tabs. Only write changed keys, since a second settings
// window or a menu command can have changed unrelated preferences meanwhile.
private struct PreferencesDraft: Equatable {
    var desktop = UserDefaults.standard.string(forKey: "CODEXDOCK_DESKTOP") ?? ""
    var cli = UserDefaults.standard.string(forKey: "CODEXDOCK_CLI") ?? ""
    var keepRunning = UserDefaults.standard.object(forKey: "keepRunning") as? Bool ?? true
    var showMenuBar = UserDefaults.standard.object(forKey: "showMenuBar") as? Bool ?? true
    var live = UserDefaults.standard.integer(forKey: "liveSeconds")
    var pool = UserDefaults.standard.integer(forKey: "poolSeconds")
    var retry = UserDefaults.standard.bool(forKey: "retryQuota")
    var verify = UserDefaults.standard.bool(forKey: "verifyImported")
    var quota = UserDefaults.standard.object(forKey: "menuQuota") as? Bool ?? true
    var menuAll = UserDefaults.standard.object(forKey: "menuAllInstances") as? Bool ?? true
    var menuWeek = UserDefaults.standard.object(forKey: "menuWeek") as? Bool ?? true
    var sessions = UserDefaults.standard.bool(forKey: "menuSessions")
    var threshold = UserDefaults.standard.integer(forKey: "lowQuotaThreshold")
    var force = UserDefaults.standard.bool(forKey: "offerForceQuit")
    var autoCheck = UserDefaults.standard.bool(forKey: "autoCheck")
    var autoInstall = UserDefaults.standard.bool(forKey: "autoInstallMac")

    func commit(from old: Self) {
        func write<T: Equatable>(_ key: String, _ path: KeyPath<Self, T>) {
            if self[keyPath: path] != old[keyPath: path] { UserDefaults.standard.set(self[keyPath: path], forKey: key) }
        }
        write("CODEXDOCK_DESKTOP", \.desktop)
        write("CODEXDOCK_CLI", \.cli)
        write("keepRunning", \.keepRunning)
        write("showMenuBar", \.showMenuBar)
        write("liveSeconds", \.live)
        write("poolSeconds", \.pool)
        write("retryQuota", \.retry)
        write("verifyImported", \.verify)
        write("menuQuota", \.quota)
        write("menuAllInstances", \.menuAll)
        write("menuWeek", \.menuWeek)
        write("menuSessions", \.sessions)
        write("lowQuotaThreshold", \.threshold)
        write("offerForceQuit", \.force)
        write("autoCheck", \.autoCheck)
        write("autoInstallMac", \.autoInstall)
    }
}

struct ClientSettings: View {
    @ObservedObject var workspace: Workspace
    var embedded = false
    @State private var tab = 0
    @State private var original = PreferencesDraft()
    @State private var draft = PreferencesDraft()
    @State private var saved = false
    @State private var denied = false
    @State private var permissions = false
    @State private var showMenu = false
    @State private var advanced = false
    @State private var rule = false
    @State private var confirmClear = false
    @State private var confirmHistory = false
    @State private var confirmRetention = false
    @State private var clearError = false
    @State private var migration: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("设置").font(.system(size: 26, weight: .bold)).frame(height: 35)
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "settings-title"))
                    #endif
                Spacer()
                if original != draft {
                    Button("撤销更改") { draft = original }.buttonStyle(.plain).foregroundStyle(DockInk.muted)
                }
                Button(saved && original == draft ? "已保存" : "保存设置", action: save)
                    .buttonStyle(DockButton(kind: .main, width: 109)).disabled(workspace.busy)
            }
            DockTabs(names: ["常规", "额度与提醒", "记录与隐私", "关于与更新"], index: $tab)
                #if LAYOUT_TEST
                .background(SidebarProbe(key: "settings-tabs"))
                #endif
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(alignment: .bottom) { DockInk.line.frame(height: 1) }
                .padding(.top, 20).padding(.bottom, 24)
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    switch tab {
                    case 1: refreshSettings
                    case 2: privacy
                    case 3: UpdateSettings(workspace: workspace, autoCheck: $draft.autoCheck, autoInstall: $draft.autoInstall)
                    default: preferences
                    }
                }.toggleStyle(SettingsSwitch()).padding(.bottom, 2)
            }.id(tab)
            HStack {
                Label(original != draft ? "更改尚未保存，离开设置页将放弃更改。" : "更改仅适用于这台电脑。", systemImage: "info.circle")
                    .foregroundStyle(DockInk.muted)
                Spacer()
                Button("新手教程", systemImage: "questionmark.circle") {
                    NotificationCenter.default.post(name: .replayDockTour, object: nil)
                }.buttonStyle(.plain).foregroundStyle(DockInk.blue)
            }.font(.system(size: 12)).frame(height: 37).padding(.top, 5)
        }.padding(.horizontal, embedded ? 32 : 20).padding(.top, 13).padding(.bottom, 18)
            .frame(width: embedded ? nil : 600, height: embedded ? nil : 570, alignment: .topLeading).dockControls()
            .onChange(of: draft) { saved = false }
            .sheet(isPresented: $permissions) { AccessGuide() }
            .sheet(isPresented: $rule) {
                if let target = workspace.active.first { RecoverySettings(workspace: workspace, item: target, selected: [], global: true) }
            }
            .sheet(isPresented: $advanced) { localOptions }
            .confirmationDialog("清空任务记录和本机存档？", isPresented: $confirmHistory, titleVisibility: .visible) {
                Button("清空记录", role: .destructive) { workspace.clearHistory() }
            }
            .confirmationDialog(workspace.rememberReplies ? "关闭保存并删除已存档的回复？" : "在本机保存任务回复？",
                                isPresented: $confirmRetention, titleVisibility: .visible) {
                Button(workspace.rememberReplies ? "关闭并删除" : "允许保存", role: workspace.rememberReplies ? .destructive : nil) {
                    workspace.setHistory(!workspace.rememberReplies)
                }
            } message: {
                Text("此操作立即生效。任务回复可能包含敏感信息，存档以明文保存在这台 Mac 上。")
            }
    }

    private func save() {
        let old = original
        draft.commit(from: old)
        original = draft
        saved = true
        if old.threshold != draft.threshold {
            denied = false
            if draft.threshold > 0 {
                Task {
                    let allowed = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert])
                    denied = allowed != true
                }
            }
        }
        if old.desktop != draft.desktop || old.cli != draft.cli { workspace.run() }
        if old.live != draft.live || old.pool != draft.pool || old.retry != draft.retry { workspace.refreshIfDue() }
        if old.sessions != draft.sessions || old.showMenuBar != draft.showMenuBar { workspace.refreshMenuSessions(force: true) }
        if draft.autoCheck && (!old.autoCheck || (draft.autoInstall && !old.autoInstall)) { Updates.shared.check() }
    }

    @ViewBuilder private var preferences: some View {
        SettingsPanel("客户端") {
            SettingsLine("桌面应用", "自动查找 ChatGPT.app 或 Codex.app。") { picker($draft.desktop, bundle: true) }
            SettingsLine("命令行工具", "用于账号验证、额度查询和终端会话。") { picker($draft.cli, bundle: false) }
            SettingsLine("关闭窗口后在后台运行", "从菜单栏或程序坞重新打开工作台。") {
                Toggle("关闭窗口后在后台运行", isOn: $draft.keepRunning).labelsHidden()
                    .help("关闭此选项后，若没有任务正在执行，关闭最后一个窗口会退出 CodexDock。")
            }
        }.disabled(workspace.busy)
        SettingsPanel("菜单栏与权限", accessory: {
            Button("查看菜单栏", systemImage: "menubar.rectangle") { showMenu.toggle() }
                .buttonStyle(.plain).foregroundStyle(DockInk.blue).font(.system(size: 12))
                .popover(isPresented: $showMenu, arrowEdge: .top) { DockMenu(workspace: workspace) }
        }) {
            SettingsLine("显示实例额度", "菜单栏最多并排显示 3 个实例，点开可查看全部。") {
                Toggle("显示实例额度", isOn: $draft.quota).labelsHidden().disabled(!draft.showMenuBar)
            }
            SettingsLine("显示进行中和待处理的会话", "只显示数量，审批和输入请回到原窗口。") {
                Toggle("显示会话数", isOn: $draft.sessions).labelsHidden().disabled(!draft.showMenuBar)
                    .help("每分钟用 CLI 读取运行中实例的最近 50 条会话。")
            }
            SettingsLine("本机权限", "检查窗口定位、系统通知与文件访问等 6 项权限。") {
                Button("权限引导") { permissions = true }.buttonStyle(DockButton(width: 123))
            }
        }
    }

    private func picker(_ path: Binding<String>, bundle: Bool) -> some View {
        DockMenuField(title: path.wrappedValue.isEmpty ? "自动检测" : URL(fileURLWithPath: path.wrappedValue).lastPathComponent, width: 159) {
            Button("自动检测") { path.wrappedValue = "" }
            Button("选择可信程序…") {
                let panel = NSOpenPanel()
                panel.canChooseFiles = true
                panel.canChooseDirectories = false
                panel.treatsFilePackagesAsDirectories = !bundle
                panel.showsHiddenFiles = !bundle
                if bundle { panel.allowedContentTypes = [.applicationBundle] }
                if panel.runModal() == .OK, let url = panel.url { path.wrappedValue = url.path }
            }
            if !path.wrappedValue.isEmpty { Text(path.wrappedValue) }
            if bundle {
                Divider()
                Button("客户端版本与更多选项…") { advanced = true }
            }
        }
    }

    @ViewBuilder private var refreshSettings: some View {
        SettingsPanel("后台刷新") {
            SettingsLine("运行中实例", "运行中的实例优先查询额度。") { interval($draft.live) }
            SettingsLine("其他已授权账号", "包括备用和停止运行的账号。") { interval($draft.pool) }
            SettingsLine("导入后自动验证", "仅核对含登录资料的账号。") {
                Toggle("导入后自动验证", isOn: $draft.verify).labelsHidden()
            }
            SettingsLine("临时失败时重试", "依次等待 1、5、15、30 分钟，登录失效时需要重新授权。") {
                Toggle("临时失败时重试", isOn: $draft.retry).labelsHidden()
            }
        }
        SettingsPanel("通知") {
            SettingsLine("低额度提醒", denied ? "系统通知不可用，仅在工作台内提醒。" : "任一常规额度达到阈值时提醒。Skydive 余额单独显示。") {
                DockMenuField(title: draft.threshold == 0 ? "关闭" : "剩余 \(draft.threshold)%", width: 159) {
                    Picker("低额度提醒", selection: $draft.threshold) {
                        Text("关闭").tag(0)
                        ForEach([5, 10, 20], id: \.self) { value in Text("剩余 \(value)%").tag(value) }
                    }.pickerStyle(.inline)
                }
            }
            SettingsLine("自动恢复", workspace.active.isEmpty ? "请先创建一个实例。" : "配置额度不足时的动作。新安装默认关闭。") {
                Button("恢复规则") { rule = true }.buttonStyle(DockButton(width: 123)).disabled(workspace.active.isEmpty)
            }
        }
    }

    private func interval(_ seconds: Binding<Int>) -> some View {
        let value = seconds.wrappedValue
        let subtitle = value == 30 ? "每 30 秒" : "每 \(value / 60) 分钟"
        return DockMenuField(title: value == 0 ? "手动" : subtitle, width: 159) {
            Picker("刷新间隔", selection: seconds) {
                Text("手动").tag(0)
                Text("每 30 秒").tag(30)
                ForEach([1, 2, 5, 15, 30, 60], id: \.self) { minutes in Text("每 \(minutes) 分钟").tag(minutes * 60) }
            }.pickerStyle(.inline)
        }.help("手动将停止对应组的定时刷新与重试。刷新不会发送模型消息。")
    }

    @ViewBuilder private var privacy: some View {
        SettingsPanel("任务记录") {
            SettingsLine("在本机保留账号任务回复", "仅保存任务信息与回复，桌面及终端对话在会话总览中查看。") {
                Toggle("在本机保留账号任务回复", isOn: Binding(get: { workspace.rememberReplies }, set: { _ in confirmRetention = true }))
                    .labelsHidden()
            }
            SettingsLine("保存范围", "最多 100 条、4 MB。关闭后会删除本机回复存档。") {
                Button("查看记录") { workspace.selection = "activities" }.buttonStyle(DockButton(width: 123))
            }
            SettingsLine("清空记录", "清空前再次确认范围。") {
                Button("清空记录", role: .destructive) { confirmHistory = true }.buttonStyle(DockButton(width: 123))
                    .disabled(workspace.activities.isEmpty)
            }
        }
        SettingsPanel("隐私与诊断") {
            SettingsLine("导出诊断", "排除账号、凭据、路径和会话原文。") {
                Button("导出诊断", action: workspace.exportDiagnostics).buttonStyle(DockButton(width: 123))
            }
            SettingsLine("本机资料", "私密资料以明文保存在当前用户目录，请勿共享。") {
                Button("查看资料") { advanced = true }.buttonStyle(DockButton(width: 123))
            }
        }
        Label("在本机保存的任务回复可能包含敏感信息。确认设备的使用范围后再启用。", systemImage: "info.circle")
            .font(.system(size: 12)).foregroundStyle(DockInk.orange).padding(.horizontal, 18)
            .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
            .background(DockInk.orange.opacity(0.10), in: RoundedRectangle(cornerRadius: 8))
    }

    private var localOptions: some View {
        VStack(alignment: .leading, spacing: 18) {
            Text("本机资料与更多选项").font(.title2.bold())
            if let path = workspace.state?.desktop,
               let version = Bundle(path: path)?.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String {
                ClientUpdateRow(path: path, version: version).id(path + version)
            }
            Divider()
            Toggle("在菜单栏显示 CodexDock", isOn: $draft.showMenuBar)
            Toggle("在菜单栏分实例显示额度", isOn: $draft.menuAll)
            Toggle("在菜单栏显示本周剩余", isOn: $draft.menuWeek)
            Toggle("手动退出或重启超时后，询问是否强制退出", isOn: $draft.force)
            Text("强制退出可能丢失未保存的工作。自动换号始终只尝试正常退出。").foregroundStyle(DockInk.muted)
            Divider()
            Text("密码、验证器、代理和恢复设置以明文保存在本机。请勿共享应用数据目录。")
            DisclosureGroup("从旧版钥匙串迁移") {
                Text("导入会请求访问钥匙串，并在本机保存明文副本。原件保留。旧账号密码和验证器请在授权窗口的“本机资料”中按需迁移。")
                    .fixedSize(horizontal: false, vertical: true).padding(.vertical, 10)
                HStack {
                    Button("导入旧版恢复设置") { migrate(.recovery) }
                    Button("导入旧版代理设置") { migrate(.nodes) }
                }
                if let migration { Text(migration).font(.callout) }
            }
            HStack {
                Button("清除诊断日志…") { confirmClear = true }
                Spacer()
                Button("返回设置") { advanced = false }.keyboardShortcut(.cancelAction)
                Button("保存设置") { save(); advanced = false }.buttonStyle(DockButton(kind: .main)).disabled(workspace.busy)
            }
        }.padding(24).frame(width: 540)
            .confirmationDialog("清除此 Mac 上的诊断日志？", isPresented: $confirmClear, titleVisibility: .visible) {
                Button("清除日志", role: .destructive) {
                    do { try Journal.shared.clear() } catch { clearError = true }
                }
            }
            .alert("无法清除诊断日志，请检查目录权限。", isPresented: $clearError) { Button("好") {} }
    }

    private func migrate(_ item: LocalSecrets.Item) {
        do {
            try LocalSecrets.migrate(item)
            migration = "已保存到本机。日常使用无需访问钥匙串。"
            if item == .recovery { workspace.recoveryChanged(RecoveryPlan.global) }
        } catch { migration = error.localizedDescription }
    }
}
