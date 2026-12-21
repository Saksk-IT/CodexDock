import SwiftUI
import UserNotifications

struct AccessGuide: View {
    @Environment(\.dismiss) private var dismiss
    @State private var status = "可选"
    @State private var requested = false

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Text("权限与隐私").font(.title.bold())
            Text("可以跳过此步骤，稍后在设置中重新打开。系统会在需要时分别询问权限。")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            GroupBox {
                VStack(alignment: .leading, spacing: 16) {
                    HStack {
                        Label("额度通知", systemImage: "bell").font(.headline)
                        Spacer()
                        Text(status).foregroundStyle(.secondary)
                        if status == "未允许" {
                            Button("打开通知设置") { open("com.apple.preference.notifications") }
                        } else if status != "已允许" {
                            Button("允许通知…") {
                                requested = true
                                Task {
                                    let center = UNUserNotificationCenter.current()
                                    let result = try? await center.requestAuthorization(options: [.alert])
                                    Journal.shared.add("permissions", result == true ? "ok" : "warning")
                                    await read()
                                    requested = false
                                }
                            }.disabled(requested)
                        }
                    }
                    Text("需要低额度提醒时开启。在“额度与提醒”中选择通知阈值。")
                    Divider()
                    Label("定位窗口与 App 管理", systemImage: "lock.shield").font(.headline)
                    Text("定位窗口时，允许“辅助功能”可帮助恢复最小化的窗口。系统可能在重开窗口或升级时询问自动化或 App 管理权限。")
                    HStack {
                        Button("辅助功能") { open("com.apple.preference.security?Privacy_Accessibility") }
                        Button("自动化设置") { open("com.apple.preference.security?Privacy_Automation") }
                        Button("App 管理设置") { open("com.apple.preference.security?Privacy_AppBundles") }
                    }
                    Divider()
                    Label("本机数据", systemImage: "key").font(.headline)
                    Text("应用在本机明文保存私密资料，请勿共享数据目录。仅手动迁移旧资料时访问钥匙串。任务回复默认不存档。诊断日志只保留最近 2,000 条脱敏事件。")
                }.fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading).padding(10)
            }
            HStack {
                Spacer()
                Button("完成") { dismiss() }.buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
            }
        }.padding(22).frame(width: 510)
        .task { Journal.shared.add("access-guide", "open"); await read() }
    }

    private func read() async {
        #if LAYOUT_TEST
        status = "可选"
        #else
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        switch settings.authorizationStatus {
        case .authorized, .provisional: status = "已允许"
        case .denied: status = "未允许"
        default: status = "可选"
        }
        #endif
    }

    private func open(_ pane: String) {
        guard let url = URL(string: "x-apple.systempreferences:" + pane) else { return }
        if !NSWorkspace.shared.open(url) {
            NSWorkspace.shared.open(URL(fileURLWithPath: "/System/Applications/System Settings.app"))
        }
    }
}

// Use only the stable Mac release feed. Never follow enclosure URLs or launch
// an unisolated copy of the user's client to perform a version check.
enum DesktopUpdate {
    static let feed = URL(string: "https://persistent.oaistatic.com/codex-app-prod/appcast.xml")!

    static func latest(_ data: Data, system: OperatingSystemVersion) throws -> String? {
        guard data.count <= 4 * 1024 * 1024, !data.isEmpty,
              let text = String(data: data, encoding: .utf8),
              !text.contains("<!DOCTYPE"), !text.contains("<!ENTITY") else { throw URLError(.cannotParseResponse) }
        let xml = try XMLDocument(data: data, options: [.nodeLoadExternalEntitiesNever])
        let items = try xml.nodes(forXPath: "/rss/channel/item").compactMap { $0 as? XMLElement }
        let os = "\(system.majorVersion).\(system.minorVersion).\(system.patchVersion)"
        let candidates: [String] = items.compactMap { item in
            func field(_ name: String) -> String? {
                item.children?.first { $0.localName == name }?.stringValue?.trimmingCharacters(in: .whitespacesAndNewlines)
            }
            guard let version = field("shortVersionString"), Release.valid(version),
                  field("channel") == nil, (field("hardwareRequirements") ?? "arm64").contains("arm64"),
                  (field("minimumSystemVersion") ?? "0").compare(os, options: .numeric) != .orderedDescending
            else { return nil }
            return version
        }
        return candidates.max { $0.compare($1, options: .numeric) == .orderedAscending }
    }
}

struct ClientUpdateRow: View {
    let path: String
    let version: String
    @State private var message: String?
    @State private var checking = false
    var body: some View {
        HStack {
            Text("\(URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent)  \(version)")
                .textSelection(.enabled)
            Spacer()
            if checking { ProgressView().controlSize(.small) }
            Button("检查客户端更新") { check() }.disabled(checking)
        }
        if let message {
            HStack {
                Text(message).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                Spacer()
                Link("官方下载", destination: URL(string: "https://chatgpt.com/download/")!)
            }
        }
    }

    private func check() {
        checking = true
        message = nil
        Task {
            defer { checking = false }
            do {
                let request = URLRequest(url: DesktopUpdate.feed, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 12)
                let (data, response) = try await URLSession.shared.data(for: request)
                guard (response as? HTTPURLResponse)?.statusCode == 200, response.url == DesktopUpdate.feed,
                      let latest = try DesktopUpdate.latest(data, system: ProcessInfo.processInfo.operatingSystemVersion)
                else { throw URLError(.badServerResponse) }
                message = latest.compare(version, options: .numeric) == .orderedDescending
                    ? "发现 \(latest)，请在客户端内更新或前往官方下载。" : "当前已是最新兼容版本。"
                Journal.shared.add("client-update")
            } catch {
                message = "暂时无法获取版本，可在客户端内检查。"
                Journal.shared.add("client-update", "failed", error: error.localizedDescription)
            }
        }
    }
}
