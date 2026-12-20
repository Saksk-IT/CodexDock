import Foundation
import Security
import CryptoKit
import AppKit

// Only the two settings encryption keys live for the app's lifetime. Never
// cache account passwords, TOTP seeds or the user's macOS password here.
final class SettingsKeys: @unchecked Sendable {
    enum Item: String { case recovery = "recovery-v1", nodes = "nodes-v1" }
    private let lock = NSLock()
    private var keys: [Item: SymmetricKey] = [:]
    private var declined = Set<Item>()

    func access(_ item: Item, read: () throws -> SymmetricKey) throws -> SymmetricKey {
        lock.lock()
        defer { lock.unlock() }
        if let key = keys[item] { return key }
        guard !declined.contains(item) else {
            throw LaunchError(message: "钥匙串访问已暂停。请在设置 → 常规中点“重试钥匙串访问”。")
        }
        do {
            let key = try read()
            keys[item] = key
            return key
        } catch {
            declined.insert(item)
            throw error
        }
    }

    func allowRetry() {
        lock.lock()
        defer { lock.unlock() }
        declined.removeAll()
    }
}

enum LocalSecrets {
    static let settings = SettingsKeys()
    private static func query(_ account: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "io.github.saksk-it.CodexDock.private",
         kSecAttrAccount as String: account,
         kSecAttrSynchronizable as String: false]
    }
    static func get(_ name: String) throws -> Data? {
        var fields = query(name)
        fields[kSecReturnData as String] = true
        fields[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(fields as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else {
            throw LaunchError(message: "无法读取本机钥匙串，请解锁后允许访问。")
        }
        return data
    }
    static func put(_ value: Data?, name: String) throws {
        var fields = query(name)
        guard let value else {
            let result = SecItemDelete(fields as CFDictionary)
            guard result == errSecSuccess || result == errSecItemNotFound else {
                throw LaunchError(message: "无法删除钥匙串记录。")
            }
            return
        }
        let change = [kSecValueData as String: value]
        var status = SecItemUpdate(fields as CFDictionary, change as CFDictionary)
        if status == errSecItemNotFound {
            fields[kSecValueData as String] = value
            status = SecItemAdd(fields as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw LaunchError(message: "无法保存到本机钥匙串。") }
    }

    static func key(_ item: SettingsKeys.Item, create: Bool) throws -> SymmetricKey {
        try settings.access(item) {
            let name = item.rawValue
            if let data = try get(name) {
                guard data.count == 32 else { throw LaunchError(message: "钥匙串密钥格式异常，已保留原记录。") }
                return SymmetricKey(data: data)
            }
            guard create else { throw LaunchError(message: "钥匙串中缺少解密密钥，原文件已保留。") }
            let key = SymmetricKey(size: .bits256)
            var fields = query(name)
            fields[kSecValueData as String] = key.withUnsafeBytes { Data($0) }
            fields[kSecAttrLabel as String] = item == .recovery ? "CodexDock 续跑设置" : "CodexDock 代理节点"
            // Another process may have added its own key after our lookup.
            guard SecItemAdd(fields as CFDictionary, nil) == errSecSuccess else {
                throw LaunchError(message: "无法新建设置密钥，请在设置中重试钥匙串访问。")
            }
            return key
        }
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
        guard let stored = try LocalSecrets.get(key(email)) else { return nil }
        return try JSONDecoder().decode(Self.self, from: stored)
    }
    func save(_ email: String) throws {
        guard email.contains("@"), !email.contains(" "), !email.contains("\n") else { throw LaunchError(message: "请填写完整邮箱。") }
        if !seed.isEmpty { _ = try code() }
        let data = password.isEmpty && seed.isEmpty ? nil : try JSONEncoder().encode(self)
        try LocalSecrets.put(data, name: Self.key(email))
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
        try LocalSecrets.put(data, name: Self.key(email))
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
