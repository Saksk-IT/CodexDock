import AppKit
import Combine
import Foundation

struct Instance: Identifiable, Decodable {
    let id: String
    let name: String
    let project: String?
    let home: String
    let workdir: String
    let pid: Int32?
}

struct Snapshot: Decodable {
    let instances: [Instance]
    let desktop: String?
    let desktopError: String?
    let cli: String?
    let cliError: String?
}

struct LaunchError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

enum Runtime {
    // This also works if Finder moved the bundle or translocated a downloaded app.
    static func call(_ arguments: [String]) throws -> Data {
        let task = Process()
        task.executableURL = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/codexdock")
        task.arguments = arguments
        var environment = ProcessInfo.processInfo.environment
        for key in ["CODEXDOCK_DESKTOP", "CODEXDOCK_CLI"] {
            if let path = UserDefaults.standard.string(forKey: key), !path.isEmpty {
                environment[key] = path
            }
        }
        task.environment = environment
        let pipe = Pipe()
        task.standardOutput = pipe
        task.standardError = pipe
        try task.run()
        let bytes = pipe.fileHandleForReading.readDataToEndOfFile()
        task.waitUntilExit()
        guard task.terminationStatus == 0 else {
            let message = String(decoding: bytes, as: UTF8.self)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            throw LaunchError(message: message.isEmpty ? "操作未完成，请刷新后重试。" : message)
        }
        return bytes
    }

    static func read() throws -> Snapshot {
        try JSONDecoder().decode(Snapshot.self, from: call(["list"]))
    }
}

@MainActor
final class Workspace: ObservableObject {
    @Published var state: Snapshot?
    @Published var selection: String?
    @Published var busy = false
    @Published var error: String?

    var current: Instance? { state?.instances.first { $0.id == selection } }

    func run(_ arguments: [String] = []) {
        guard !busy else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                let (result, snapshot) = try await Task.detached(priority: .userInitiated) {
                    let result = arguments.isEmpty ? Data() : try Runtime.call(arguments)
                    return (result, try Runtime.read())
                }.value
                state = snapshot
                if arguments.first == "create" {
                    selection = String(decoding: result, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
                }
                if current == nil { selection = snapshot.instances.first?.id }
            } catch {
                self.error = error.localizedDescription
            }
        }
    }

    func openDesktop(_ item: Instance) {
        guard let pid = item.pid else {
            run(["desktop", item.id])
            return
        }
        // Re-read the profile before focusing. An old PID can belong to another window.
        guard !busy else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                let snapshot = try await Task.detached { try Runtime.read() }.value
                state = snapshot
                guard snapshot.instances.contains(where: { $0.id == item.id && $0.pid == pid }),
                      let app = NSRunningApplication(processIdentifier: pid),
                      app.bundleIdentifier == "com.openai.codex",
                      app.bundleURL?.resolvingSymlinksInPath().path == snapshot.desktop,
                      app.activate(options: [.activateAllWindows]) else {
                    throw LaunchError(message: "窗口已退出或发生变化，请重新选择实例。")
                }
            } catch {
                self.error = error.localizedDescription
            }
        }
    }
}
