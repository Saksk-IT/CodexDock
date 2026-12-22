import AppKit
import CFNetwork
import Combine
import Foundation
import UserNotifications

struct Options: Codable {
    var group = ""
    var note = ""
    var tags: [String] = []
    var proxy = ""
    var taskProxy = ""
    var favorite = false
    var flagged = false
    var archived = false

    var route: String {
        switch proxy {
        case "": return "跟随系统"
        case "direct": return "直连"
        default: return ProxyEngine.label(proxy)
        }
    }

    var taskRoute: String {
        switch taskProxy {
        case "": return "跟随客户端"
        case "direct": return "直连"
        default: return ProxyEngine.label(taskProxy)
        }
    }
}

struct DesktopNetwork: Decodable {
    let pid: Int32
    let started: UInt64
    let proxy: String

    func matches(_ item: Instance) -> Bool { pid == item.pid && started == item.started }
}

struct Instance: Identifiable, Decodable {
    let id: String
    let name: String
    let project: String?
    let home: String
    let workdir: String
    let pid: Int32?
    let options: Options
    let hasLogin: Bool
    var isAccount: Bool?
    var ownerId: String?
    var accountId: String?
    var email: String?
    var binding: String?
    var legacyHome: Bool?
    var started: UInt64?
    var linkedID: String? { ownerId ?? accountId }
    var prefersTerminal: Bool { UserDefaults.standard.bool(forKey: "terminalLaunch." + id) }
    var libraryID: String? { isAccount == true ? id : accountId }
}

struct Snapshot: Decodable {
    let instances: [Instance]
    let desktop: String?
    let desktopError: String?
    let cli: String?
    let cliError: String?
    let models: [String]
    let efforts: [String]
    var library: [Instance] = []
    var records: [Instance] { instances + library }
}

struct Limits: Decodable {
    let short, week: Double?
    let shortReset, weekReset: Double?
    let allowed: Bool?
    let credits: Int?
    let expiry: Double?
    var accountId: String?
}

// Only for the library after a failed identity check. Never pass a historical
// reading to the scheduler, switch picker, authorization checks or recovery.
struct LastQuotaReading {
    let binding: String
    let updated: Double
    let short, week, sky: Double?
    var caption: String {
        "上次 " + Date(timeIntervalSince1970: updated).formatted(.dateTime.month(.twoDigits).day(.twoDigits).hour(.twoDigits(amPM: .omitted)).minute(.twoDigits))
    }
}

struct SkydiveQuota: Decodable {
    struct Trial: Decodable {
        let remaining: Double
        let exhausted: Bool
        let minutes: Int
        let resetAt: Double?
        let willReset: Bool?
    }

    let endsAt: Double
    let trial: Trial?
}

struct UsageDay: Decodable {
    let date: String
    let tokens: Int
}

struct Account: Decodable {
    let email: String
    let plan, workspace: String?
    let updated: Double
    let limits: Limits?
    let warning, message, reply: String?
    var daily: [UsageDay]?
    var binding: String?
    var loginKey: String?
    var userId: String?
    var skydive: SkydiveQuota?
    var bridgeCompatible: Bool?
    var activeQuitCompatible: Bool?
    var bridge: RecoveryBridge?

    var identity: [String: String] {
        var fields = ["email": email]
        fields["workspace"] = workspace
        fields["userId"] = userId
        fields["accountId"] = limits?.accountId
        return fields
    }
}

struct Session: Identifiable, Decodable {
    let id, title: String
    let cwd, status: String?
    let updated: Double?
    var waiting: Bool?
}

struct History: Decodable {
    var threads: [Session]
    let cursor: String?
}

struct QueuedTask: Identifiable {
    let id: String
    let action: String
    let parameters: [String: String]
    var automatic = false
    var runID = UUID()
    var ordinal = 0
    var total = 1
    var label = ""
    var accountID: String?
    var quotaReceived: ((Account) -> Void)?
}

struct Activity: Identifiable, Codable {
    var id = UUID()
    var date = Date()
    let name, title, message: String
    var failed = false
    var reply: String?
    var details: String?
    var runID: UUID?
    var ordinal: Int?
    var total: Int?
    var wasCancelled: Bool?
    var accountID: String?
    var isTest: Bool { title == "账号测智" }

    func matches(_ search: String, filter: Int) -> Bool {
        if filter == 1 && reply == nil { return false }
        if filter == 2 && !failed { return false }
        return search.isEmpty || [name, title, details ?? "", message, reply ?? ""]
            .contains { $0.localizedCaseInsensitiveContains(search) }
    }

    static func terminal(_ arguments: [String], in state: Snapshot?, failure: String? = nil) -> Activity? {
        guard arguments.count > 1, let item = state?.instances.first(where: { $0.id == arguments[1] }) else { return nil }
        let title: String
        switch arguments[0] {
        case "terminal": title = "启动 CLI"
        case "terminal-login": title = "终端登录"
        case "terminal-logout": title = "终端退出登录"
        case "terminal-resume", "terminal-resume-here": title = "恢复会话"
        default: return nil
        }
        return Activity(name: item.name, title: title, message: failure ?? "已请求打开终端，请在终端查看结果。",
                        failed: failure != nil)
    }
}

struct LaunchError: LocalizedError {
    let message: String
    var reason: String { SharedCore.journalCategory(message) }
    var errorDescription: String? {
        guard message.hasPrefix("["), let end = message.firstIndex(of: "]"), reason != "unknown" else { return message }
        return String(message[message.index(after: end)...]).trimmingCharacters(in: .whitespaces)
    }
}

// Closing stdin cancels the helper. A native observer leaves the desktop turn running.
final class JobControl: @unchecked Sendable {
    private let lock = NSLock()
    private var file: FileHandle?
    private var cancelled = false

    func attach(_ handle: FileHandle) throws {
        lock.lock()
        defer { lock.unlock() }
        if cancelled { try handle.close(); throw LaunchError(message: "已取消任务") }
        file = handle
    }

    func sendCallback(_ url: URL) throws {
        lock.lock()
        defer { lock.unlock() }
        guard !cancelled, let file else { throw CancellationError() }
        try file.write(contentsOf: Data((url.absoluteString + "\n").utf8))
    }

    func cancel() {
        lock.lock()
        defer { lock.unlock() }
        cancelled = true
        try? file?.close()
        file = nil
    }
}

