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
    @State private var folders: [String: String] = [:]
    @State private var refreshID = UUID()
    @State private var fallback = false

    @State private var page = AccessPane.accessibility
    init(firstLaunch: Bool = false) {
        self.firstLaunch = firstLaunch
    }

    #if LAYOUT_TEST
    init(preview: AccessPane, allowed: Bool = false) {
        _page = State(initialValue: preview)
        _trusted = State(initialValue: allowed)
        _automation = State(initialValue: preview == .automation ? OSStatus(errAEEventWouldRequireUserConsent) : OSStatus(procNotFound))
    }
    #endif

    private let sections: [AccessPane] = [.accessibility, .automation, .notifications, .files, .apps, .disk]
    private let titles = ["辅助功能", "自动化", "额度通知", "文件与文件夹", "App 管理", "完全磁盘访问权限"]
    private let icons = ["accessibility", "macwindow", "bell", "folder", "shippingbox", "lock"]
    private var index: Int { sections.firstIndex(of: page) ?? 0 }
    private func status(_ pane: AccessPane) -> String {
        switch pane {
        case .accessibility: return trusted ? "已允许" : "未允许"
        case .automation:
            if automation == OSStatus(procNotFound) { return "未运行" }
            if automation == OSStatus(errAEEventNotPermitted) { return "未允许" }
            if automation == OSStatus(errAEEventWouldRequireUserConsent) { return "待申请" }
            return automation == noErr ? "已允许" : "待核对"
        case .notifications:
            switch notification {
            case .authorized, .provisional, .ephemeral: return "已允许"
            case .denied: return "未允许"
            default: return "待申请"
            }
        case .files:
            if folders.isEmpty { return "未检查" }
            if requesting && page == .files { return "检查中" }
            return folders.values.contains("无法打开") ? "需核对" : "可打开"
        case .apps: return "手动核对"
        case .disk: return "按需开启"
        }
    }
    private typealias Guide = (summary: String, steps: [(String, String)], note: String)
    private var guidance: Guide {
        switch page {
        case .accessibility:
            return ("定位窗口时，允许 CodexDock 恢复最小化的窗口，并将它带到前台。", [
                ("打开「辅助功能」", "首次申请时，按系统提示前往上方路径。若没有弹出提示，可手动打开。"),
                ("找到 CodexDock，打开右侧开关", "请核对应用来源和版本。列表中没有时，点「＋」选择当前应用。"),
                ("切回 CodexDock，确认状态", "返回后会自动检查。若状态未更新，请点「重新检查」。")
            ], "辅助功能允许应用控制电脑。只为可信版本开启，跳过后可手动切换窗口。")
        case .automation:
            return ("让正在运行的 ChatGPT 或 Codex 重新显示已打开的实例窗口。", [
                ("先打开桌面客户端", "保持 ChatGPT 或 Codex 正在运行，再回到这里申请自动化权限。"),
                ("按系统提示确认目标应用", "在「自动化」中展开 CodexDock，只允许需要重开窗口的客户端。"),
                ("回到这里检查", "检测只核对重开窗口的权限，不会启动客户端或发送指令。")
            ], "若暂不允许，可以自己打开客户端窗口。")
        case .notifications:
            return ("在额度不足时接收系统提醒。关闭后，仍可在工作台查看剩余额度。", [
                ("先申请通知权限", "macOS 询问时可选择允许或暂不允许。"),
                ("若之前拒绝过，请在「通知」中找到 CodexDock", "打开「允许通知」，再根据偏好选择通知方式。"),
                ("回到这里确认状态", "返回后会重新检查。提醒阈值可在「额度与提醒」中调整。")
            ], "不授权只影响系统通知，不影响手动查看额度。")
        case .files:
            return ("访问文稿或桌面中的项目时，macOS 可能会分别询问这两个目录。", [
                ("检查文稿和桌面", "按顺序尝试只读打开两个目录。macOS 可能分别询问，可按项目位置选择。"),
                ("如需更改，请检查「文件与文件夹」", "在 CodexDock 下核对相应目录，再回来重新检查文稿和桌面。")
            ], "检查不会列出文件名、读取文件内容或创建文件。")
        case .apps:
            return ("重开实例时，ChatGPT 可能需要更新实例里的 Codex Computer Use。", [
                ("先核对系统提示", "只有当 macOS 提示已阻止修改 App 时，再检查这里的设置。"),
                ("核对当前版本", "在「App 管理」中找到相应应用。确认需要后，再允许它修改其他 App。"),
                ("回到原实例重试", "工作台不会通过修改其他 App 来测试权限。请在系统设置中手动核对。")
            ], "App 管理与完全磁盘访问权限相互独立，请分别核对。")
        case .disk:
            return ("这项权限范围很广，允许访问其他应用的受保护数据。一般无需开启。", [
                ("先检查项目所在目录", "仅需访问文稿或桌面时，优先使用「文件与文件夹」的单独授权。"),
                ("确有需要时，核对应用与版本", "确认信任该应用后，再在「完全磁盘访问权限」中操作。"),
                ("按系统提示完成", "请在系统设置中手动确认。工作台不会读取其他应用的数据来测试权限。")
            ], "完全磁盘访问权限不能替代 App 管理，也不是恢复会话的必要条件。")
        }
    }

    private func tone(_ pane: AccessPane) -> Color {
        switch status(pane) {
        case "已允许", "可打开": return DockInk.palette[0]
        case "未允许", "需核对": return DockInk.orange
        default: return DockInk.muted
        }
    }

    private func reveal() {
        NSWorkspace.shared.activateFileViewerSelecting([Bundle.main.bundleURL])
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
                Text(Bundle.main.bundleIdentifier == "io.github.saksk-it.CodexDock" ? "正式版" : "测试版")
                    .font(.system(size: 12, weight: .medium)).foregroundStyle(DockInk.blue)
                    .padding(.horizontal, 8).frame(height: 22).background(DockInk.tint, in: RoundedRectangle(cornerRadius: 6))
                Text("请在系统设置中核对当前打开的版本").foregroundStyle(DockInk.muted)
                Spacer()
                Button("在访达中显示", systemImage: "folder", action: reveal).buttonStyle(.plain).foregroundStyle(DockInk.blue)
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
                                Text(titles[i]).font(.system(size: 14, weight: .medium))
                                Spacer()
                                Text(status(sections[i])).font(.system(size: 12, weight: .medium)).foregroundStyle(tone(sections[i]))
                            }.padding(.horizontal, 14).frame(height: 46).contentShape(Rectangle())
                                .foregroundStyle(i == index ? DockInk.blue : DockInk.text)
                                .background(
                                    i == index ? DockInk.tint : Color.clear, in: RoundedRectangle(cornerRadius: 9))
                        }.buttonStyle(.plain).disabled(requesting)
                    }
                    Spacer()
                    Divider()
                    Button("打不开系统设置？",systemImage:"info.circle") { fallback.toggle() }.buttonStyle(.link).padding(.leading,12)
                }.padding(.horizontal,14).padding(.vertical,22).frame(width:296)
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
        .background(DockInk.panel).foregroundStyle(DockInk.ink).tint(DockInk.blue).font(.system(size: 13))
        .onAppear { Journal.shared.add("access-guide", "open") }
        .task(id: refreshID) { await refresh() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            if !requesting { refreshID = UUID() }
        }
    }

    private var instructions: some View {
        let guide = guidance
        let route = page == .notifications ? "系统设置  ›  通知  ›  CodexDock" : "系统设置  ›  隐私与安全  ›  " + titles[index]
        let granted = page == .accessibility && trusted
        let warning = page == .apps || page == .disk
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 16) {
                Text(titles[index]).font(.system(size: 20, weight: .bold))
                Text(status(page)).font(.system(size: 12, weight: .medium)).foregroundStyle(tone(page))
                    .padding(.horizontal, 8).frame(height: 24)
                    .background(tone(page).opacity(0.09), in: RoundedRectangle(cornerRadius: 6))
            }.frame(height: 28)
            Text(guide.summary).font(.system(size: 14)).foregroundStyle(DockInk.text).padding(.vertical, 15)
            Label(route, systemImage: "slider.horizontal.3").fontWeight(.medium).padding(.horizontal, 14)
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                .background(DockInk.rail, in: RoundedRectangle(cornerRadius: 8))
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    if granted {
                        VStack(alignment: .leading, spacing: 14) {
                            Label("辅助功能已允许", systemImage: "checkmark.circle")
                                .font(.system(size: 16, weight: .semibold)).foregroundStyle(DockInk.palette[0])
                            Text("可以回到原实例再试一次「定位窗口」。").font(.system(size: 14))
                            Text("可随时在系统设置中调整或撤销。").foregroundStyle(DockInk.muted)
                        }.padding(.horizontal, 24).frame(maxWidth: .infinity, minHeight: 157, alignment: .leading)
                            .background(DockInk.green.opacity(0.1), in: RoundedRectangle(cornerRadius: 12)).padding(.bottom, 14)
                    } else {
                        ForEach(guide.steps.indices, id: \.self) { i in
                            HStack(alignment: .top, spacing: 12) {
                                Text("\(i + 1)").font(.system(size: 12, weight: .semibold)).foregroundStyle(DockInk.blue)
                                    .frame(width: 23, height: 23).background(DockInk.tint, in: RoundedRectangle(cornerRadius: 7))
                                VStack(alignment: .leading, spacing: 8) {
                                    Text(guide.steps[i].0).font(.system(size: 14, weight: .semibold))
                                    Text(guide.steps[i].1).foregroundStyle(DockInk.muted).fixedSize(horizontal: false, vertical: true)
                                }.padding(.top, 2)
                            }.frame(minHeight: 50, alignment: .top)
                            if page == .files && i == 0 {
                                HStack(spacing: 12) {
                                    ForEach(["文稿", "桌面"], id: \.self) { name in
                                        HStack {
                                            Label(name, systemImage: "folder")
                                            Spacer()
                                            Text(folders[name] ?? "未检查").foregroundStyle(DockInk.muted)
                                        }.padding(.horizontal, 18).frame(height: 52)
                                            .background(DockInk.rail, in: RoundedRectangle(cornerRadius: 9))
                                    }
                                }
                            }
                        }
                    }
                    let hint = granted ? "其他权限保持原有状态。可以继续查看，也可以直接完成。" : guide.note
                    HStack(spacing: 10) {
                        Image(systemName: warning ? "exclamationmark.circle" : (index == 1 || index == 2 ? "info.circle" : "checkmark.shield"))
                            .font(.system(size: 15)).foregroundStyle(warning ? DockInk.orange : DockInk.muted)
                        Text(fallback ? "请手动打开「\(route)」。可用上方「在访达中显示」核对版本。" : hint)
                            .foregroundStyle(DockInk.text).fixedSize(horizontal: false, vertical: true)
                    }.padding(.horizontal, 14).frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
                        .background(warning ? Color.orange.opacity(0.13) : DockInk.rail, in: RoundedRectangle(cornerRadius: 8))
                }.padding(.top, 23).padding(.bottom, 4)
            }.id(page)
            HStack(spacing: 10) {
                Spacer(minLength: 0)
                if granted {
                    Button("查看自动化") { page = .automation; fallback = false }
                        .buttonStyle(DockButton(kind: .main, width: 164))
                } else if page == .apps {
                    Button("在访达中显示", action: reveal).buttonStyle(DockButton(width: 154))
                    Button("打开 App 管理") { open(.apps) }.buttonStyle(DockButton(kind: .main, width: 157))
                        .accessibilityIdentifier("access-apps")
                } else if page == .disk {
                    Button("打开磁盘设置") { open(.disk) }.buttonStyle(DockButton(width: 154)).accessibilityIdentifier("access-disk")
                    Button("先检查文件夹") { page = .files; fallback = false }.buttonStyle(DockButton(kind: .main, width: 154))
                } else {
                    let title = page == .notifications ? "打开通知设置" : (page == .automation ? "打开自动化设置" : "打开系统设置")
                    Button(title) { open(page) }.buttonStyle(DockButton(width: page == .accessibility ? 146 : 155))
                        .accessibilityIdentifier("access-settings")
                    Group {
                        if page == .accessibility && !askedForAccessibility {
                            Button("申请辅助功能", action: requestAccessibility)
                        } else if page == .files {
                            Button("检查文稿和桌面", action: checkFolders).accessibilityIdentifier("access-folders")
                        } else if page == .automation && automation == OSStatus(errAEEventWouldRequireUserConsent) {
                            Button("申请自动化", action: requestAutomation)
                        } else if page == .notifications && status(page) == "待申请" {
                            Button("申请通知", action: requestNotifications)
                        }
                    }.buttonStyle(DockButton(kind: .main, width: page == .files ? 181 : (page == .accessibility ? 154 : 140)))
                }
            }.disabled(requesting).padding(.top, 10)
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
            folders.removeAll()
            for (name, directory) in [("文稿", FileManager.SearchPathDirectory.documentDirectory), ("桌面", .desktopDirectory)] {
                folders[name] = "正在检查…"
                let readable = await Task.detached {
                    guard let url = FileManager.default.urls(for: directory, in: .userDomainMask).first else { return false }
                    return AccessSetup.canOpenFolder(url)
                }.value
                folders[name] = readable ? "可打开" : "无法打开"
            }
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
