import AppKit
import ApplicationServices
import Carbon
import Darwin
import SwiftUI
import UserNotifications

enum AccessSetup {
    // Test builds also read the release preferences. A guide shown by a
    // different bundle or an older guide is never evidence of permission.
    static let revision = 2
    static func key(_ identifier: String) -> String { "accessGuideRevision." + identifier }
    static func needed(_ defaults: UserDefaults, id: String) -> Bool {
        defaults.integer(forKey: key(id)) < revision
    }
    static var onLaunch: Bool {
        #if LAYOUT_TEST
        return false
        #else
        return needed(.standard, id: Bundle.main.bundleIdentifier ?? "CodexDock")
        #endif
    }
    static func finish(_ defaults: UserDefaults = .standard, id: String = Bundle.main.bundleIdentifier ?? "CodexDock") {
        defaults.set(revision, forKey: key(id))
    }

    // A user-initiated check opens just the folder, without enumerating its
    // contents or creating a probe file. The OS owns any consent dialog.
    static func canOpenFolder(_ url: URL) -> Bool {
        guard url.isFileURL else { return false }
        let fd = Darwin.open(url.path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
        guard fd >= 0 else { return false }
        Darwin.close(fd)
        return true
    }
}

enum AccessPane: String, CaseIterable {
    case apps = "Privacy_AppBundles"
    case files = "Privacy_FilesAndFolders"
    case disk = "Privacy_AllFiles"
    case accessibility = "Privacy_Accessibility"
    case automation = "Privacy_Automation"
    case notifications