enum Runtime {
    // Finder launches do not normally inherit HTTPS_PROXY. Ask the system for
    // this host only. The helper gives the account's task route precedence.
    private static func skydiveProxy() -> String? {
        guard let url = URL(string: "https://chatgpt.com"),
              let settings = CFNetworkCopySystemProxySettings()?.takeRetainedValue(),
              let proxies = CFNetworkCopyProxiesForURL(url as CFURL, settings).takeRetainedValue() as? [[String: Any]],
              let first = proxies.first, let type = first[kCFProxyTypeKey as String] as? String,
              type == kCFProxyTypeHTTPS as String || type == kCFProxyTypeHTTP as String,
              let host = first[kCFProxyHostNameKey as String] as? String,
              let port = first[kCFProxyPortNumberKey as String] as? Int, (1...65535).contains(port) else { return nil }
        var proxy = URLComponents()
        proxy.scheme = "http"
        proxy.host = host
        proxy.port = port
        return proxy.string
    }

    static func displayError(_ diagnostics: String) -> String {
        let summary = diagnostics.components(separatedBy: "\nCaused by:").first ?? diagnostics
        let text = summary.trimmingCharacters(in: .whitespacesAndNewlines)
        let message = text.hasPrefix("Error: ") ? String(text.dropFirst(7)) : text
        return message.isEmpty ? "操作未完成，请刷新后重试。" : message
    }

    static func loginURL(_ bytes: Data) throws -> URL {
        let fields = try JSONDecoder().decode([String: String].self, from: bytes)
        guard let link = fields["browser"], let url = URL(string: link),
              url.scheme == "https", ["auth.openai.com", "chatgpt.com"].contains(url.host ?? ""),
              url.user == nil, url.password == nil, url.port == nil else {
            throw LaunchError(message: "无法验证 ChatGPT 授权链接。")
        }
        return url
    }

    // Pass account identities, file selections and notes over stdin, never in argv.
    static func call(_ arguments: [String], input: Data? = nil, control: JobControl? = nil,
                     progress: ((String) -> Void)? = nil,
                     onLogin: ((URL, String) throws -> Void)? = nil) throws -> Data {
        try Journal.shared.measure(arguments.first ?? "task", profile: arguments.dropFirst().first) {
            try invoke(arguments, input: input, control: control, progress: progress, onLogin: onLogin)
        }
    }

    private static func invoke(_ arguments: [String], input: Data?, control: JobControl?,
                               progress: ((String) -> Void)?,
                               onLogin: ((URL, String) throws -> Void)?) throws -> Data {
        let limit = ["import", "export"].contains(arguments.first) ? 32 * 1024 * 1024 : 256 * 1024
        guard (input?.count ?? 0) + (control == nil ? 0 : 1) < limit else {
            throw LaunchError(message: "操作内容过长，请分批提交。")
        }
        let task = Process()
        task.executableURL = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/codexdock")
        task.arguments = arguments
        var environment = ProcessInfo.processInfo.environment
        for key in environment.keys.filter({ $0.hasPrefix("CODEXDOCK_NODE_") }) { environment[key] = nil }
        let route = try ProxyEngine.shared.connection(arguments, environment: &environment)
        if let action = arguments.first, ["account", "test", "wake", "redeem", "authorize", "web-login"].contains(action) {
            environment["CODEXDOCK_SKYDIVE_PROXY"] = skydiveProxy()
        }
        for key in ["CODEXDOCK_DESKTOP", "CODEXDOCK_CLI"] {
            if let path = UserDefaults.standard.string(forKey: key), !path.isEmpty {
                environment[key] = path
            }
        }
        environment["CODEXDOCK_JOB"] = control == nil ? nil : "1"
        environment["CODEXDOCK_LAUNCH_RECEIPT"] = ["desktop", "desktop-bound"].contains(arguments.first ?? "") ? "1" : nil
        environment["CODEXDOCK_NATIVE"] = nil
        if let action = arguments.first, ["desktop", "desktop-bound"].contains(action), arguments.count == 2,
           let plan = try? RecoveryPlan.load(arguments[1]), plan.options.mode.sends {
            environment["CODEXDOCK_NATIVE"] = "1"
        }
        #if LAYOUT_TEST
        let testHome = try LayoutTest.testHome()
        let mock = testHome.appendingPathComponent("simulate-recovery.py")
        if FileManager.default.fileExists(atPath: mock.path) {
            task.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
            task.arguments = [mock.path] + arguments
        }
        environment["HOME"] = testHome.path
        environment["CODEXDOCK_DESKTOP"] = testHome.appendingPathComponent("absent.app").path
        environment["CODEXDOCK_CLI"] = testHome.appendingPathComponent("absent-cli").path
        #endif
        task.environment = environment
        let pipe = Pipe(), errors = Pipe(), request = Pipe()
        task.standardOutput = pipe
        task.standardError = errors
        task.standardInput = request
        try task.run()
        if let input { try request.fileHandleForWriting.write(contentsOf: input) }
        defer { control?.cancel() }
        if let control {
            try request.fileHandleForWriting.write(contentsOf: Data([10]))
            try control.attach(request.fileHandleForWriting)
        } else {
            try request.fileHandleForWriting.close()
        }
        if arguments.first == "authorize" || arguments.first == "web-login" {
            var line = Data()
            while let byte = try pipe.fileHandleForReading.read(upToCount: 1)?.first, byte != 10 {
                line.append(byte)
                if line.count > 32_768 { throw LaunchError(message: "授权请求过长。") }
            }
            if !line.isEmpty {
                let url = try loginURL(line)
                if let onLogin { try onLogin(url, route) }
                else {
                    let opened = DispatchQueue.main.sync { NSWorkspace.shared.open(url) }
                    guard opened else { throw LaunchError(message: "无法打开默认浏览器。") }
                }
            }
        }
        var bytes = Data()
        if let progress, arguments.first == "continue-turn" {
            while let byte = try pipe.fileHandleForReading.read(upToCount: 1)?.first {
                if byte == 10, let event = try? JSONDecoder().decode([String: String].self, from: bytes),
                   let phase = event["phase"] {
                    progress(phase)
                    bytes.removeAll(keepingCapacity: true)
                } else {
                    bytes.append(byte)
                    guard bytes.count < 4096 else { throw LaunchError(message: "续跑状态异常，请核对原会话。") }
                }
            }
        } else {
            bytes = pipe.fileHandleForReading.readDataToEndOfFile()
        }
        let diagnostics = errors.fileHandleForReading.readDataToEndOfFile()
        task.waitUntilExit()
        guard task.terminationStatus == 0 else {
            throw LaunchError(message: displayError(String(decoding: diagnostics.prefix(1000), as: UTF8.self)))
        }
        return bytes
    }

