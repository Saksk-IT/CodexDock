import Foundation
import CodexDockCore
import SwiftUI

struct Release: Equatable {
    let version: String
    let signature: Data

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

    static func verified(_ data: Data, key: Data) throws -> Release {
        var encoded = key.base64EncodedString()
        let release = data.withUnsafeBytes { json in
            encoded.withUTF8 {
                cd_mac_release(json.bindMemory(to: UInt8.self).baseAddress, UInt(json.count), $0.baseAddress, UInt($0.count))
            }
        }
        guard release.length > 0 else {
            throw LaunchError(message: "Mac 更新清单格式或发布签名无效，已停止更新。")
        }
        let version = withUnsafeBytes(of: release.version) {
            String(decoding: $0.prefix(Int(release.length)), as: UTF8.self)
        }
        return Release(version: version, signature: withUnsafeBytes(of: release.signature) { Data($0) })
    }
}

enum ReleaseReader {
    static let web = "https://github.com/Saksk-IT/CodexDock/releases"
    static let feed: String = {
        let name = cd_mac_feed_name()
        return web + "/latest/download/" + String(decoding: UnsafeBufferPointer(start: name.bytes, count: Int(name.length)), as: UTF8.self)
    }()

    private static func trusted(_ response: URLResponse) -> Bool {
        guard let http = response as? HTTPURLResponse, http.url?.scheme == "https",
              let host = http.url?.host, http.statusCode == 200 else { return false }
        return ["github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com"].contains(host)
    }

    private static func read(_ path: String) async throws -> Data {
        guard let url = URL(string: path) else { throw URLError(.badURL) }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 20)
        request.setValue("CodexDock-macOS", forHTTPHeaderField: "User-Agent")
        request.setValue("no-cache", forHTTPHeaderField: "Cache-Control")
        let (bytes, response) = try await URLSession.shared.bytes(for: request)
        guard trusted(response) else { throw URLError(.badServerResponse) }
        let limit = Int(cd_manifest_limit())
        guard response.expectedContentLength <= limit else { throw URLError(.dataLengthExceedsMaximum) }
        var data = Data()
        for try await byte in bytes {
            guard data.count < limit else { throw URLError(.dataLengthExceedsMaximum) }
            data.append(byte)
        }
        return data
    }

    // Both manual and periodic checks use one anonymous, platform-specific request.
    static func latest(key: Data, load: (String) async throws -> Data = read) async throws -> Release {
        try Release.verified(try await load(feed), key: key)
    }

    static func package(_ release: Release, current: String) async throws -> MacUpdate {
        let version = release.version
        guard Release.valid(version) else { throw URLError(.badURL) }
        let path = web + "/download/v\(version)/\(Release.target)-\(version).zip"
        let key = try MacUpdate.publicKey(in: Bundle.main.bundleURL)
        let signature = try await read(path + ".sig")
        let checksum = try await read(path + ".sha256")
        guard signature == release.signature, checksum.count < 256, let url = URL(string: path) else {
            throw LaunchError(message: "未找到可验证的更新签名，请手动核对发布页。")
        }
        let request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 90)
        let (tmp, response) = try await URLSession.shared.download(for: request)
        defer { try? FileManager.default.removeItem(at: tmp) }
        guard trusted(response),
              let size = try tmp.resourceValues(forKeys: [.fileSizeKey]).fileSize, (1...Release.maxBytes).contains(size)
        else { throw URLError(.badServerResponse) }
        return try MacUpdate(version: version, current: current, zip: Data(contentsOf: tmp), checksum: checksum,
                             signature: signature, key: key)
    }
}

@MainActor
final class Updates: ObservableObject {
    static let shared = Updates()
    static let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
    @Published var message = ""
    @Published private(set) var release: Release?
    var tag: String? { release.map { "v" + $0.version } }
    @Published var busy = false
    private var lastCheck: Date?
    @Published private(set) var prepared: MacUpdate?
    private var installing = false

    func download() {
        guard !busy, let release else { return }
        busy = true
        Task {
            defer { busy = false }
            await prepare(release)
        }
    }

