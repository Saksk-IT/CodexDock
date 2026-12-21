import Foundation
import Security
import CryptoKit
import AppKit

// This store is separate from the app bundle, the managed instance homes
// and portable exports. Its security boundary is the macOS user account.
struct PrivateStore {
    let directory: URL
    private let files = FileManager.default
    private let problem = LaunchError(message: "无法安全读写本机私密资料，请检查目录权限。原资料已保留。")

    private func withDirectory<T>(_ work: (Int32) throws -> T) throws -> T {
        let parent = directory.deletingLastPathComponent()
        try files.createDirectory(at: parent, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        let base = open(parent.path, O_RDONLY | O_CLOEXEC | O_DIRECTORY | O_NOFOLLOW)
        guard base >= 0 else { throw problem }
        defer { close(base) }
        let name = directory.lastPathComponent
        guard mkdirat(base, name, 0o700) == 0 || errno == EEXIST else { throw problem }
        let fd = openat(base, name, O_RDONLY | O_CLOEXEC | O_DIRECTORY | O_NOFOLLOW)
        guard fd >= 0 else { throw problem }
        defer { close(fd) }
        var info = stat()
        guard fstat(fd, &info) == 0, info.st_uid == geteuid(), info.st_mode & 0o077 == 0,
              flock(fd, LOCK_EX) == 0 else { throw problem }
        defer { flock(fd, LOCK_UN) }
        return try work(fd)
    }

    func path(_ name: String) -> String {
        SHA256.hash(data: Data(name.utf8)).map { String(format: "%02x", $0) }.joined() + ".json"
    }

    private func read(_ name: String, in dir: Int32) throws -> Data? {
        let fd = openat(dir, name, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK)
        if fd < 0 && errno == ENOENT { return nil }
        guard fd >= 0 else { throw problem }
        defer { close(fd) }
        var info = stat()
        guard fstat(fd, &info) == 0, info.st_uid == geteuid(), info.st_mode & S_IFMT == S_IFREG,
              info.st_mode & 0o077 == 0, info.st_nlink == 1, (1...33_554_432).contains(info.st_size) else { throw problem }
        let handle = FileHandle(fileDescriptor: fd, closeOnDealloc: false)
        guard let data = try handle.read(upToCount: Int(info.st_size) + 1), data.count == info.st_size else { throw problem }
        return data
    }

    private func commit(_ data: Data, to name: String, in dir: Int32) throws {
        let tmp = UUID().uuidString
        let fd = openat(dir, tmp, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW, 0o600)
        guard fd >= 0 else { throw problem }
        defer { close(fd); unlinkat(dir, tmp, 0) }
        let handle = FileHandle(fileDescriptor: fd, closeOnDealloc: false)
        try handle.write(contentsOf: data)
        try handle.synchronize()
        guard renameat(dir, tmp, dir, name) == 0 else { throw problem }
    }

    func contains(_ name: String) -> Bool {
        files.fileExists(atPath: directory.appendingPathComponent(path(name)).path)
    }

    func get(_ name: String) throws -> Data? {
        try withDirectory { dir in try read(path(name), in: dir) }
    }

    func put(_ data: Data?, name: String, replace: Bool = true) throws {
        try withDirectory { dir in
            let file = path(name)
            var info = stat()
            let exists = fstatat(dir, file, &info, AT_SYMLINK_NOFOLLOW) == 0
            guard exists ? (info.st_mode & S_IFMT == S_IFREG && info.st_uid == geteuid() && info.st_nlink == 1) : (errno == ENOENT)
            else { throw problem }
            if exists && !replace { throw LaunchError(message: "本机已有资料，未覆盖。") }
            guard let data else {
                if exists && unlinkat(dir, file, 0) != 0 { throw problem }
                return
            }
            guard (1...33_554_432).contains(data.count) else { throw problem }
            try commit(data, to: file, in: dir)
        }
    }
}

enum LocalSecrets {
    enum Item: String { case recovery = "recovery-v1", nodes = "nodes-v1" }
    #if LAYOUT_TEST
    static let store = PrivateStore(directory: try! LayoutTest.testHome().appendingPathComponent("private-v1"))
    #else
    static let store = PrivateStore(directory: FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Application Support/CodexDock/private-v1", isDirectory: true))
    #endif

    // Never called by background refresh, startup, import, export or recovery.
    // A user-initiated migration can read one specific CodexDock entry only.
    private static func legacy(_ name: String) throws -> Data {
        #if LAYOUT_TEST
        throw LaunchError(message: "禁止测试程序访问真实钥匙串")
        #else
        let fields: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "io.github.saksk-it.CodexDock.private",
            kSecAttrAccount as String: name, kSecAttrSynchronizable as String: false,
            kSecReturnData as String: true, kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var result: CFTypeRef?
        guard SecItemCopyMatching(fields as CFDictionary, &result) == errSecSuccess, let data = result as? Data
        else { throw LaunchError(message: "没有找到旧资料或未获授权，原记录没有改动。") }
        return data
        #endif
    }

    static func migrate(_ item: Item) throws {
        let data = try legacy(item.rawValue)
        guard data.count == 32 else { throw LaunchError(message: "旧版设置密钥格式异常。") }
        let key = SymmetricKey(data: data)
        switch item {
        case .recovery: try RecoveryVault.migrate(using: key)
        case .nodes: try ProxyEngine.shared.migrate(using: key)
        }
    }

    static func legacyLogin(_ email: String) throws -> LoginFields {
        try JSONDecoder().decode(LoginFields.self, from: legacy(LoginFields.key(email)))
    }
}

struct LoginFields: Codable {
    var password = ""
    var seed = ""
    static func key(_ email: String) -> String {
        let normalized = email.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return "oauth-" + SHA256.hash(data: Data(normalized.utf8)).map { String(format: "%02x", $0) }.joined()
    }
    static func load(_ email: String) throws -> LoginFields? {
        guard let stored = try LocalSecrets.store.get(key(email)) else { return nil }
        return try JSONDecoder().decode(Self.self, from: stored)
    }
    func save(_ email: String) throws {
        guard email.contains("@"), !email.contains(" "), !email.contains("\n") else { throw LaunchError(message: "请填写完整邮箱。") }
        if !seed.isEmpty { _ = try code() }
        let data = password.isEmpty && seed.isEmpty ? nil : try JSONEncoder().encode(self)
        try LocalSecrets.store.put(data, name: Self.key(email))
    }