    static func read() throws -> Snapshot {
        try JSONDecoder().decode(Snapshot.self, from: call(["list"]))
    }
}

enum DesktopPhase: String {
    case starting = "正在启动桌面版，等待确认进程…"
    case quitting = "正在退出桌面版，请留意窗口中的确认提示…"
    case closingForRestart = "重启 1/2 · 正在等待原窗口退出…"
    case restarting = "重启 2/2 · 正在启动并确认新进程…"
    case locating = "正在定位实例窗口…"
    case verifying = "正在核验新账号和实例占用…"
    case stopping = "正在关闭此实例的 Skydive 和桌面版…"
    case switching = "正在核对登录并切换账号…"
    case opening = "正在使用新账号重启原实例…"
}

@MainActor
final class Workspace: ObservableObject {
    #if LAYOUT_TEST
    @Published var layoutDark = false
    var layoutSessions: [IndexedSession] = []
    var layoutNetwork: EngineStatus?
    var testTrash: URL?
    #endif
    private var visiblePIDs = Set<pid_t>()
    @Published var state: Snapshot? {
        didSet {
            if tutorial { visiblePIDs = Set(state?.instances.compactMap(\.pid) ?? []); return }
            visiblePIDs = state?.instances.contains { $0.pid != nil } == true ? InstanceWindow.visibleProcesses() : []
        }
    }

    // The launch receipt is for display only. Never use it to choose a connection
    // or to authorize a window operation, and never assume a reused PID is the same client.
    private var launchedNetworks: [String: DesktopNetwork] = [:]

    func currentNetwork(_ item: Instance) -> String? {
        guard let receipt = launchedNetworks[item.id], receipt.matches(item) else { return nil }
        return receipt.proxy
    }

    func networkTitle(_ item: Instance) -> String {
        guard item.pid != nil else { return item.options.proxy.isEmpty ? "默认网络" : item.options.route }
        guard let current = currentNetwork(item) else { return "未确认" }
        return current.isEmpty ? "默认网络" : Options(proxy: current).route
    }

    func launchClient(_ id: String, binding: Data? = nil) async throws {
        let result = try await Task.detached(priority: .userInitiated) {
            try Runtime.call([binding == nil ? "desktop" : "desktop-bound", id], input: binding)
        }.value
        noteLaunchedNetwork(id, result)
    }

    func noteLaunchedNetwork(_ id: String, _ result: Data) {
        launchedNetworks[id] = try? JSONDecoder().decode(DesktopNetwork.self, from: result)
    }

    func desktopStatus(_ item: Instance) -> String {
        guard let pid = item.pid else { return "已停止" }
        return visiblePIDs.contains(pid) ? "运行中" : "后台运行"
    }

    func desktopHint(_ item: Instance) -> String {
        guard let pid = item.pid, !visiblePIDs.contains(pid) else { return desktopStatus(item) }
        return "进程还在运行，当前桌面未看到窗口。窗口可能已最小化或在其他桌面。"
    }
    @Published var initialLoadFailed = false
    @Published var newInstanceRequested = false
    @Published var detailTab = 0
    @Published var recoveryID: String?
    @Published var showTests = false
    var openFailures = false
    @Published var refreshSummary: RefreshProgress?
    @Published var executing = [String: QueuedTask]()
    @Published var selection: String? = "overview" {
        didSet {
            if oldValue != selection {
                detailTab = 0
                notice = nil
                if let selection, !tutorial {
                    Journal.shared.add(Self.pages.contains(selection) ? selection : "instance", "open", profile: selection)
                }
            }
        }
    }
    @Published var busy = false
    @Published var desktopProgress = [String: DesktopPhase]()
    var launching: Set<String> { Set(desktopProgress.keys) }
    private var reloadPending = false
    @Published var error: String? {
        didSet { if let error { Journal.shared.add("ui", "failed", error: error) } }
    }
    @Published var notice: String?
    @Published var unbinding: Instance?
    @Published var removal: Instance?
    func requestUnbind(_ item: Instance) {
        guard item.pid == nil, !occupied(item) else { error = "请先退出客户端并等待账号任务结束。"; return }
        unbinding = item
    }
    @Published var accounts: [String: Account] = [:]
    private var lastReading = [String: LastQuotaReading]()

    func previousQuota(_ item: Instance) -> LastQuotaReading? {
        guard let key = item.libraryID, let reading = lastReading[key], reading.binding == item.binding,
              issues[item.id] != nil, accounts[item.id] == nil else { return nil }
        return reading
    }
    @Published var issues: [String: String] = [:]
    @Published var jobs: [String: String] = [:]
    @Published var loginWindows: [String: LoginPanel] = [:]
    @Published var recoveryStatus = [String: String]()
    @Published var recoveryRevision = 0
    @Published var menuCounts = [String: SessionCounts]()
    var menuReader: JobControl?
    var nextMenuRead = Date.distantPast
    @Published var pausedDispatch = Set<UUID>()
    @Published var recoveryTasks = [String: Task<Void, Never>]()
    @Published var activeCountdown = Set<String>()
    var waitForIdle = [String: RecoveryDesktop]()
    var recoveryJobs = [String: [String: JobControl]]()
    var pendingLogWrites = [String: Task<Void, Never>]()
    @Published var recoveryLog = [String: [RecoveryBatch]]()
    var recoveryNotified = Set<String>()
    var cancelledTurns = [String: Set<String>]()
    var nextRecovery = [String: Date]()
    var recoveryDelays = [String: Task<Void, Never>]()
    var recoveryFailures = [String: UInt32]()
    var pausedDesktop = [String: RecoveryDesktop]()
    @Published var activities: [Activity] = []
    @Published private(set) var rememberReplies = false
    private var historyLoaded = false
    private let archive = ReplyArchive()
    @Published var batch: [QueuedTask] = []
    private var low = Set<String>()
    @Published var report: Activity?
    private var timer: AnyCancellable?
    @Published var refresh = RefreshPlan()
    private var cancelled = Set<String>()

    // The guide may stay open while the user works in System Settings.
    // Do not start discovery, recovery or background refresh during setup.
    private(set) var awaitingPermissions: Bool

    func finishAccessGuide() {
        guard awaitingPermissions else { return }
        AccessSetup.finish()
        awaitingPermissions = false
        restoreHistory()
        run()
    }

