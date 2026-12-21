import Foundation
import CryptoKit

struct ProxyNode: Codable, Identifiable {
    let id: String
    let name: String
    let kind: String
    var configuration: Data?
    var sealed: Data?
    var route: String { "node:" + id }
}

struct EngineStatus {
    var nodes = [ProxyNode]()
    var ports = [String: Int]()
    var installed = false
}

// Only the keeper of the pipe can keep a worker alive. The Rust child verifies
// the selected executable again, filters the node and verifies the listening PID.
final class ProxyEngine: @unchecked Sendable {
    static let shared = ProxyEngine()
    static let version = "1.19.33"
    static let download = URL(string: "https://github.com/MetaCubeX/mihomo/releases/download/v1.19.33/mihomo-darwin-arm64-v1.19.33.gz")!
    static let compressed = "060b64b0f2c9a310831db0fe4adb2878de67bfa606c311813c1f13966aa504b6"
    static let executable = "f3e8ae41397c08cbf900ce1f7c8a168285d29954e9bca5d84d69a2b2561adfe9"
    private struct Worker {
        let process: Process
        let pipe: FileHandle
        let port: Int
    }
    private let lock = NSLock()
    private var workers = [String: Worker]()
    private let files = FileManager.default
    #if LAYOUT_TEST
    private let root = try! LayoutTest.testHome().appendingPathComponent("proxy-engine")
    #else
    private let root = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/CodexDock/proxy-engine", isDirectory: true)
    #endif
    private var binary: URL { root.appendingPathComponent("mihomo") }
    private var catalog: URL { root.appendingPathComponent("nodes.json") }
    static func label(_ value: String) -> String {
        guard value.hasPrefix("node:") else { return value }
        return UserDefaults.standard.string(forKey: "node-name-" + value) ?? "本机节点"
    }

