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

    @State private var page = AccessPane.accessibility
    private let sections: [AccessPane] = [.accessibility, .automation, .notifications, .files, .apps, .disk]
    private let titles = ["辅助功能", "自动化", "额度通知", "文件与文件夹", "App 管理", "完全磁盘访问权限"]
    private let icons = ["accessibility", "macwindow", "bell", "folder", "shippingbox", "lock"]
    private var index: Int { sections.firstIndex(of: page) ?? 0 }
    private func status(_ pane: AccessPane) -> String {
        switch pane {
        case .accessibility: return trusted ? "已允许" : "未允许"
        case .automation:
            return automation == noErr
                ? "已允许" : (automation == OSStatus(errAEEventWouldRequireUserConsent) ? "待申请" : "待核对")
        case .notifications:
            switch notification {
            case .authorized, .provisional, .ephemeral: return "已允许"
            case .denied: return "未允许"
            default: return "待申请"
            }
        case .files: return folderStatus == nil ? "未检查" : "查看结果"
        case .apps: return "手动核对"
        case .disk: return "按需开启"
        }
    }
    private var guidance: (String, String, String, String) {
        switch page {
        case .accessibility:
            return (
                "定位窗口时，允许 CodexDock 恢复最小化的窗口，并将它带到前台。",
                "首次申请时，按系统提示前往上方路径。没有弹出提示时，可手动打开。",
                "找到 CodexDock，打开右侧开关。没有当前版本时，可用「＋」添加。",
                "辅助功能允许应用控制电脑。只为可信版本开启，跳过后可手动切换窗口。"
            )
        case .automation:
            return (
                "仅用于向已运行的 ChatGPT 或 Codex 请求重新显示窗口。",
                "先启动目标桌面应用，再返回这里点「重新检查」。",
                "如显示「待申请」，点「申请自动化」，核对系统提示中的目标应用后允许。",
                "只有实际请求过的目标才会出现在自动化列表中。"
            )
        case .notifications:
            return (
                "开启低额度提醒后，允许系统显示通知。",
                "点「申请通知」，或在系统设置的通知列表中选择 CodexDock。",
                "打开「允许通知」，选择合适的提醒样式。",
                "通知权限和低额度阈值分别设置。可在「额度与提醒」里选择阈值。"
            )
        case .files:
            return (
                "项目位于文稿或桌面时，请核对相应的文件夹权限。",
                "点「检查文稿和桌面」，按需回应两个目录的系统提示。",
                "在「文件与文件夹」展开 CodexDock，仅开启需要访问的目录。",
                folderStatus ?? "只检查能否打开目录，不列出文件，也不读取文件内容。"
            )
        case .apps:
            return (
                "重开实例时，ChatGPT 可能需要更新 Codex Computer Use。",
                "仅在系统提示阻止修改 App 时打开此项，先确认提示涉及的应用和版本。",
                "在列表中核对当前版本。需要时允许修改应用，必要时按系统提示验证身份。",
                "此项需在系统设置中手动核对，完全磁盘访问权限无法替代它。"
            )
        case .disk:
            return (
                "可选。仅在工作确实需要访问受保护的数据时考虑开启。",
                "先检查具体文件夹能否授权，确认较小的访问范围无法满足需要。",
                "核对当前应用后再打开开关，按系统提示重新启动应用。",
                "此权限可能允许读取其他应用的受保护数据。一般使用可直接跳过。"
            )
        }
    }

    var body: some View {
        VStack(spacing:0) {
            HStack(spacing:18) {
                Text("本机权限").font(.system(size:20,weight:.bold))
                Text("按需开启，所有权限均可跳过。").foregroundStyle(DockInk.muted)
                Spacer()
                Button("重新检查", systemImage: "arrow.clockwise") { refreshID = UUID() }
                    .buttonStyle(DockButton(width: 128)).disabled(requesting)
                if !firstLaunch {
                    Button {
                        dismiss()
                    } label: {
                        Image(systemName: "xmark")
                    }.buttonStyle(.plain).help("关闭")
                }
            }.padding(.horizontal, 26).frame(height: 68)
            HStack(spacing: 12) {
                DockLogo(size: 32)
                Text(Bundle.main.bundleURL.lastPathComponent).bold().lineLimit(1).truncationMode(.middle).textSelection(
                    .enabled)
                Text("请在系统设置中核对当前打开的版本").foregroundStyle(DockInk.muted)
                Spacer()
                Button("在访达中显示",systemImage:"folder") {
                    NSWorkspace.shared.activateFileViewerSelecting([Bundle.main.bundleURL])
                }.buttonStyle(.link)
            }.padding(.horizontal, 26).frame(height: 62).background(DockInk.rail)
            HStack(spacing: 0) {
                VStack(alignment: .leading, spacing: 9) {
                    ForEach(sections.indices, id: \.self) { i in
                        if i == 0 || i == 3 {
                            Text(i == 0 ? "窗口与提醒" : "文件与应用").font(.caption.bold()).foregroundStyle(DockInk.muted)
                                .padding(.leading, 14).padding(.top, i == 0 ? 0 : 16)
                        }
                        Button {
                            page = sections[i]; fallback = false
                        } label: {
                            HStack(spacing: 10) {
                                Image(systemName: icons[i]).frame(width: 17)
                                Text(titles[i]).fontWeight(.medium)
                                Spacer()
                                Text(status(sections[i])).font(.caption).foregroundStyle(DockInk.muted)
                            }.padding(.horizontal, 12).frame(height: 44).contentShape(Rectangle())
                                .foregroundStyle(i == index ? DockInk.blue : DockInk.text)
                                .background(
                                    i == index ? DockInk.tint : Color.clear, in: RoundedRectangle(cornerRadius: 9))
                        }.buttonStyle(.plain).disabled(requesting)
                    }
                    Spacer()
                    Divider()
                    Button("打不开系统设置？",systemImage:"info.circle") { fallback.toggle() }.buttonStyle(.link).padding(.leading,12)
                }.padding(.horizontal,14).padding(.vertical,22).frame(width:285)
                Divider()
                instructions
            }
            Divider()
            HStack {
                Image(systemName:"info.circle")
                Text(firstLaunch ? "可跳过授权，之后从「设置 → 常规 → 权限引导」重开。" : "返回后自动检查辅助功能、自动化和通知。")
                Spacer()
                Button(firstLaunch ? "进入工作台" : "完成") { dismiss() }.buttonStyle(DockButton(kind:.main,width:146))
                    .keyboardShortcut(.defaultAction).disabled(requesting).accessibilityIdentifier("access-continue")
            }.foregroundStyle(DockInk.muted).padding(.horizontal,26).frame(height:70)
        }.frame(width:min(980,(NSScreen.main?.visibleFrame.width ?? 1080)-40),height:min(708,(NSScreen.main?.visibleFrame.height ?? 800)-70))
        .background(DockInk.panel).foregroundStyle(DockInk.ink).tint(DockInk.blue)
        .onAppear { Journal.shared.add("access-guide", "open") }
        .task(id: refreshID) { await refresh() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            if !requesting { refreshID = UUID() }
        }
    }

    private var instructions: some View {
        let guide = guidance
        let name = titles[index]
        let route = page == .notifications ? "系统设置  ›  通知  ›  CodexDock" : "系统设置  ›  隐私与安全  ›  " + name
        let steps = [
            ("打开「\(name)」", guide.1), ("核对当前应用", guide.2),
            ("切回 CodexDock，确认状态", index < 3 ? "返回后会自动检查，若状态未更新，请点「重新检查」。" : "请在系统设置中手动核对，返回后再试一次原操作。"),
        ]
        return VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text(name).font(.system(size: 20, weight: .bold))
                Text(status(page)).font(.caption).foregroundStyle(
                    status(page) == "已允许" ? DockInk.green : DockInk.orange
                )
                .padding(6).background(DockInk.rail, in: RoundedRectangle(cornerRadius: 6))
            }
            Text(guide.0).foregroundStyle(DockInk.text)
            Label(route, systemImage: "slider.horizontal.3").padding(14).frame(maxWidth: .infinity, alignment: .leading)
                .background(DockInk.rail, in: RoundedRectangle(cornerRadius: 8))
            ScrollView {
                VStack(alignment: .leading, spacing: 21) {
                    ForEach(0..<3) { i in
                        HStack(alignment: .top, spacing: 12) {
                            Text("\(i+1)").bold().foregroundStyle(DockInk.blue).frame(width: 24, height: 24).background(
                                DockInk.tint, in: RoundedRectangle(cornerRadius: 7))
                            VStack(alignment: .leading, spacing: 6) {
                                Text(steps[i].0).bold()
                                Text(steps[i].1).foregroundStyle(DockInk.muted).fixedSize(
                                    horizontal: false, vertical: true)
                            }
                        }
                    }
                    Label(fallback ? "请手动打开「\(route)」。可用上方「在访达中显示」核对版本。" : guide.3, systemImage: "checkmark.shield")
                        .foregroundStyle(DockInk.text).padding(12).frame(maxWidth: .infinity, alignment: .leading)
                        .background(DockInk.rail, in: RoundedRectangle(cornerRadius: 8))
                }.padding(.top, 4)
            }.id(page)
            HStack {
                Spacer()
                Button("打开系统设置") { open(page) }.buttonStyle(DockButton(width: 146))
                    .accessibilityIdentifier(
                        page == .apps ? "access-apps" : page == .disk ? "access-disk" : "access-settings")
                Group {
                    if page == .accessibility && !trusted && !askedForAccessibility {
                        Button("申请辅助功能", action: requestAccessibility)
                    } else if page == .files {
                        Button("检查文稿和桌面", action: checkFolders).accessibilityIdentifier("access-folders")
                    } else if page == .automation && automation == OSStatus(errAEEventWouldRequireUserConsent) {
                        Button("申请自动化", action: requestAutomation)
                    } else if page == .notifications && status(page) == "待申请" {
                        Button("申请通知", action: requestNotifications)
                    }
                }.buttonStyle(DockButton(kind: .main, width: 154))
            }.disabled(requesting)
        }.padding(.horizontal, 30).padding(.vertical, 25)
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