    let tutorial: Bool
    init(awaitingPermissions: Bool = false, tutorial: Bool = false) {
        self.tutorial = tutorial
        self.awaitingPermissions = awaitingPermissions
        guard !tutorial else { return }
        #if LAYOUT_TEST
        guard CommandLine.arguments.contains("--test-background") else { return }
        let interval = 1.0
        #else
        let interval = 30.0
        #endif
        timer = Timer.publish(every: interval, on: .main, in: .common).autoconnect()
            .sink { [weak self] _ in
                guard let self, !self.awaitingPermissions else { return }
                for id in self.recoveryTasks.keys { self.showRecoveryProgress(id) }
                self.scheduleRecovery()
                // Keep the catalog synchronized even when no quota refresh is enabled.
                // This clears stale running states after an external client or Skydive exits.
                self.run()
                if !(self.refresh.enabled || self.menuTracking) { Updates.shared.check(automatic: true) }
            }
    }

    private var controls: [String: JobControl] = [:]

    func cancelQueue() {
        for task in batch { cancelQueued(task) }
        batch.removeAll()
    }

    func cancel(_ id: String) {
        Journal.shared.add("task-cancel", profile: id, batch: executing[id]?.runID ?? batch.first(where: { $0.id == id })?.runID)
        if recoveryTasks[id] != nil { cancelRecovery(id); return }
        if let panel = loginWindows[id] { panel.close(); return }
        if let task = batch.first(where: { $0.id == id }) { cancelQueued(task) }
        batch.removeAll { $0.id == id }
        if controls[id] != nil || executing[id] != nil { cancelled.insert(id) }
        controls[id]?.cancel()
    }
    private var pendingLogins = Set<String>()

    static let pages = ["overview", "library", "activities", "sessions", "recovery", "usage", "routes", "settings"]

    var current: Instance? { state?.instances.first { $0.id == selection } }
    var library: [Instance] { state?.library ?? [] }
    var records: [Instance] { state?.records ?? [] }
    var pool: [Instance] { library.filter { !$0.options.archived && $0.ownerId == nil } }
    var authorizedPool: [Instance] { pool.filter(\.hasLogin) }
    var refreshTargets: [Instance] {
        let ids = Set(active.map(\.id))
        return (active + library.filter { !$0.options.archived && !ids.contains($0.ownerId ?? "") }).filter { $0.hasLogin }
    }
    func related(_ item: Instance) -> Instance? { records.first { $0.id == item.linkedID } }
    func setInfo(_ info: Account?, for item: Instance, warning: String? = nil, needsLogin: Bool = false) {
        if let key = item.libraryID {
            if needsLogin, let binding = item.binding, let old = accounts[key],
               old.binding == binding, let limits = old.limits {
                lastReading[key] = LastQuotaReading(binding: binding, updated: old.updated, short: limits.short,
                                                    week: limits.week, sky: old.skydive?.trial?.remaining)
            } else if !needsLogin { lastReading[key] = nil }
        }
        for key in [item.id, item.linkedID].compactMap({ $0 }) {
            accounts[key] = info
            issues[key] = warning ?? info?.warning
        }
    }
    func occupied(_ item: Instance) -> Bool {
        [item.id, item.linkedID].compactMap { $0 }.contains { key in
            jobs[key] != nil || launching.contains(key) || batch.contains { $0.id == key }
        }
    }
    var active: [Instance] {
        (state?.instances ?? []).filter { !$0.options.archived || $0.pid != nil }
            .sorted { $0.options.favorite && !$1.options.favorite }
    }

    func restoreHistory() {
        guard !historyLoaded else { return }
        historyLoaded = true
        guard UserDefaults.standard.bool(forKey: "rememberReplies") else { return }
        do {
            activities = try archive.read()
            rememberReplies = true
        } catch {
            self.error = "无法读取本机任务回复，已保留原文件并暂停保存。"
        }
    }

    func setHistory(_ enabled: Bool) {
        do {
            if enabled { try archive.save(activities) } else { try archive.clear() }
            rememberReplies = enabled
            Journal.shared.add("archive")
            UserDefaults.standard.set(enabled, forKey: "rememberReplies")
        } catch { self.error = "无法更改本机回复存档，请检查文件权限和可用空间。" }
    }

    func clearHistory() {
        do {
            try archive.clear()
            activities.removeAll()
            Journal.shared.add("clear-history")
        } catch { self.error = "无法清除本机回复存档，已保留记录。" }
    }

    func record(_ event: Activity) {
        Journal.shared.add(event.title, event.failed ? "failed" : (event.wasCancelled == true ? "cancelled" : "ok"),
                           error: event.failed ? event.message : nil, batch: event.runID)
        if event.failed && event.title == "刷新额度" {
            activities.removeAll { $0.failed && $0.title == event.title && $0.name == event.name &&
                $0.message == event.message && event.date.timeIntervalSince($0.date) < 300 }
        }
        activities.insert(event, at: 0)
        // Keep up to 100 replies independently of the last 100 status events.
        let sameKind: (Activity) -> Bool = { ($0.reply == nil) == (event.reply == nil) }
        if activities.count > 100, activities.filter(sameKind).count > 100,
           let index = activities.lastIndex(where: sameKind) { activities.remove(at: index) }
        if rememberReplies && event.reply != nil {
            do { try archive.save(activities) }
            catch { self.error = "本次回复只保存在内存中，本机存档写入失败。" }
        }
    }

    func finishOperation() {
        busy = false
        if reloadPending {
            reloadPending = false
            run()
        }
    }

    func exportCredentials(for items: [Instance], password: Bool, seed: Bool) throws -> [String: [String: String]] {
        var result = [String: [String: String]]()
        for item in items {
            guard let email = item.email ?? accounts[item.id]?.email,
                  let fields = try LoginFields.load(email) else { continue }
            var values = [String: String]()
            if password && !fields.password.isEmpty { values["account_password"] = fields.password }
            if seed && !fields.seed.isEmpty { values["two_factor_secret"] = fields.seed }
            if !values.isEmpty { result[item.id] = values }
        }
        return result
    }

