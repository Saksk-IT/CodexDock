import CryptoKit
import CodexDockCore
import Darwin
import Foundation

// Only bytes which verify against the release key embedded in this application
// can reach ditto. GitHub's checksum and the bundle's ad hoc signature alone
// are insufficient as an update trust anchor.
struct MacUpdate {
    let version: String
    private let archive: Data
    private let key: Data

    static func publicKey(in app: URL) throws -> Data {
        let file = app.appendingPathComponent("Contents/Resources/update.pub")
        let raw = try String(contentsOf: file, encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines)
        guard let key = Data(base64Encoded: raw), key.count == 32 else {
            throw LaunchError(message: "应用内的更新公钥无效，请手动下载安装。")
        }
        return key
    }

    init(version: String, current: String, zip: Data, checksum: Data, signature: Data, key: Data) throws {
        guard Release.newer(version, than: current),
              zip.starts(with: [80, 75, 3, 4]), zip.count <= Release.maxBytes,
              signature.count == 64 else {
            throw LaunchError(message: "更新包大小、版本或签名格式无效。")
        }
        let hash = SHA256.hash(data: zip).map { String(format: "%02x", $0) }.joined()
        let name = "\(Release.target)-\(version).zip"
        guard String(data: checksum, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) == hash + "  " + name
        else { throw LaunchError(message: "更新包 SHA-256 校验未通过。") }
        let verifier = try Curve25519.Signing.PublicKey(rawRepresentation: key)
        guard let message = Release.message(version, size: zip.count, hash: hash),
              verifier.isValidSignature(signature, for: message) else {
            throw LaunchError(message: "更新包发布签名无效，已停止安装。")
        }
        self.version = version
        self.archive = zip
        self.key = key
    }

    private static func run(_ path: String, _ args: [String]) throws {
        let task = Process()
        task.executableURL = URL(fileURLWithPath: path)
        task.arguments = args
        task.standardOutput = FileHandle.nullDevice
        task.standardError = FileHandle.nullDevice
        try task.run()
        task.waitUntilExit()
        guard task.terminationStatus == 0 else { throw LaunchError(message: "无法解压或验证应用签名，已保留原版。") }
    }

    static func validate(_ app: URL, version: String, key: Data) throws {
        #if RECOVERY_TEST
        let identifier = "io.github.saksk-it.CodexDock.recoverytest"
        #else
        let identifier = "io.github.saksk-it.CodexDock"
        #endif
        let info = app.appendingPathComponent("Contents/Info.plist")
        let plist = try PropertyListSerialization.propertyList(from: Data(contentsOf: info), format: nil) as? [String: Any]
        guard try app.resourceValues(forKeys: [.isSymbolicLinkKey]).isSymbolicLink != true,
              plist?["CFBundleIdentifier"] as? String == identifier,
              plist?["CFBundleExecutable"] as? String == "CodexDock",
              plist?["CFBundleShortVersionString"] as? String == version,
              plist?["CFBundleVersion"] as? String == version,
              try Self.publicKey(in: app) == key else { throw LaunchError(message: "安装包标识、版本或更新公钥不匹配。") }
        try run("/usr/bin/codesign", ["--verify", "--deep", "--strict", app.path])
        for binary in ["MacOS/CodexDock", "Helpers/codexdock"] {
            let file = app.appendingPathComponent("Contents/" + binary)
            let handle = try FileHandle(forReadingFrom: file)
            defer { try? handle.close() }
            guard FileManager.default.isExecutableFile(atPath: file.path),
                  try handle.read(upToCount: 8) == Data([0xcf, 0xfa, 0xed, 0xfe, 12, 0, 0, 1])
            else { throw LaunchError(message: "需要 Apple Silicon 版本的工作台和启动助手。") }
        }
    }

    static func validLocation(_ app: URL) -> Bool {
        let folder = app.deletingLastPathComponent()
        let user = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Applications")
        return app.lastPathComponent == "CodexDock.app" &&
            ["/Applications", user.path].contains(folder.path) &&
            app.standardizedFileURL.path == app.resolvingSymlinksInPath().path &&
            FileManager.default.isWritableFile(atPath: folder.path) &&
            FileManager.default.isWritableFile(atPath: app.path)
    }

    func extract(into staging: URL) throws -> URL {
        let zip = staging.appendingPathComponent("update.zip")
        try archive.write(to: zip, options: .withoutOverwriting)
        try Self.run("/usr/bin/ditto", ["-x", "-k", zip.path, staging.path])
        let app = staging.appendingPathComponent("CodexDock.app")
        try Self.validate(app, version: version, key: key)
        return app
    }

    static func exchange(_ first: URL, _ second: URL) throws {
        guard renamex_np(first.path, second.path, UInt32(RENAME_SWAP)) == 0 else {
            throw LaunchError(message: "无法替换应用，请核对“App 管理”权限或手动安装。")
        }
    }

    // Re-read the installed bundle on disk. A second running copy may have
    // updated it already. Always exchange within the same volume, never unlink it.
    func install(current: String) throws {
        let app = Bundle.main.bundleURL
        guard Self.validLocation(app) else {
            throw LaunchError(message: "请将 CodexDock 放在可写的“应用程序”目录，或手动替换应用。")
        }
        let backup = try replace(app, current: current)
        // If Trash is unavailable, retain the old copy in the private sibling directory.
        try? FileManager.default.trashItem(at: backup, resultingItemURL: nil)
    }

    func replace(_ app: URL, current: String) throws -> URL {
        guard Release.newer(version, than: current) else {
            throw LaunchError(message: "已安装相同或更新版本，已停止替换。")
        }
        let fm = FileManager.default
        let parent = app.deletingLastPathComponent()
        let stage = parent.appendingPathComponent(".codexdock-update-" + UUID().uuidString, isDirectory: true)
        try fm.createDirectory(at: stage, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        var exchanged = false
        defer { if !exchanged { try? fm.removeItem(at: stage) } }
        let replacement = try extract(into: stage)
        try Self.validate(app, version: current, key: key)
        try Self.exchange(app, replacement)
        exchanged = true
        do {
            try Self.validate(app, version: version, key: key)
        } catch {
            try Self.exchange(app, replacement)
            exchanged = false
            throw error
        }
        try? fm.removeItem(at: stage.appendingPathComponent("update.zip"))
        return stage
    }
}
