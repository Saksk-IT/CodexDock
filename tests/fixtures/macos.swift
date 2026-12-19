// A private, short-lived LaunchServices target. No real client or login is needed.
import AppKit

let app = NSApplication.shared
let environment = ProcessInfo.processInfo.environment
guard let home = environment["CODEX_HOME"],
      environment["CODEX_ELECTRON_USER_DATA_PATH"] == home + "/desktop",
      CommandLine.arguments.dropFirst().contains("--user-data-dir=" + home + "/desktop"),
      environment["SKYDIVE_SETTINGS_TOKEN"] == nil,
      environment["SKYDIVE_SETTINGS_SOCKET"] == nil,
      environment["ELECTRON_RUN_AS_NODE"] == nil else { exit(1) }

final class Delegate: NSObject, NSApplicationDelegate {
    let home: String

    init(home: String) {
        self.home = home
        super.init()
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        guard urls.count == 1, urls[0].scheme == "codex", urls[0].host == "threads",
              urls[0].path == "/new", let query = urls[0].query, query.hasPrefix("path="),
              let project = query.dropFirst(5).replacingOccurrences(of: "+", with: " ").removingPercentEncoding
        else { exit(2) }
        do {
            try project.write(toFile: home + "/project", atomically: true, encoding: .utf8)
        } catch { exit(3) }
    }
}

let delegate = Delegate(home: home)
app.delegate = delegate
try Data().write(to: URL(fileURLWithPath: home + "/received"))
Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { _ in
    if FileManager.default.fileExists(atPath: home + "/done") { app.terminate(nil) }
}
DispatchQueue.main.asyncAfter(deadline: .now() + 12) { app.terminate(nil) }
app.run()
