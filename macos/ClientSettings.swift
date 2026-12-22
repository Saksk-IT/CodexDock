import SwiftUI
import UniformTypeIdentifiers
import UserNotifications

struct ClientSettings: View {
    @ObservedObject var workspace: Workspace
    var embedded = false
    @State private var tab = 0
    @AppStorage("CODEXDOCK_DESKTOP") private var desktop = ""
    @AppStorage("CODEXDOCK_CLI") private var cli = ""

    @AppStorage("showMenuBar") private var showMenuBar = true
    @AppStorage("liveSeconds") private var liveSeconds = 0
    @AppStorage("poolSeconds") private var poolSeconds = 0
    @AppStorage("retryQuota") private var retryQuota = false
    @AppStorage("verifyImported") private var verifyImported = false
    @AppStorage("menuAllInstances") private var menuAll = true
    @AppStorage("menuWeek") private var menuWeek = true
    @AppStorage("menuSessions") private var menuSessions = false
    @AppStorage("lowQuotaThreshold") private var threshold = 0
    @State private var denied = false
    @State private var permissions = false
    @State private var confirmClear = false
    @State private var clearError = false
    @State private var migration: String?
    @AppStorage("offerForceQuit") private var offerForceQuit = false

    var body: some View {
        VStack(alignment:.leading,spacing:20) {
            if embedded {
                HStack {
                    Text("设置").font(.system(size:26,weight:.bold)).frame(height:35)
                        #if LAYOUT_TEST
                        .background(LayoutProbe(name:"settings-title"))
                        #endif
                    Spacer()
                    Button("重看新手教程") { NotificationCenter.default.post(name:.replayDockTour, object:nil) }.buttonStyle(DockButton())
                    Button("权限引导") { permissions = true }.buttonStyle(DockButton(kind:.main))
                }
            }
            DockTabs(names:["常规","额度与提醒","记录与隐私","关于与更新"],index:$tab)
                .frame(maxWidth:.infinity,alignment:.leading).background(alignment:.bottom) { DockInk.line.frame(height:1) }
            Group {
                switch tab {
                case 1: refreshSettings
                case 2: privacy
                case 3: UpdateSettings(workspace:workspace)
                default: preferences
                }
            }.scrollContentBackground(.hidden)
        }.padding(.horizontal,embedded ? 32 : 20).padding(.top,13).padding(.bottom,18)
        .frame(width:embedded ? nil : 600,height:embedded ? nil : 570,alignment:.topLeading).dockControls()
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

    private var privacy: some View {
        Form {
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
        }.formStyle(.grouped)
    }

    private func row<Content:View>(_ name:String,_ detail:String,@ViewBuilder control:()->Content)->some View {
        HStack(spacing:16) {
            VStack(alignment:.leading,spacing:5) {
                Text(name).font(.system(size:14,weight:.semibold))
                Text(detail).font(.system(size:12)).foregroundStyle(DockInk.muted).fixedSize(horizontal:false,vertical:true)
            }
            Spacer(minLength:0)
            control()
        }.frame(minHeight:61)
    }

    private var preferences: some View {
        ScrollView {
            VStack(alignment:.leading,spacing:20) {
                VStack(alignment:.leading,spacing:0) {
                    Text("客户端").font(.system(size:16,weight:.bold)).padding(.bottom,16)
                    Divider()
                    row("桌面应用","自动查找 ChatGPT.app 或 Codex.app，启动时验证签名。") {
                        picker($desktop,bundle:true).frame(maxWidth:embedded ? 265 : 215)
                    }
                    if let path = workspace.state?.desktop, let version = Bundle(path:path)?.object(forInfoDictionaryKey:"CFBundleShortVersionString") as? String {
                        ClientUpdateRow(path:path,version:version).id(path+version)
                    }
                    Divider()
                    row("命令行工具","用于账号验证、额度查询和终端会话。请仅选择可信程序。") {
                        picker($cli,bundle:false).frame(maxWidth:embedded ? 265 : 215)
                    }
                    Divider()
                    row("在菜单栏显示 CodexDock","关闭工作台后，可从菜单栏重新打开。") {
                        Toggle("在菜单栏显示",isOn:$showMenuBar).labelsHidden()
                    }
                }.padding(.horizontal,22).padding(.top,20).padding(.bottom,8).dockPanel()
                VStack(alignment:.leading,spacing:0){
                    Text("菜单栏与权限").font(.system(size:16,weight:.bold)).padding(.bottom,16)
                    Divider()
                    row("显示实例额度","最多并排显示 3 个实例，点按可查看全部。") {
                        Toggle("分实例",isOn:$menuAll).disabled(!showMenuBar)
                        Toggle("本周剩余",isOn:$menuWeek).disabled(!showMenuBar)
                    }
                    Divider()
                    row("显示运行中和待处理的会话","每分钟用 CLI 读取运行中实例的最近 50 条会话，菜单栏仅显示计数。") {
                        Toggle("显示会话数",isOn:$menuSessions).labelsHidden().disabled(!showMenuBar)
                    }
                    Divider()
                    row("本机权限","检查窗口定位、系统通知和文件访问等授权。") {
                        Button("权限引导"){permissions=true}.buttonStyle(DockButton(width:124))
                    }
                }.padding(.horizontal,22).padding(.top,20).padding(.bottom,8).dockPanel()
                Label("更改会自动保存，仅适用于这台 Mac。",systemImage:"info.circle").font(.callout).foregroundStyle(DockInk.muted)
            }.toggleStyle(.switch)
        }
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