    func run(_ arguments: [String] = [], input: Data? = nil, contacts: [ImportedCredential] = [],
             verifyImported: Bool? = nil, completion: ((String?) -> Void)? = nil) {
        guard !awaitingPermissions else { return }
        guard !busy else {
            if arguments.isEmpty {
                reloadPending = true
            } else {
                let message = "上一项操作尚未完成，请稍后重试。"
                if let completion { completion(message) } else { error = message }
            }
            return
        }
        if state == nil { initialLoadFailed = false }
        busy = true
        Task {
            defer { finishOperation() }
            do {
                let (result, snapshot, credentialRestore) = try await Task.detached(priority: .userInitiated) {
                    var credentials = try CredentialImport(contacts)
                    let result = arguments.isEmpty ? Data() : try Runtime.call(arguments, input: input)
                    if arguments.first == "import" {
                        struct Response: Decodable { let credentials: [ImportedCredential] }
                        credentials = try CredentialImport(JSONDecoder().decode(Response.self, from: result).credentials)
                    }
                    let restored = try credentials.save()
                    return (result, try Runtime.read(), restored)
                }.value
                let previous = state
                state = snapshot
                if let event = Activity.terminal(arguments, in: snapshot) { record(event) }
                let prior = Dictionary(uniqueKeysWithValues: (previous?.records ?? []).map { ($0.id, $0) })
                for item in snapshot.records {
                    if let old = prior[item.id], old.linkedID != item.linkedID || old.binding != item.binding {
                        if accounts[item.id]?.binding != item.binding {
                            accounts[item.id] = nil
                            issues[item.id] = nil
                            low.remove(item.id)
                            refresh.finish(item.id, now: .distantPast)
                        }
                    }
                }
                for row in snapshot.library {
                    if let owner = row.ownerId, let info = accounts[row.id] ?? accounts[owner], info.binding == row.binding {
                        setInfo(info, for: row)
                    }
                }
                if arguments.first == "remove-instance" {
                    let id = arguments[1]
                    let removed = try JSONDecoder().decode([String: String].self, from: result)
                    guard let path = removed["removed"], !snapshot.instances.contains(where: { $0.id == id }) else {
                        throw LaunchError(message: "未能确认实例已移除，请刷新。")
                    }
                    do {
                        try RecoveryPlan.remove(id)
                        try RecoveryVault.remove(RecoveryBatch.key(id))
                        try RecoveryVault.remove(RecoveryBatch.cancelledKey(id))
                    } catch { self.error = "实例已移除，但本机恢复设置清理失败。" }
                    recoveryLog[id] = nil
                    cancelledTurns[id] = nil
                    recoveryDelays.removeValue(forKey: id)?.cancel()
                    recoveryFailures[id] = nil
                    pausedDesktop[id] = nil
                    waitForIdle[id] = nil
                    nextRecovery[id] = nil
                    recoveryStatus[id] = nil
                    menuCounts[id] = nil
                    resetLoginCache([id])
                    selection = "overview"
                    do {
                        var target: NSURL?
                        #if LAYOUT_TEST
                        guard path.hasPrefix(try LayoutTest.testHome().path + "/"), path.contains("/removed-instances/") else {
                            throw LaunchError(message: "拒绝操作测试目录外的路径")
                        }
                        #endif
                        try FileManager.default.trashItem(at: URL(fileURLWithPath: path), resultingItemURL: &target)
                        #if LAYOUT_TEST
                        testTrash = target as URL?
                        #endif
                        notice = "实例已删除，数据已移到废纸篓，项目文件夹已保留。"
                    } catch {
                        notice = "实例已移除，无法移到废纸篓。原数据保留在 \(path)"
                    }
                }
                if arguments.first == "save-account" {
                    let saved = String(decoding: result, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
                    if let item = library.first(where: { $0.id == saved }) {
                        QualityMark.record(item, previous: prior[saved]?.options.flagged ?? false)
                    }
                    if current?.accountId != saved { selection = "library" }
                    notice = "账号已保存。"
                }
                if arguments.first == "classify" {
                    selection = snapshot.instances.contains(where: { $0.id == arguments.last }) ? arguments.last : "library"
                    notice = "已更新记录归属，原目录保持不变。"
                }
                if arguments.first == "bind" {
                    notice = "已更新账号绑定。原项目、会话和桌面数据保持不变。"
                    if let unit = snapshot.instances.first(where: { $0.id == arguments.last }) {
                        record(Activity(name: unit.name, title: "账号绑定",
                                        message: unit.accountId == nil ? "已解除绑定" : "已更新绑定"))
                    }
                    if snapshot.cli != nil, let item = snapshot.instances.first(where: { $0.id == arguments.last }), item.hasLogin { enqueue([item]) }
                }
                if arguments.first == "configure" || arguments.first == "create" {
                    let id = String(decoding: result, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
                    if previous?.instances.contains(where: { $0.id == id }) != true { selection = id }
                }
                if let action = arguments.first, ["import", "contacts", "export", "batch", "proxy-ip", "check-proxy"].contains(action) {
                    let data = try JSONSerialization.jsonObject(with: result) as? [String: Any]
                    let summary = data?["message"] as? String
                    if action == "import" || action == "contacts" {
                        selection = "library"
                        if verifyImported ?? UserDefaults.standard.bool(forKey: "verifyImported"), snapshot.cli != nil,
                           let ids = data?["imported"] as? [String] {
                            enqueue(snapshot.library.filter { ids.contains($0.id) && $0.hasLogin })
                        }
                    }
                    if credentialRestore.accounts > 0 {
                        var details = [String]()
                        if credentialRestore.passwords > 0 { details.append("密码 \(credentialRestore.passwords) 个") }
                        if credentialRestore.seeds > 0 { details.append("2FA 密钥 \(credentialRestore.seeds) 个") }
                        let suffix = details.isEmpty ? "私密资料已存在，未覆盖本机内容。" : "已补全 " + details.joined(separator: "、") + "。"
                        notice = [summary, suffix].compactMap { $0 }.joined(separator: " ")
                    } else {
                        notice = summary
                    }
                }
                if arguments.first == "swap" {
                    let ids = Set(arguments.dropFirst())
                    for id in ids {
                        accounts[id] = nil
                        issues[id] = nil
                        refresh.finish(id)
                        low.remove(id)
                    }
                    notice = "已互换本机登录。正在核对两边的账号和额度。"
                    enqueue(snapshot.instances.filter { ids.contains($0.id) })
                }
                if let action = arguments.first, ["terminal-login", "terminal-logout"].contains(action) {
                    let id = arguments[1]
                    accounts[id] = nil
                    issues[id] = nil
                    low.remove(id)
                    refresh.finish(id)
                    if action == "terminal-login" {
                        pendingLogins.insert(id)
                        notice = "请在终端完成授权，然后回到工作台刷新额度。"
                    }
                }
                if !Self.pages.contains(selection ?? "") && !active.contains(where: { $0.id == selection }) {
                    selection = "overview"
                }
                for item in snapshot.records {
                    if item.hasLogin && accounts[item.id] == nil && prior[item.id]?.hasLogin == false {
                        refresh.finish(item.id, now: .distantPast)
                    }
                    if !item.hasLogin && prior[item.id]?.hasLogin == true {
                        accounts[item.id] = nil
                    }
                    if item.hasLogin, arguments.isEmpty, pendingLogins.remove(item.id) != nil {
                        enqueue([item])
                    }
                }
                if arguments.isEmpty {
                    refreshIfDue()
                    refreshMenuSessions()
                }
                completion?(nil)
            } catch {
                if state == nil { initialLoadFailed = true }
                if arguments.first == "import" || arguments.first == "contacts" { reloadPending = true }
                if let event = Activity.terminal(arguments, in: state, failure: "终端操作未完成，请检查客户端和项目目录。") {
                    record(event)
                }
                if let completion { completion(error.localizedDescription) } else { self.error = error.localizedDescription }
            }
        }
    }

    func canSwap(_ item: Instance) -> Bool {
        guard !launching.contains(item.id), let current = state?.instances.first(where: { $0.id == item.id }),
              let info = accounts[item.id], info.binding != nil, info.limits != nil else { return false }
        return !current.options.archived && !current.options.flagged && current.hasLogin && current.pid == nil &&
            jobs[item.id] == nil && !batch.contains(where: { $0.id == item.id }) && Date().timeIntervalSince1970 - info.updated < 600
    }

    func swap(_ first: Instance, _ second: Instance, resume: Session? = nil) {
        guard !busy, canSwap(first), canSwap(second),
              let a = accounts[first.id]?.binding, let b = accounts[second.id]?.binding else {
            error = "请先关闭两个客户端并刷新两边的账号。"
            return
        }
        do {
            let input = try JSONEncoder().encode(["first": a, "second": b])
            if let resume, let target = accounts[second.id] {
                Task { await exchangeAndResume(first, second, input: input, target: target, session: resume) }
                return
            }
            run(["swap", first.id, second.id], input: input)
        } catch { self.error = error.localizedDescription }
    }

    private func exchangeAndResume(_ first: Instance, _ second: Instance, input: Data, target: Account, session: Session) async {
        guard !busy, canSwap(first), canSwap(second) else { error = "请先完成其他任务再互换账号。"; return }
        busy = true
        var exchanged = false
        defer {
            finishOperation()
            if exchanged { enqueue([first, second]) }
        }
        let id = first.id
        do {
            var selected = ["id": session.id]
            selected["cwd"] = session.cwd
            let payload = try JSONEncoder().encode(["items": [selected]])
            let before = try await Task.detached {
                try Runtime.inspectOne(instance: id, session: session.id, input: payload)
            }.value
            guard canSwap(first), canSwap(second) else { throw LaunchError(message: "请重新核对两个账号。") }
            _ = try await Task.detached {
                try Runtime.call(["swap", id, second.id], input: input)
            }.value
            exchanged = true
            for key in [id, second.id] {
                accounts[key] = nil
                issues[key] = nil
                refresh.finish(key)
                low.remove(key)
            }
            let expected = target.identity
            try await Task.detached {
                let result = try Runtime.call(["account", id])
                let info = try JSONDecoder().decode(Account.self, from: result)
                guard info.identity == expected, info.binding != nil, let limits = info.limits,
                      limits.allowed != false, limits.week != 0, limits.short != 0 else {
                    throw LaunchError(message: "新账号身份或可用额度未通过核对。")
                }
                let after = try Runtime.inspectOne(instance: id, session: session.id, input: payload)
                guard before == after else { throw LaunchError(message: "项目目录已发生变化。") }
                _ = try Runtime.call(["terminal-resume", id, session.id])
            }.value
            let message = "登录已互换并核对，已请求终端恢复原会话。"
            notice = message
            record(Activity(name: first.name, title: "互换并恢复", message: message))
        } catch {
            let message = (exchanged ? "登录已经互换，会话未打开。请核对两边的账号。" : "未互换登录。") + error.localizedDescription
            self.error = message
            record(Activity(name: first.name, title: "互换并恢复", message: message, failed: true))
        }
    }

    func configure(_ draft: Draft, completion: ((String?) -> Void)? = nil) {
        do { run([draft.email == nil ? "configure" : "save-account"], input: try JSONEncoder().encode(draft), completion: completion) }
        catch {
            if let completion { completion(error.localizedDescription) } else { self.error = error.localizedDescription }
        }
    }

    func removalBlock(_ item: Instance) -> String? {
        guard let current = state?.instances.first(where: { $0.id == item.id }), current.options.archived,
              current.name == item.name, current.home == item.home else { return "实例已变化，请重新选择。" }
        if current.hasLogin || current.accountId != nil { return "请先恢复此实例，解除账号绑定后再归档删除。" }
        if current.pid != nil || occupied(current) { return "请先退出客户端并结束这个实例的任务。" }
        return busy ? "正在刷新，请稍候。" : nil
    }

    func removeArchived(_ item: Instance) {
        guard removal?.id == item.id, removalBlock(item) == nil else { return }
        removal = nil
        do { run(["remove-instance", item.id], input: try JSONEncoder().encode(["name": item.name])) }
        catch { self.error = error.localizedDescription }
    }

    func change(_ items: [Instance], action: String, value: String = "", completion: ((String?) -> Void)? = nil) {
        do {
            if action == "archive", items.contains(where: { item in
                item.pid != nil || launching.contains(item.id) || jobs[item.id] != nil || batch.contains(where: { $0.id == item.id })
            }) { throw LaunchError(message: "有实例仍在运行或排队，请先完成任务并退出客户端。") }
            let fields: [String: Any] = ["ids": items.map(\.id), "action": action, "value": value]
            run(["batch"], input: try JSONSerialization.data(withJSONObject: fields)) { message in
                if message == nil && (action == "flag" || action == "unflag") {
                    let ids = Set(items.map(\.id))
                    for row in self.library where ids.contains(row.id) && row.options.flagged == (action == "flag") {
                        QualityMark.record(row)
                    }
                }
                if let completion { completion(message) } else if let message { self.error = message }
            }
        } catch {
            if let completion { completion(error.localizedDescription) } else { self.error = error.localizedDescription }
        }
    }

    func update(_ item: Instance, change: (inout Options) -> Void) {
        var draft = Draft(item)
        change(&draft.options)
        configure(draft)
    }

    func refreshIfDue() {
        Updates.shared.check(automatic: true)
        batch.removeAll { $0.automatic }
        guard refresh.enabled, state?.cli != nil else { return }
        let due = refreshTargets.filter { refresh.due($0) }
        enqueue(due.sorted { $0.pid != nil && $1.pid == nil }, automatic: true)
    }

    func enqueue(_ items: [Instance], action: String = "account", parameters: [String: String] = [:],
                 automatic: Bool = false, quotaReceived: ((Account) -> Void)? = nil) {
        guard state?.cli != nil else { error = "请先在设置中选择 Codex CLI。"; return }
        let runID = UUID()
        let requested = Set(items.flatMap { [$0.id, $0.linkedID].compactMap { $0 } })
        if !automatic { batch.removeAll { $0.automatic && requested.contains($0.id) } }
        var scheduled = Set(batch.map(\.id)).union(jobs.keys)
        var additions: [QueuedTask] = []
        for item in items {
            let linkedBusy = item.linkedID.map { scheduled.contains($0) || launching.contains($0) } ?? false
            let info = accounts[item.id]
            guard SharedCore.acceptTask(action, duplicate: scheduled.contains(item.id),
                reserved: launching.contains(item.id) || linkedBusy, archived: item.options.archived,
                authorized: item.hasLogin || info != nil || pendingLogins.contains(item.id),
                observed: info?.limits != nil) else { continue }
            var fields = parameters
            if action != "account", let info {
                fields.merge(info.identity) { _, current in current }
            }
            scheduled.insert(item.id)
            if let linked = item.linkedID { scheduled.insert(linked) }
            additions.append(QueuedTask(id: item.id, action: action, parameters: fields, automatic: automatic,
                                        runID: runID, ordinal: additions.count, label: item.name, accountID: item.libraryID,
                                        quotaReceived: quotaReceived))
        }
        guard !additions.isEmpty else { return }
        let size = additions.count
        for index in additions.indices { additions[index].total = size }
        if action == "account" && !automatic {
            if refreshSummary?.finished != false { refreshSummary = RefreshProgress() }
            refreshSummary?.total += size
        }
        if action == "test" { showTests = true }
        if action == "wake" { showTests = false }
        let index = automatic ? batch.endIndex : (batch.firstIndex(where: { $0.automatic }) ?? batch.endIndex)
        for task in additions {
            Journal.shared.add(task.action, "queued", profile: task.id, batch: task.runID)
        }
        batch.insert(contentsOf: additions, at: index)
        drain()
    }

    private func cancelQueued(_ task: QueuedTask) {
        if task.automatic { refresh.postpone(task.id); return }
        if task.action == "account" { refreshSummary?.finish(cancelled: true) }
        record(Activity(name: task.label, title: Self.taskTitle(task.action), message: "已取消",
                        runID: task.runID, ordinal: task.ordinal, total: task.total, wasCancelled: true, accountID: task.accountID))
    }

    static func taskTitle(_ action: String) -> String {
        ["authorize": "浏览器授权", "account": "刷新额度", "redeem": "使用重置卡",
         "wake": "唤醒", "test": "账号测智"][action] ?? action
    }

    // Reserve each slot synchronously on the main actor. A second submission
    // cannot overtake a running job or use the same linked profile twice.
    private func drain() {
        // A slow test must not hold up quota checks (or vice versa). Skip
        // saturated lanes rather than leaving runnable work behind the head.
        while let index = SharedCore.nextTask(batch, running: executing) {
            let next = batch.remove(at: index)
            guard let item = records.first(where: { $0.id == next.id }),
                  next.action != "test" || next.accountID == item.libraryID,
                  jobs[item.id] == nil, item.linkedID.flatMap({ jobs[$0] }) == nil,
                  next.action == "account" || !item.options.archived else {
                cancelQueued(next)
                continue
            }
            if next.automatic && (!refresh.due(item) || (!item.hasLogin && accounts[item.id] == nil)) { continue }
            executing[next.id] = next
            jobs[next.id] = Self.taskTitle(next.action)
            Task {
                await execute(next.action, item: item, parameters: next.parameters, ticket: next)
                executing[next.id] = nil
                drain()
                if next.automatic && batch.isEmpty { refreshMenuSessions() }
            }
        }
    }

    func execute(_ action: String, item: Instance, parameters: [String: String] = [:], ticket: QueuedTask? = nil) async {
        let id = item.id
        if ticket == nil && occupied(item) { error = "此账号正在执行其他任务。"; return }
        let title = Self.taskTitle(action)
        jobs[id] = title
        let control = JobControl()
        controls[id] = control
        func finish(_ event: Activity, needsLogin: Bool = false) {
            var event = event
            if action == "test" { event.accountID = item.libraryID }
            event.runID = ticket?.runID
            event.ordinal = ticket?.ordinal
            event.total = ticket?.total
            if let ticket, action == "account" && !ticket.automatic {
                refreshSummary?.finish(failed: event.failed, cancelled: event.wasCancelled == true, needsLogin: needsLogin)
            }
            if action != "account" || event.failed || event.wasCancelled == true || ticket == nil { record(event) }
            else { Journal.shared.add(title, profile: id, batch: ticket?.runID) }
        }
        defer {
            cancelled.remove(id)
            controls[id] = nil
            jobs[id] = nil
        }
        do {
            if cancelled.contains(id) { throw CancellationError() }
            let input = try JSONEncoder().encode(parameters)
            let info = try await Task.detached {
                try JSONDecoder().decode(Account.self, from: Runtime.call([action, id], input: input, control: control))
            }.value
            setInfo(info, for: item)
            if let linked = item.linkedID { refresh.finish(linked, failed: info.limits == nil) }
            refresh.finish(id, failed: info.limits == nil)
            checkLowQuota(item, info: info)
            if action == "authorize" || info.binding != item.binding { run() }
            issues[id] = info.warning
            let details = action == "test" ? [parameters["model"], parameters["effort"],
                parameters["prompt"] == nil ? "鹈鹕测试" : "自定义测智"].compactMap { $0 }.joined(separator: " · ") : nil
            let event = Activity(name: item.name, title: title, message: info.message ?? info.warning ?? "已完成",
                                 failed: (action == "account" && info.limits == nil) || (info.warning != nil && info.message == nil && info.reply == nil),
                                 reply: info.reply, details: details)
            finish(event)
            if action == "account", !event.failed, info.limits != nil { ticket?.quotaReceived?(info) }
            if action != "account" && ticket == nil {
                if info.reply != nil { report = event }
                else { notice = event.message }
            }
        } catch {
            if cancelled.contains(id) {
                if action == "account" { refresh.finish(id) }
                finish(Activity(name: item.name, title: title, message: "已取消", wasCancelled: true))
                return
            }
            issues[id] = error.localizedDescription
            let login = action == "account" && (error.localizedDescription.contains("请先在此实例登录") ||
                error.localizedDescription.contains("无法核对登录账号"))
            if action == "account" {
                setInfo(nil, for: item, warning: error.localizedDescription, needsLogin: login)
                refresh.finish(id, failed: true, loginRequired: login)
            }
            finish(Activity(name: item.name, title: title, message: error.localizedDescription, failed: true), needsLogin: login)
            if action != "account" && ticket == nil { self.error = error.localizedDescription }
        }
    }

    private func checkLowQuota(_ item: Instance, info: Account) {
        guard let limits = info.limits else { return }
        let threshold = UserDefaults.standard.integer(forKey: "lowQuotaThreshold")
        if !SharedCore.lowAlert(limits, threshold: threshold) {
            low.remove(item.id)
            return
        }
        guard low.insert(item.id).inserted else { return }
        let text = "5 小时剩余 \(percent(limits.short))，本周剩余 \(percent(limits.week))。"
        notice = "\(item.name) 额度偏低。\(text)"
        let content = UNMutableNotificationContent()
        content.title = "CodexDock 额度提醒"
        content.body = text
        let request = UNNotificationRequest(identifier: item.id, content: content, trigger: nil)
        Task { try? await UNUserNotificationCenter.current().add(request) }
    }

    enum DesktopAction { case show, quit, restart }
    struct ForceRequest: Identifiable {
        let id = UUID()
        let item: Instance
        let scope: DesktopClients
        let restart: Bool
    }
    @Published var forcedExit: ForceRequest?

    func canOpenInstance(_ item: Instance) -> Bool {
        let installed = item.pid == nil && item.prefersTerminal ? state?.cli != nil : state?.desktop != nil
        return installed && !item.options.archived && !launching.contains(item.id)
    }

    func openInstance(_ item: Instance) {
        guard !busy, canOpenInstance(item) else { return }
        if item.pid == nil && item.prefersTerminal { run(["terminal", item.id]) }
        else { openDesktop(item) }
    }

    func launchDesktop(_ item: Instance, restarting: Bool = false) {
        let id = item.id
        guard !item.options.archived, desktopProgress[id] == nil else { return }
        let title = restarting ? "重启桌面版" : "启动桌面版"
        desktopProgress[id] = restarting ? .restarting : .starting
        Task {
            defer {
                desktopProgress[id] = nil
                run()
            }
            do {
                try await launchClient(id)
                let message = "已确认桌面进程，窗口和会话可能仍在载入。"
                record(Activity(name: item.name, title: title, message: message))
                if selection == id { notice = message }
            } catch {
                record(Activity(name: item.name, title: title, message: error.localizedDescription, failed: true))
                self.error = "\(item.name) \(title)失败。\(error.localizedDescription)"
            }
        }
    }

    func openDesktop(_ item: Instance, action: DesktopAction = .show, confirmed: ForceRequest? = nil,
                     didLocate: (() -> Void)? = nil) {
        guard !busy, !launching.contains(item.id) else { return }
        if item.pid == nil && action == .show { launchDesktop(item); return }
        let id = item.id
        let title = action == .show ? "定位窗口" : (action == .restart ? "重启桌面版" : "退出桌面版")
        let operation = confirmed == nil ? title : "desktop-force-quit"
        Journal.shared.add(operation, "start", profile: id)
        desktopProgress[id] = action == .show ? .locating : (action == .restart ? .closingForRestart : .quitting)
        busy = true
        Task {
            defer {
                if desktopProgress[id] != .restarting { desktopProgress[id] = nil }
                finishOperation()
            }
            do {
                let snapshot = try await Task.detached { try Runtime.read() }.value
                state = snapshot
                guard let bundle = snapshot.desktop, let latest = snapshot.instances.first(where: { $0.id == id }),
                      latest.home == item.home else { throw LaunchError(message: "未找到原实例或桌面版。") }
                let scope = try await DesktopClients.inspect(id)
                guard scope.matches(latest), !scope.idle,
                      confirmed.map({ $0.item.id == id && $0.restart == (action == .restart) && $0.scope.includes(scope) })
                        ?? scope.matches(item) else {
                    throw LaunchError(message: "此实例已退出或进程已变化，请重新选择。")
                }
                if action == .show {
                    guard let main = scope.desktop else { throw LaunchError(message: "该实例的桌面版已退出。") }
                    try await InstanceWindow.locate(DesktopClients.resolve(main, bundle: bundle, companion: false))
                    Journal.shared.add(title, profile: id)
                    didLocate?()
                    return
                }
                if action == .restart && confirmed == nil {
                    await recordQuotaBeforeClose(latest, bundle: bundle)
                }
                do {
                    try await scope.close(id, bundle: bundle, force: confirmed != nil)
                } catch is DesktopTimeout {
                    if confirmed == nil && UserDefaults.standard.bool(forKey: "offerForceQuit") {
                        forcedExit = ForceRequest(item: item, scope: scope, restart: action == .restart)
                        notice = "尚未退出，请先保存未完成的工作。"
                        return
                    }
                    throw DesktopTimeout()
                }
                let after = try await Task.detached { try Runtime.read() }.value
                state = after
                if action == .restart {
                    guard let current = after.instances.first(where: { $0.id == id }),
                          !current.options.archived, current.pid == nil, after.desktop == bundle,
                          current.home == latest.home, current.accountId == latest.accountId else {
                        throw LaunchError(message: "实例、绑定或客户端已变化，请核对后手动启动。")
                    }
                    desktopProgress[id] = nil
                    launchDesktop(current, restarting: true)
                } else {
                    record(Activity(name: item.name, title: title, message: "已退出此实例。"))
                    notice = "\(item.name) 已退出。"
                }
            } catch {
                record(Activity(name: item.name, title: title, message: error.localizedDescription, failed: true))
                self.error = error.localizedDescription
                run()
            }
        }
    }

    func resetLoginCache(_ ids: [String]) {
        for key in ids {
            accounts[key] = nil
            issues[key] = nil
            low.remove(key)
            pendingLogins.remove(key)
            refresh.finish(key, now: .distantPast)
        }
    }
}
