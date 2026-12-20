import Foundation

struct LaunchError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

@main
enum Upgrade {
    static func main() throws {
        let args = CommandLine.arguments
        let app = URL(fileURLWithPath: args[1]).appendingPathComponent("CodexDock.app")
        let old = args[3], next = args[4]
        let base = URL(fileURLWithPath: args[2]).appendingPathComponent("CodexDock-macos-arm64-\(next).zip")
        let key = try MacUpdate.publicKey(in: app)
        let update = try MacUpdate(version: next, current: old, zip: Data(contentsOf: base),
                                   checksum: Data(contentsOf: base.appendingPathExtension("sha256")),
                                   signature: Data(contentsOf: base.appendingPathExtension("sig")), key: key)
        let backup = try update.replace(app, current: old)
        try MacUpdate.validate(app, version: next, key: key)
        try MacUpdate.validate(backup.appendingPathComponent("CodexDock.app"), version: old, key: key)
        print("Verified upgrade \(old) → \(next) and retained previous copy")
    }
}