    var link: URL? {
        let pane = self == .notifications ? "com.apple.preference.notifications" :
            "com.apple.settings.PrivacySecurity.extension?" + rawValue
        return URL(string: "x-apple.systempreferences:" + pane)
    }
}

struct AccessGuide: View {
    @Environment(\.dismiss) private var dismiss
    var firstLaunch = false
    @State private var notification: UNAuthorizationStatus?
    @State private var trusted = false
    @State private var askedForAccessibility = false
    @State private var automation: OSStatus?
    @State private var requesting = false
    @State private var folderStatus: String?
    @State private var refreshID = UUID()
    @State private var fallback = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("本机权限").font(.title.bold())
                Spacer()
                Button("重新检查", systemImage: "arrow.clockwise") { refreshID = UUID() }
                    .disabled(requesting)
            }
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text("在系统设置中选择当前打开的版本").foregroundStyle(.secondary)
                    Text(Bundle.main.bundleURL.lastPathComponent).fontWeight(.medium)
                        .lineLimit(1).truncationMode(.middle).textSelection(.enabled)
                }
                Spacer()
                Button("在访达中显示") {
                    NSWorkspace.shared.activateFileViewerSelecting([Bundle.main.bundleURL])
                }
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    GroupBox {
                        VStack(spacing: 12) {
                            row("App 管理", icon: "app.badge", detail: "重开实例时，ChatGPT 可能更新 Codex Computer Use。若系统提示阻止修改 App，请在这里允许当前版本。") {
                                Button("打开 App 管理…") { open(.apps) }
                                    .buttonStyle(.borderedProminent)
                                    .accessibilityIdentifier("access-apps")
                            }
                            Divider()
                            row("文件与文件夹", icon: "folder", detail: folderStatus ?? "仅检查能否打开这两个目录。系统可能分别询问，不会读取文件内容。") {
                                Button("检查文稿和桌面") { checkFolders() }
                                    .accessibilityIdentifier("access-folders")
                                    .disabled(requesting)
                                Button("设置…") { open(.files) }.help("打开文件与文件夹设置")
                            }
                            Divider()
                            row("完全磁盘访问权限", icon: "internaldrive", detail: "可选。允许读取其他 App 的数据等受保护文件。仅在有需要时开启，App 管理仍需单独确认。") {
                                Button("打开磁盘设置…") { open(.disk) }
                                    .accessibilityIdentifier("access-disk")
                            }
                        }.padding(8)
                    }
                    Text("以上三项请在系统设置中核对。列表中找不到当前版本时，可用“＋”添加（如有）。")
                        .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    GroupBox {
                        VStack(spacing: 11) {
                            row("辅助功能", icon: "accessibility", detail: "允许工作台恢复最小化的窗口并切到前台。") {
                                if trusted { allowed("已允许") }
                                else if askedForAccessibility {
                                    Button("打开辅助功能…") { open(.accessibility) }
                                } else {
                                    Button("申请辅助功能…") { requestAccessibility() }
                                }
                            }
                            Divider()
                            row("自动化", icon: "macwindow", detail: "仅核对向已运行的 ChatGPT 或 Codex 请求重新显示窗口的权限。") {
                                if automation == noErr { allowed("可请求重开") }
                                else if automation == OSStatus(errAEEventWouldRequireUserConsent) {
                                    Button("申请自动化…") { requestAutomation() }
                                } else {
                                    Button("打开自动化设置…") { open(.automation) }
                                }
                            }
                            Divider()
                            row("额度通知", icon: "bell", detail: "开启低额度提醒后显示系统通知。") {
                                switch notification {
                                case .authorized, .provisional, .ephemeral: allowed("已允许")
                                case .denied: Button("打开通知设置…") { open(.notifications) }
                                default: Button("申请通知…") { requestNotifications() }
                                }
                            }
                        }.padding(8)
                    }.disabled(requesting)
                    Text("私密资料以明文保存在本机，请勿共享数据目录。仅手动迁移旧资料时访问钥匙串。任务回复默认不存档。")
                        .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
                .padding(.trailing, 3)
            }
            if fallback {
                Text("请手动打开“系统设置”，在“隐私与安全”或“通知”中查找对应项目。")
                    .foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Text(firstLaunch ? "可跳过授权，稍后从“设置 → 常规 → 权限引导”重开。" : "返回后会重新检查辅助功能、自动化和通知。")
                    .foregroundStyle(.secondary).font(.callout)
                Spacer()
                Button(firstLaunch ? "进入工作台" : "完成") { dismiss() }.keyboardShortcut(.defaultAction)
                    .disabled(requesting).accessibilityIdentifier("access-continue")
            }
        }
        .padding(20).frame(width: 620, height: 610)
        .onAppear { Journal.shared.add("access-guide", "open") }
        .task(id: refreshID) { await refresh() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            if !requesting { refreshID = UUID() }
        }
    }

    private func row<Content: View>(_ title: String, icon: String, detail: String,
                                    @ViewBuilder action: () -> Content) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon).font(.title3).foregroundStyle(.secondary).frame(width: 22)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.headline)
                Text(detail).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }.frame(maxWidth: .infinity, alignment: .leading)
            action()
        }
    }

    private func allowed(_ title: String) -> some View {
        Label(title, systemImage: "checkmark.circle.fill").foregroundStyle(.green)
    }

    private func open(_ pane: AccessPane) {
        fallback = pane.link.map { !NSWorkspace.shared.open($0) } ?? true
        if fallback { NSWorkspace.shared.open(URL(fileURLWithPath: "/System/Applications/System Settings.app")) }
    }

    private func requestAccessibility() {
        askedForAccessibility = true
        let key = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
        trusted = AXIsProcessTrustedWithOptions([key: true] as CFDictionary)
    }

    private func requestNotifications() {
        requesting = true
        Task {
            let allowed = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert])
            Journal.shared.add("permissions", allowed == true ? "ok" : "warning")
            requesting = false
            refreshID = UUID()
        }
    }

    private func checkFolders() {
        guard !requesting else { return }
        requesting = true
        Task {
            var results = [String]()
            for (name, directory) in [("文稿", FileManager.SearchPathDirectory.documentDirectory), ("桌面", .desktopDirectory)] {
                folderStatus = "正在检查“\(name)”，请留意系统提示。"
                let readable = await Task.detached {
                    guard let url = FileManager.default.urls(for: directory, in: .userDomainMask).first else { return false }
                    return AccessSetup.canOpenFolder(url)
                }.value
                results.append(name + (readable ? "可打开" : "无法打开，请核对设置"))
            }
            folderStatus = results.joined(separator: " · ")
            requesting = false
        }
    }

    // A permission preflight must not send an event, open a client or block
    // the main thread. Limit the check to the same event used by locate().
    private func reopenPermission(ask: Bool) async -> OSStatus {
        guard let pid = NSRunningApplication.runningApplications(withBundleIdentifier: "com.openai.codex")
            .first(where: { !$0.isTerminated })?.processIdentifier else { return OSStatus(procNotFound) }
        return await Task.detached {
            let target = NSAppleEventDescriptor(processIdentifier: pid)
            return AEDeterminePermissionToAutomateTarget(target.aeDesc, AEEventClass(kCoreEventClass),
                                                        AEEventID(kAEReopenApplication), ask)
        }.value
    }

    private func requestAutomation() {
        requesting = true
        Task {
            automation = await reopenPermission(ask: true)
            requesting = false
            refreshID = UUID()
        }
    }

    private func refresh() async {
        #if !LAYOUT_TEST
        trusted = AXIsProcessTrusted()
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        guard !Task.isCancelled else { return }
        notification = settings.authorizationStatus
        let status = await reopenPermission(ask: false)
        if !Task.isCancelled && !requesting { automation = status }
        #endif
    }
}
