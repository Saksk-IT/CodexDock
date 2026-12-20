import Foundation
import SwiftUI

struct Release: Decodable {
    struct Asset: Decodable { let name: String }
    let tag_name: String
    let prerelease, draft: Bool
    let assets: [Asset]

    var version: String { tag_name.hasPrefix("v") ? String(tag_name.dropFirst()) : tag_name }

    static func valid(_ version: String) -> Bool {
        version.range(of: #"\A[0-9]{1,9}\.[0-9]{1,9}\.[0-9]{1,9}\z"#, options: .regularExpression) != nil
    }

    var supportsMac: Bool {
        guard !prerelease && !draft, Self.valid(version) else { return false }
        let names = Set(assets.map(\.name))
        return ["dmg", "zip"].contains { suffix in
            let archive = "CodexDock-macos-arm64-\(version).\(suffix)"
            return names.contains(archive) && names.contains(archive + ".sha256")
        }
    }

    static func latest(_ data: Data) throws -> Release? {
        if let release = try? JSONDecoder().decode(Release.self, from: data) {
            return release.supportsMac ? release : nil
        }
        return try JSONDecoder().decode([Release].self, from: data).filter(\.supportsMac).max {
            $0.version.compare($1.version, options: .numeric) == .orderedAscending
        }
    }

    static func validDigest(_ data: Data, version: String) -> Bool {
        guard valid(version), let line = String(data: data, encoding: .utf8) else { return false }
        let fields = line.split(whereSeparator: \.isWhitespace)
        return fields.count == 2 && fields[0].count == 64 && fields[0].allSatisfy { $0.isASCII && $0.isHexDigit }
            && fields[1] == "CodexDock-macos-arm64-\(version).dmg"
    }
}

private enum ReleaseReader {
    struct Index: Decodable { let version: String }
    static let web = "https://github.com/Saksk-IT/CodexDock/releases"
    static let api = "https://api.github.com/repos/Saksk-IT/CodexDock/releases"

    static func read(_ path: String, head: Bool = false) async throws -> Data {
        guard let url = URL(string: path) else { throw URLError(.badURL) }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10)
        request.setValue("CodexDock-macOS", forHTTPHeaderField: "User-Agent")
        if head { request.httpMethod = "HEAD" }
        let (data, response) = try await URLSession.shared.data(for: request)
        guard let http = response as? HTTPURLResponse, http.url?.scheme == "https",
              let host = http.url?.host, http.statusCode == 200,
              ["api.github.com", "github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com"].contains(host)
        else { throw URLError(.badServerResponse) }
        return data
    }

    static func latest() async throws -> String? {
        do {
            if let current = try Release.latest(try await read(api + "/latest")) { return current.version }
            return try Release.latest(try await read(api + "?per_page=50"))?.version
        } catch {
            // When the API is unavailable, the Windows index is only a version hint.
            // Require a matching Mac checksum and a reachable disk image as well.
            let data = try await read(web + "/latest/download/latest.json")
            let version = try JSONDecoder().decode(Index.self, from: data).version
            guard Release.valid(version) else { throw URLError(.cannotParseResponse) }
            let dmg = web + "/download/v\(version)/CodexDock-macos-arm64-\(version).dmg"
            guard Release.validDigest(try await read(dmg + ".sha256"), version: version)
            else { throw URLError(.badServerResponse) }
            _ = try await read(dmg, head: true)
            return version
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
                guard let version = try await ReleaseReader.latest() else {
                    tag = nil
                    message = "最近的正式发布中没有可用的 Apple Silicon 安装包。"
                    return
                }
                if version.compare(Self.version, options: .numeric) == .orderedDescending {
                    tag = "v" + version
                    message = "发现新版 \(version)，请在发布页下载并核对校验值。"
                } else {
                    tag = nil
                    message = "已是最新版本。"
                }
            } catch let error as URLError {
                switch error.code {
                case .notConnectedToInternet: message = "当前离线，联网后可重新检查。"
                case .timedOut: message = "连接 GitHub 超时，可稍后再试或打开发布页。"
                default: message = "未能确认最新的 Mac 安装包，可在发布页查看。"
                }
            } catch { message = "无法读取版本信息，可在发布页查看。" }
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
                    Text(updates.busy ? "正在检查 Mac 版本…" : updates.message).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    if updates.busy { ProgressView().controlSize(.small) }
                    Button("检查更新") { updates.check() }.disabled(updates.busy)
                }
                let path = updates.tag.map { "/tag/" + $0 } ?? "/latest"
                Link("在 GitHub 查看发布与下载", destination: URL(string: ReleaseReader.web + path)!)
            }
        }.formStyle(.grouped)
    }
}