    // Imported backups are preserved byte-for-byte so a Windows export can be
    // completed on macOS even when its verifier key is not usable yet.  The
    // normal editor still validates Base32 through save(_:), and code() gives
    // the user a clear error when an invalid key is actually used.
    func saveImported(_ email: String) throws {
        guard email.contains("@"), !email.contains(" "), !email.contains("\n") else {
            throw LaunchError(message: "请填写完整邮箱。")
        }
        let data = password.isEmpty && seed.isEmpty ? nil : try JSONEncoder().encode(self)
        try LocalSecrets.store.put(data, name: Self.key(email))
    }

    func code(at date: Date = Date()) throws -> String {
        let alphabet = Array("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".utf8)
        let input = seed.utf8.filter { ![9, 10, 13, 32, 45].contains($0) }
        let invalid = LaunchError(message: "请填写有效的 Base32 验证器密钥。")
        guard !input.isEmpty, input.count <= 1024, date.timeIntervalSince1970 >= 0 else { throw invalid }
        var key = Data()
        var bits = 0, buffer = 0
        var ended = false
        for c in input {
            if c == 61 { ended = true; continue }
            let byte = (97...122).contains(c) ? c - 32 : c
            guard !ended, let value = alphabet.firstIndex(of: byte) else { throw invalid }
            buffer = (buffer << 5) | value
            bits += 5
            if bits >= 8 {
                bits -= 8
                key.append(UInt8(buffer >> bits))
                buffer &= (1 << bits) - 1
            }
        }
        guard !key.isEmpty, bits < 5, buffer == 0 else { throw invalid }
        var counter = (UInt64(date.timeIntervalSince1970) / 30).bigEndian
        let bytes = withUnsafeBytes(of: &counter) { Data($0) }
        let mac = Array(HMAC<Insecure.SHA1>.authenticationCode(for: bytes, using: SymmetricKey(data: key)))
        let i = Int(mac[19] & 15)
        let value = mac[i..<(i + 4)].reduce(UInt32(0)) { ($0 << 8) | UInt32($1) } & 0x7fffffff
        return String(format: "%06u", value % 1_000_000)
    }
}

@MainActor
final class LoginClipboard {
    private let board: NSPasteboard
    private var generation: Int?
    init(board: NSPasteboard = .general) { self.board = board }

    func copy(_ text: String, seconds: Int = 30) throws {
        guard !text.isEmpty else { throw LaunchError(message: "暂无可复制的内容。") }
        let entry = NSPasteboardItem()
        entry.setData(Data(), forType: .init("org.nspasteboard.ConcealedType"))
        entry.setData(Data(), forType: .init("org.nspasteboard.TransientType"))
        guard entry.setString(text, forType: .string) else { throw LaunchError(message: "内容无法复制。") }
        board.prepareForNewContents(with: .currentHostOnly)
        guard board.writeObjects([entry]) else { throw LaunchError(message: "剪贴板写入失败。") }
        let count = board.changeCount
        generation = count
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            if self?.generation == count { self?.clear() }
        }
    }
    func clear() {
        if board.changeCount == generation { board.clearContents() }
        generation = nil
    }
}
