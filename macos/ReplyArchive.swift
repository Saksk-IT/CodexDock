import Foundation

// Opt-in, one private file. Never persist job inputs, credentials or diagnostics.
struct ReplyArchive {
    let directory: URL
    private var file: URL { directory.appendingPathComponent("task-replies.json") }
    private let manager = FileManager.default
    private let limit = 4 * 1024 * 1024

    init(directory: URL? = nil) {
        self.directory = directory ?? FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/CodexDock", isDirectory: true)
    }

    private func checkDirectory() throws {
        try manager.createDirectory(at: directory, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        let kind = try manager.attributesOfItem(atPath: directory.path)[.type] as? FileAttributeType
        guard kind == .typeDirectory else { throw CocoaError(.fileReadNoPermission) }
    }

    private func attributes() throws -> [FileAttributeKey: Any]? {
        try checkDirectory()
        do {
            let attributes = try manager.attributesOfItem(atPath: file.path)
            guard (attributes[.type] as? FileAttributeType) == .typeRegular,
                  (attributes[.referenceCount] as? NSNumber)?.intValue == 1 else {
                throw CocoaError(.fileReadNoPermission)
            }
            return attributes
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile || error.code == .fileNoSuchFile {
            return nil
        }
    }

    func read() throws -> [Activity] {
        guard let attrs = try attributes() else { return [] }
        guard let bytes = (attrs[.size] as? NSNumber)?.intValue, bytes <= limit else {
            throw CocoaError(.fileReadTooLarge)
        }
        let items = try JSONDecoder().decode([Activity].self, from: Data(contentsOf: file))
        return Array(items.filter { $0.reply != nil }.prefix(100))
    }

    func save(_ events: [Activity]) throws {
        var bytes = Data([91])
        let encoder = JSONEncoder()
        for event in events.filter({ $0.reply != nil }).prefix(100) {
            let data = try encoder.encode(event)
            if bytes.count + data.count + 2 > limit { break }
            if bytes.count > 1 { bytes.append(44) }
            bytes.append(data)
        }
        if bytes.count == 1 { try clear(); return }
        bytes.append(93)
        let prior = try attributes()
        let temp = directory.appendingPathComponent(".replies-\(UUID().uuidString)")
        guard manager.createFile(atPath: temp.path, contents: bytes, attributes: [.posixPermissions: 0o600]) else {
            throw CocoaError(.fileWriteNoPermission)
        }
        defer { try? manager.removeItem(at: temp) }
        if prior == nil {
            try manager.moveItem(at: temp, to: file)
        } else {
            _ = try manager.replaceItemAt(file, withItemAt: temp, options: .usingNewMetadataOnly)
        }
    }

    func clear() throws {
        if try attributes() != nil { try manager.removeItem(at: file) }
    }
}