    private func prepare() throws {
        try files.createDirectory(at: root, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        for dir in [root.deletingLastPathComponent(), root] {
            let attrs = try files.attributesOfItem(atPath: dir.path)
            guard (attrs[.type] as? FileAttributeType) == .typeDirectory else {
                throw LaunchError(message: "内核目录被重定向。")
            }
        }
    }

    static func digest(_ data: Data) -> String {
        SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }

    private func nodes() throws -> [ProxyNode] {
        if let bytes = try LocalSecrets.store.get("proxy-nodes") { return try JSONDecoder().decode([ProxyNode].self, from: bytes) }
        guard files.fileExists(atPath: catalog.path) else { return [] }
        let attrs = try files.attributesOfItem(atPath: catalog.path)
        guard attrs[.type] as? FileAttributeType == .typeRegular, (attrs[.size] as? NSNumber)?.intValue ?? Int.max <= 32 * 1024 * 1024 else {
            throw LaunchError(message: "节点库无效，已保留原文件。")
        }
        return try JSONDecoder().decode([ProxyNode].self, from: Data(contentsOf: catalog))
    }

    private func save(_ nodes: [ProxyNode]) throws {
        let bytes = try JSONEncoder().encode(nodes)
        guard nodes.count <= 5000, bytes.count <= 32 * 1024 * 1024 else {
            throw LaunchError(message: "节点库超过 5000 条或 32 MB。")
        }
        try LocalSecrets.store.put(bytes, name: "proxy-nodes")
    }

    func migrate(using key: SymmetricKey) throws {
        lock.lock()
        defer { lock.unlock() }
        var items = try nodes()
        let pending = items.indices.filter { items[$0].configuration == nil }
        guard !pending.isEmpty else { throw LaunchError(message: "没有需要迁移的旧版代理节点。") }
        for i in pending {
            guard let sealed = items[i].sealed else { throw LaunchError(message: "旧版节点记录不完整。") }
            items[i].configuration = try AES.GCM.open(AES.GCM.SealedBox(combined: sealed), using: key,
                                                     authenticating: Data(items[i].id.utf8))
            items[i].sealed = nil
        }
        try save(items)
    }

    func status() throws -> EngineStatus {
        lock.lock()
        defer { lock.unlock() }
        try prepare()
        let ports = workers.compactMapValues { $0.process.isRunning ? $0.port : nil }
        return EngineStatus(nodes: try nodes(), ports: ports, installed: files.isExecutableFile(atPath: binary.path))
    }

    func install(_ url: URL) throws {
        let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize
        guard size == 20784157, Self.digest(try Data(contentsOf: url)) == Self.compressed else {
            throw LaunchError(message: "压缩包与官方 v1.19.33 Apple Silicon 版本不符。")
        }
        lock.lock()
        defer { lock.unlock() }
        try prepare()
        let task = Process(), output = Pipe()
        task.executableURL = URL(fileURLWithPath: "/usr/bin/gzip")
        task.arguments = ["-dc", url.path]
        task.standardOutput = output
        task.standardError = FileHandle.nullDevice
        task.environment = [:]
        try task.run()
        let data = output.fileHandleForReading.readDataToEndOfFile()
        task.waitUntilExit()
        guard task.terminationStatus == 0, data.count == 56810034, Self.digest(data) == Self.executable else {
            throw LaunchError(message: "解压后的内核校验失败。")
        }
        try data.write(to: binary, options: .atomic)
        try files.setAttributes([.posixPermissions: 0o700], ofItemAtPath: binary.path)
    }

    func addNodes(_ url: URL) throws -> String {
        let input = try JSONEncoder().encode(["path": url.path])
        let response = try Runtime.call(["node-import"], input: input)
        guard let list = try JSONSerialization.jsonObject(with: response) as? [String: Any],
              let rows = list["nodes"] as? [[String: Any]], let skipped = list["skipped"] as? Int else {
            throw LaunchError(message: "无法读取节点列表。")
        }
        lock.lock()
        defer { lock.unlock() }
        try prepare()
        var items = try nodes()
        var names = Set(items.map(\.name))
        var added = 0
        for row in rows {
            guard let name = row["name"] as? String, let kind = row["kind"] as? String, let value = row["value"],
                  names.insert(name).inserted else { continue }
            let id = UUID().uuidString.lowercased()
            let bytes = try JSONSerialization.data(withJSONObject: ["value": value])
            items.append(ProxyNode(id: id, name: name, kind: kind, configuration: bytes))
            added += 1
        }
        try save(items)
        for item in items { UserDefaults.standard.set(item.name, forKey: "node-name-" + item.route) }
        return "已导入 \(added) 个，跳过 \(skipped + rows.count - added) 个重复或不支持的节点。"
    }

    func remove(_ node: ProxyNode) throws {
        lock.lock()
        defer { lock.unlock() }
        let all = try Runtime.read().records
        guard !all.contains(where: { $0.options.proxy == node.route || $0.options.taskProxy == node.route }),
              workers[node.id]?.process.isRunning != true else {
            throw LaunchError(message: "请先解除所有分配、关闭使用该节点的客户端并停止内核。")
        }
        try save(try nodes().filter { $0.id != node.id })
        UserDefaults.standard.removeObject(forKey: "node-name-" + node.route)
    }

    func stop(_ id: String? = nil) {
        lock.lock()
        defer { lock.unlock() }
        for key in Array(workers.keys) where id == nil || id == key {
            try? workers.removeValue(forKey: key)?.pipe.close()
        }
    }

    func start(_ id: String) throws -> Int {
        lock.lock()
        defer { lock.unlock() }
        if let worker = workers[id], worker.process.isRunning { return worker.port }
        try prepare()
        guard let node = try nodes().first(where: { $0.id == id }) else {
            throw LaunchError(message: "已分配的节点不存在，请重新选择。")
        }
        guard let opened = node.configuration else {
            throw LaunchError(message: "请在设置 → 常规中导入旧版代理设置。")
        }
        let process = Process(), pipe = Pipe(), response = Pipe(), errors = Pipe()
        process.executableURL = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/codexdock")
        process.arguments = ["node-run"]
        process.standardInput = pipe
        process.standardOutput = response
        process.standardError = errors
        try process.run()
        let handle = pipe.fileHandleForWriting
        do {
            try handle.write(contentsOf: opened + Data([10]))
            var line = Data()
            while let b = try response.fileHandleForReading.read(upToCount: 1)?.first, b != 10, line.count < 6 { line.append(b) }
            guard let port = Int(String(decoding: line, as: UTF8.self)), (1024...65535).contains(port), process.isRunning else {
                try? handle.close()
                let reason = errors.fileHandleForReading.readDataToEndOfFile()
                throw LaunchError(message: reason.isEmpty ? "内核未能启动。" : String(decoding: reason.prefix(300), as: UTF8.self))
            }
            workers[id] = Worker(process: process, pipe: handle, port: port)
            return port
        } catch { try? handle.close(); throw error }
    }

    func connection(_ arguments: [String], environment: inout [String: String]) throws -> String {
        guard arguments.count >= 2, let action = arguments.first, UUID(uuidString: arguments[1]) != nil else { return "" }
        let client = ["desktop", "desktop-bound", "continue-turn", "pause-turn"].contains(action) || action.hasPrefix("terminal")
        let probe = ["proxy-ip", "check-proxy"].contains(action)
        guard client || probe || ["threads","turns","inspect","authorize","web-login","test","wake","account","redeem","watch-turn"].contains(action) else { return "" }
        let response = try Runtime.call(["route", arguments[1]])
        let routes = try JSONDecoder().decode([String: String].self, from: response)
        let slot = client || (probe && arguments.last != "task") ? "client" : "task"
        guard let value = routes[slot] else { throw LaunchError(message: "无法读取代理分配。") }
        if value.hasPrefix("node:") {
            let id = String(value.dropFirst(5)).lowercased()
            guard UUID(uuidString: id) != nil else { throw LaunchError(message: "节点编号无效。") }
            let port = try start(id)
            environment["CODEXDOCK_NODE_" + id.replacingOccurrences(of: "-", with: "")] = String(port)
            return "127.0.0.1:\(port)"
        }
        return value
    }
}
