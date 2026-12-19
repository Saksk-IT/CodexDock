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

try Data().write(to: URL(fileURLWithPath: home + "/received"))
Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { _ in
    if FileManager.default.fileExists(atPath: home + "/done") { app.terminate(nil) }
}
DispatchQueue.main.asyncAfter(deadline: .now() + 12) { app.terminate(nil) }
app.run()
