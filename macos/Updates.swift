import Foundation
import CodexDockCore
import SwiftUI

struct Release: Decodable {
    struct Asset: Decodable { let name: String }
    let tag_name: String
    let prerelease, draft: Bool
    let assets: [Asset]

    var version: String { tag_name.hasPrefix("v") ? String(tag_name.dropFirst()) : tag_name }

    static let maxBytes = Int(cd_mac_max_bytes())
    static let target: String = {
        let text = cd_mac_target()
        return String(decoding: UnsafeBufferPointer(start: text.bytes, count: Int(text.length)), as: UTF8.self)
    }()

    static func valid(_ version: String) -> Bool {
        var raw = version
        return raw.withUTF8 { cd_mac_version($0.baseAddress, UInt($0.count)) }
    }

    static func newer(_ version: String, than installed: String) -> Bool {
        var raw = version, old = installed
        return raw.withUTF8 { next in
            old.withUTF8 { cd_mac_newer(next.baseAddress, UInt(next.count), $0.baseAddress, UInt($0.count)) }
        }
    }

    static func message(_ version: String, size: Int, hash: String) -> Data? {
        guard size > 0 else { return nil }
        var raw = version, digest = hash
        var result = raw.withUTF8 { next in
            digest.withUTF8 {
                cd_mac_message(next.baseAddress, UInt(next.count), UInt64(size), $0.baseAddress, UInt($0.count))
            }
        }
        let count = Int(result.length)
        return withUnsafeBytes(of: &result.bytes) { bytes in
            guard count > 0, count <= bytes.count else { return nil }
            return Data(bytes.prefix(count))
        }
    }

    var supportsMac: Bool {
        guard !prerelease && !draft, Self.valid(version) else { return false }
        let names = Set(assets.map(\.name))
        return ["dmg", "zip"].contains { suffix in
            let archive = "\(Self.target)-\(version).\(suffix)"
            return names.contains(archive) && names.contains(archive + ".sha256")
        }
    }

    static func latest(_ data: Data) throws -> Release? {
        if let release = try? JSONDecoder().decode(Release.self, from: data) {
            return release.supportsMac ? release : nil
        }
        return try JSONDecoder().decode([Release].self, from: data).filter(\.supportsMac).max {
            Self.newer($1.version, than: $0.version)
        }
    }