    private func prepare(_ release: Release) async {
        let version = release.version
        guard MacUpdate.validLocation(Bundle.main.bundleURL) else {
            message = "请先安装到可写的“应用程序”目录，或在发布页手动下载。"
            return
        }
        message = "正在下载并验证 \(version)…"
        Journal.shared.add("update-download", "start")
        do {
            prepared = try await ReleaseReader.package(release, current: Self.version)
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
        #if RECOVERY_TEST
        message = "切号测试版不参与正式版更新。"
        #else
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
                let key = try MacUpdate.publicKey(in: Bundle.main.bundleURL)
                let candidate = try await ReleaseReader.latest(key: key)
                let version = candidate.version
                Journal.shared.add("update-check")
                if candidate != release { prepared = nil }
                if Release.newer(version, than: Self.version) {
                    release = candidate
                    if prepared != nil {
                        message = "\(version) 已通过签名校验。"
                    } else if UserDefaults.standard.bool(forKey: "autoInstallMac") {
                        await prepare(candidate)
                    } else {
                        message = "发现新版 \(version)，可下载并验证签名。"
                    }
                } else {
                    release = nil
                    message = "已是最新版本。"
                }
            } catch let error as URLError {
                Journal.shared.add("update-check", "failed", error: error.localizedDescription)
                switch error.code {
                case .notConnectedToInternet: message = "当前离线，联网后可重新检查。"
                case .timedOut: message = "连接 GitHub 超时，可稍后再试或打开发布页。"
                default: message = "无法获取 Mac 更新清单，请稍后重试或查看发布页。"
                }
            } catch {
                Journal.shared.add("update-check", "failed", error: "格式")
                message = (error as? LaunchError)?.message ?? "无法读取版本信息，可在发布页查看。"
            }
        }
        #endif
    }
}

struct UpdateSettings: View {
    @ObservedObject var workspace: Workspace
    @Binding var autoCheck: Bool
    @Binding var autoInstall: Bool
    @State private var confirming = false
    @ObservedObject private var updates = Updates.shared

    var body: some View {
        HStack(spacing: 22) {
            DockLogo(size: 82)
            VStack(alignment: .leading, spacing: 12) {
                Text("CodexDock").font(.system(size: 24, weight: .bold))
                Text("macOS  ·  Apple Silicon  ·  v\(Updates.version)").foregroundStyle(DockInk.muted)
                if !updates.message.isEmpty {
                    Text(updates.message).foregroundStyle(DockInk.muted).font(.callout).fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 0)
            VStack(spacing: 6) {
                if updates.busy { ProgressView().controlSize(.small) }
                Button("检查更新") { updates.check() }.buttonStyle(DockButton(kind: .main, width: 123)).disabled(updates.busy)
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
            }
        }.padding(.leading, 34).padding(.trailing, 22).padding(.vertical, 16).frame(minHeight: 162).dockPanel()
            #if LAYOUT_TEST
            .background(LayoutProbe(name: "settings-panel-版本"))
            #endif
        SettingsPanel("更新偏好") {
            SettingsLine("自动检查新版本", "检查适用于当前平台的正式版。") {
                Toggle("自动检查新版本", isOn: $autoCheck).labelsHidden().onChange(of: autoCheck) {
                    if !autoCheck { autoInstall = false }
                }.help("启动时及每小时自动检查更新")
            }
            SettingsLine("自动下载并在退出时安装", "仅在下载完成并通过签名校验后安装。") {
                Toggle("自动下载并在退出时安装", isOn: $autoInstall).labelsHidden().disabled(!autoCheck)
                    .help("仅安装通过发布签名、版本和应用签名校验的 Apple Silicon 包。仍有任务时跳过。")
            }
        }
        SettingsPanel("帮助") {
            SettingsLine("使用手册", "查看账号、实例、代理及会话恢复的操作说明。") {
                Menu {
                    Link("macOS 使用指南", destination: URL(string: "https://github.com/Saksk-IT/CodexDock/blob/main/docs/macOS.md")!)
                    Link("项目与许可", destination: URL(string: "https://github.com/Saksk-IT/CodexDock")!)
                    let path = updates.tag.map { "/tag/" + $0 } ?? ""
                    Link("在 GitHub 查看发布与下载", destination: URL(string: ReleaseReader.web + path)!)
                } label: {
                    Text("打开手册").fontWeight(.semibold).foregroundStyle(DockInk.text).frame(width: 123, height: 35).dockPanel(8)
                }.menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
            }
        }
    }
}
