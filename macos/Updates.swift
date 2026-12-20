import Foundation
import SwiftUI

struct Release: Decodable {
    struct Asset: Decodable { let name: String }
    let tag_name: String
    let prerelease, draft: Bool
    let assets: [Asset]

    var version: String { tag_name.hasPrefix("v") ? String(tag_name.dropFirst()) : tag_name }

    var supportsMac: Bool {
        guard !prerelease && !draft, version.range(of: #"^[0-9]+\.[0-9]+\.[0-9]+$"#, options: .regularExpression) != nil else { return false }
        let names = Set(assets.map(\.name))
        return ["dmg", "zip"].contains { suffix in
            let archive = "CodexDock-macos-arm64-\(version).\(suffix)"
            return names.contains(archive) && names.contains(archive + ".sha256")
        }
    }

    static func latest(_ data: Data) throws -> Release? {
        try JSONDecoder().decode([Release].self, from: data).filter(\.supportsMac).max {
            $0.version.compare($1.version, options: .numeric) == .orderedAscending
        }
    }
}

@MainActor
final class Updates: ObservableObject {
    static let shared = Updates()
    static let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
    @Published var message = "仅检查 Apple Silicon 正式发布的应用包。"
    @Published var tag: String?
    @Published var busy = false
    private var lastCheck: Date?

    func check(automatic: Bool = false) {
        guard !busy else { return }
        if automatic {
            guard UserDefaults.standard.bool(forKey: "autoCheck"),
                  Date().timeIntervalSince(lastCheck ?? .distantPast) >= 3600 else { return }
        }
        busy = true
        lastCheck = Date()
        Task {
            defer { busy = false }
            do {
                let url = URL(string: "https://api.github.com/repos/Saksk-IT/CodexDock/releases?per_page=50")!
                var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 20)
                request.setValue("CodexDock-macOS", forHTTPHeaderField: "User-Agent")
                let (data, response) = try await URLSession.shared.data(for: request)
                guard let http = response as? HTTPURLResponse, http.statusCode == 200,
                      http.url?.host == "api.github.com" else { throw URLError(.badServerResponse) }
                tag = nil
                guard let release = try Release.latest(data) else {
                    message = "最近的正式发布中没有可用的 Apple Silicon 安装包。"
                    return
                }
                if release.version.compare(Self.version, options: .numeric) == .orderedDescending {
                    tag = release.tag_name
                    message = "发现 macOS 版 \(release.version)，请从发布页下载并核对校验值。"
                } else {
                    message = "已是最新版本。"
                }
            } catch { message = "无法检查更新，请检查网络后重试。" }
        }
    }
}

struct UpdateSettings: View {
    @ObservedObject private var updates = Updates.shared
    @AppStorage("autoCheck") private var autoCheck = false

    var body: some View {
        Form {
            Section {
                HStack(spacing: 14) {
                    Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 68, height: 68)
                    VStack(alignment: .leading, spacing: 5) {
                        Text("CodexDock").font(.title.bold())
                        Text("版本 \(Updates.version)  ·  Apple Silicon").foregroundStyle(.secondary)
                    }
                }
                Link("macOS 使用指南", destination: URL(string: "https://github.com/Saksk-IT/CodexDock/blob/main/docs/macOS.md")!)
                Link("项目与许可", destination: URL(string: "https://github.com/Saksk-IT/CodexDock")!)
            }
            Section("软件更新") {
                Toggle("启动时及每小时自动检查更新", isOn: $autoCheck)
                    .onChange(of: autoCheck) { if autoCheck { updates.check() } }
                HStack {
                    Text(updates.message).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    if updates.busy { ProgressView().controlSize(.small) }
                    Button("检查更新") { updates.check() }.disabled(updates.busy)
                }
                if let tag = updates.tag {
                    Link("前往发布页", destination: URL(string: "https://github.com/Saksk-IT/CodexDock/releases/tag/\(tag)")!)
                }
            }
        }.formStyle(.grouped)
    }
}