    static func validDigest(_ data: Data, version: String) -> Bool {
        guard valid(version), let line = String(data: data, encoding: .utf8) else { return false }
        let fields = line.split(whereSeparator: \.isWhitespace)
        guard fields.count == 2, fields[1] == "\(target)-\(version).dmg" else { return false }
        var hex = String(fields[0])
        return hex.withUTF8 { cd_valid_digest($0.baseAddress, UInt($0.count)) }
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

    static func package(_ version: String, current: String) async throws -> MacUpdate {
        guard Release.valid(version) else { throw URLError(.badURL) }
        let path = web + "/download/v\(version)/\(Release.target)-\(version).zip"
        let key = try MacUpdate.publicKey(in: Bundle.main.bundleURL)
        let signature = try await read(path + ".sig")
        let checksum = try await read(path + ".sha256")
        guard signature.count == 64, checksum.count < 256, let url = URL(string: path) else {
            throw LaunchError(message: "未找到可验证的更新签名，请手动核对发布页。")
        }
        let request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 90)
        let (tmp, response) = try await URLSession.shared.download(for: request)
        defer { try? FileManager.default.removeItem(at: tmp) }
        guard let http = response as? HTTPURLResponse, http.statusCode == 200, http.url?.scheme == "https",
              let host = http.url?.host,
              ["github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com"].contains(host),
              let size = try tmp.resourceValues(forKeys: [.fileSizeKey]).fileSize, (1...Release.maxBytes).contains(size)
        else { throw URLError(.badServerResponse) }
        return try MacUpdate(version: version, current: current, zip: Data(contentsOf: tmp), checksum: checksum,
                             signature: signature, key: key)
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
            let dmg = web + "/download/v\(version)/\(Release.target)-\(version).dmg"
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
    @Published private(set) var prepared: MacUpdate?
    private var installing = false

    func download() {
        guard !busy, let tag else { return }
        busy = true
        Task {
            defer { busy = false }
            await prepare(String(tag.dropFirst()))
        }
    }

    private func prepare(_ version: String) async {
        guard MacUpdate.validLocation(Bundle.main.bundleURL) else {
            message = "请先安装到可写的“应用程序”目录，或在发布页手动下载。"
            return
        }
        message = "正在下载并验证 \(version)…"
        Journal.shared.add("update-download", "start")
        do {
            prepared = try await ReleaseReader.package(version, current: Self.version)
            Journal.shared.add("update-download")
            message = "\(version) 已通过签名校验。" + (UserDefaults.standard.bool(forKey: "autoInstallMac")
                ? "正常退出时自动安装。" : "可退出并安装。")
        } catch {
            Journal.shared.add("update-download", "failed", error: error.localizedDescription)
            message = (error as? LaunchError)?.message ?? "下载或验证失败，请重试或手动下载安装。"
        }
    }

    func install(automatic: Bool, workspace: Workspace) {
        guard !installing, let prepared else { return }
        if automatic && !UserDefaults.standard.bool(forKey: "autoInstallMac") { return }
        guard !workspace.busy, workspace.launching.isEmpty, workspace.jobs.isEmpty,
              workspace.batch.isEmpty, workspace.recoveryTasks.isEmpty, workspace.loginWindows.isEmpty else {
            message = "仍有操作未完成，请等待结束再安装。"
            Journal.shared.add("update-install", "warning", error: "后台操作")
            return
        }
        installing = true
        defer { installing = false }
        do {
            try Journal.shared.measure("update-install") { try prepared.install(current: Self.version) }
            self.prepared = nil
            if !automatic { NSApp.terminate(nil) }
        } catch {
            message = (error as? LaunchError)?.message ?? "自动替换失败，请在发布页手动安装。"
            if automatic { UserDefaults.standard.set(message, forKey: "lastUpdateProblem") }
        }
    }

    func check(automatic: Bool = false) {
        guard !busy else { return }
        if automatic {
            guard UserDefaults.standard.bool(forKey: "autoCheck"),
                  Date().timeIntervalSince(lastCheck ?? .distantPast) >= 3600 else { return }
        }
        busy = true
        lastCheck = Date()
        Journal.shared.add("update-check", "start")
        Task {
            defer { busy = false }
            do {
                guard let version = try await ReleaseReader.latest() else {
                    tag = nil
                    prepared = nil
                    Journal.shared.add("update-check", "warning")
                    message = "最近的正式发布中没有可用的 Apple Silicon 安装包。"
                    return
                }
                Journal.shared.add("update-check")
                if prepared?.version != version { prepared = nil }
                if Release.newer(version, than: Self.version) {
                    tag = "v" + version
                    if prepared != nil {
                        message = "\(version) 已通过签名校验。"
                    } else if UserDefaults.standard.bool(forKey: "autoInstallMac") {
                        await prepare(version)
                    } else {
                        message = "发现新版 \(version)，可下载并验证签名。"
                    }
                } else {
                    tag = nil
                    message = "已是最新版本。"
                }
            } catch let error as URLError {
                Journal.shared.add("update-check", "failed", error: error.localizedDescription)
                switch error.code {
                case .notConnectedToInternet: message = "当前离线，联网后可重新检查。"
                case .timedOut: message = "连接 GitHub 超时，可稍后再试或打开发布页。"
                default: message = "未能确认最新的 Mac 安装包，可在发布页查看。"
                }
            } catch {
                Journal.shared.add("update-check", "failed", error: "格式")
                message = "无法读取版本信息，可在发布页查看。"
            }
        }
    }
}

struct UpdateSettings: View {
    @ObservedObject var workspace: Workspace
    @AppStorage("autoInstallMac") private var autoInstall = false
    @State private var confirming = false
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
                    .onChange(of: autoCheck) { if autoCheck { updates.check() } else { autoInstall = false } }
                Toggle("自动下载并在正常退出时安装", isOn: $autoInstall)
                    .disabled(!autoCheck)
                    .onChange(of: autoInstall) { if autoInstall { updates.check() } }
                Text("仅安装发布签名、版本和应用签名均通过校验的 Apple Silicon 包。仍有任务时跳过。")
                    .font(.callout).foregroundStyle(.secondary)
                HStack {
                    Text(updates.message).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    if updates.busy { ProgressView().controlSize(.small) }
                    Button("检查更新") { updates.check() }.disabled(updates.busy)
                }
                if updates.prepared != nil {
                    Button("退出并安装…") { confirming = true }.disabled(updates.busy)
                        .confirmationDialog("保存好工作并退出 CodexDock？", isPresented: $confirming, titleVisibility: .visible) {
                            Button("安装并退出") { updates.install(automatic: false, workspace: workspace) }
                        } message: {
                            Text("下次启动将使用新版本。退出会停止托管的代理节点。")
                        }
                } else if updates.tag != nil {
                    Button("下载并验证") { updates.download() }.disabled(updates.busy)
                }
                let path = updates.tag.map { "/tag/" + $0 } ?? "/latest"
                Link("在 GitHub 查看发布与下载", destination: URL(string: ReleaseReader.web + path)!)
            }
        }.formStyle(.grouped)
    }
}
