import SwiftUI
import UniformTypeIdentifiers
import UserNotifications

struct ClientSettings: View {
    @ObservedObject var workspace: Workspace
    @AppStorage("CODEXDOCK_DESKTOP") private var desktop = ""
    @AppStorage("CODEXDOCK_CLI") private var cli = ""

    @AppStorage("showMenuBar") private var showMenuBar = true
    @AppStorage("liveSeconds") private var liveSeconds = 0
    @AppStorage("poolSeconds") private var poolSeconds = 0
    @AppStorage("retryQuota") private var retryQuota = false
    @AppStorage("verifyImported") private var verifyImported = false
    @AppStorage("menuAllInstances") private var menuAll = true
    @AppStorage("menuWeek") private var menuWeek = false
    @AppStorage("menuSessions") private var menuSessions = false
    @AppStorage("lowQuotaThreshold") private var threshold = 0
    @State private var denied = false
    @State private var permissions = false
    @State private var confirmClear = false
    @State private var clearError = false
    @State private var migration: String?
    @AppStorage("offerForceQuit") private var offerForceQuit = false

    var body: some View {
        TabView {
            preferences.tabItem { Label("常规", systemImage: "gearshape") }
            refreshSettings.tabItem { Label("额度与提醒", systemImage: "gauge.with.dots.needle.50percent") }
            UpdateSettings(workspace: workspace).tabItem { Label("关于与更新", systemImage: "info.circle") }
        }.frame(width: 550, height: 535).dockControls()
        .sheet(isPresented: $permissions) { AccessGuide() }
        .confirmationDialog("清除此 Mac 上的诊断日志？", isPresented: $confirmClear, titleVisibility: .visible) {
            Button("清除日志", role: .destructive) {
                do { try Journal.shared.clear() } catch { clearError = true }
            }
        }
        .alert("无法清除诊断日志，请检查目录权限。", isPresented: $clearError) { Button("好") {} }
    }

    private var refreshSettings: some View {
        Form {
            Section("后台刷新") {
                interval("桌面运行中", $liveSeconds)
                interval("其他已授权账号", $poolSeconds)
                Toggle("导入后自动核验已授权账号", isOn: $verifyImported)
                Toggle("临时失败时自动重试", isOn: $retryQuota)
                Text("运行中的实例优先。临时失败后依次等待 1、5、15、30 分钟再试。选择手动会停止对应组的定时刷新与重试。").foregroundStyle(.secondary)
            }
            Section("通知") {
                Picker("低额度提醒", selection: $threshold) {
                    Text("关闭").tag(0)
                    Text("剩余 5%").tag(5)
                    Text("剩余 10%").tag(10)
                    Text("剩余 20%").tag(20)
                }
                .onChange(of: threshold) {
                    denied = false
                    guard threshold > 0 else { return }
                    Task {
                        let allowed = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert])
                        denied = allowed != true
                    }
                }
                if denied { Text("系统通知不可用，仅在工作台内提醒。").foregroundStyle(.orange) }
                Text("定时刷新会依次查询已登录且未归档的账号，包含新导入的登录文件。刷新不会发送模型消息。")
                    .foregroundStyle(.secondary)
            }
        }.formStyle(.grouped)
        .onChange(of: liveSeconds) { workspace.refreshIfDue() }
        .onChange(of: poolSeconds) { workspace.refreshIfDue() }
        .onChange(of: retryQuota) { workspace.refreshIfDue() }
    }

    private func interval(_ title: String, _ seconds: Binding<Int>) -> some View {
        Picker(title, selection: seconds) {
            Text("手动").tag(0)
            Text("每 30 秒").tag(30)
            ForEach([1, 2, 5, 15, 30, 60], id: \.self) { minutes in
                Text("每 \(minutes) 分钟").tag(minutes * 60)
            }
        }
    }

    private var preferences: some View {
        Form {
            Section("常规") {
                Toggle("在菜单栏显示 5 小时剩余额度", isOn: $showMenuBar)
                Toggle("分实例显示剩余额度", isOn: $menuAll).disabled(!showMenuBar)
                if showMenuBar && menuAll {
                    Text("菜单栏最多并排显示 3 个实例。数值依次为 5 小时和可选的本周剩余，点按可查看全部。")
                        .font(.callout).foregroundStyle(.secondary)
                }
                Toggle("同时显示本周剩余", isOn: $menuWeek).disabled(!showMenuBar)
                Toggle("显示待处理和进行中的会话数", isOn: $menuSessions).disabled(!showMenuBar)
                if showMenuBar && menuSessions {
                    Text("每分钟用 CLI 读取运行中实例的最近 50 条会话。菜单栏仅显示计数，实时状态以原窗口为准。")
                        .font(.callout).foregroundStyle(.secondary)
                }
            }
            Section("桌面版") {
                picker($desktop, bundle: true)
                if let path = workspace.state?.desktop, let version = Bundle(path: path)?.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String {
                    ClientUpdateRow(path: path, version: version).id(path + version)
                }
                Text("选择含 Codex 的 ChatGPT.app 或 Codex.app。启动时会验证 OpenAI 签名。")
                    .foregroundStyle(.secondary)
            }
            Section("权限与诊断") {
                HStack {
                    Button("权限引导…") { permissions = true }
                    Spacer()
                    Button("清除诊断日志…") { confirmClear = true }
                }
                Text("密码、验证器、代理和恢复设置以明文保存在本机。请勿共享应用数据目录。")
                    .font(.callout).foregroundStyle(.secondary)
                DisclosureGroup("从旧版钥匙串迁移") {
                    Text("点击对应按钮会请求访问钥匙串，并在本机保存明文副本。原件保留。旧账号密码和验证器请在对应授权窗口的“本机资料”中按需迁移。")
                        .font(.callout).foregroundStyle(.secondary)
                    HStack {
                        Button("导入旧版恢复设置") { migrate(.recovery) }
                        Button("导入旧版代理设置") { migrate(.nodes) }
                    }
                    if let migration { Text(migration).font(.callout) }
                }
                Toggle("手动退出或重启超时后，询问是否强制退出", isOn: $offerForceQuit)
                Text("强制退出可能丢失未保存的工作。自动换号始终只尝试正常退出。")
                    .foregroundStyle(.secondary).font(.callout)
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
        .onChange(of: menuSessions) { workspace.refreshMenuSessions(force: true) }
        .onChange(of: showMenuBar) { workspace.refreshMenuSessions(force: true) }
        .disabled(workspace.busy)
    }

    private func migrate(_ item: LocalSecrets.Item) {
        do {
            try LocalSecrets.migrate(item)
            migration = "已保存到本机。日常使用无需访问钥匙串。"
            if item == .recovery { workspace.recoveryChanged(RecoveryPlan.global) }
        } catch { migration = error.localizedDescription }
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
