import AppKit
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
    let daily: [UsageDay]?
    var binding: String?
    var loginKey: String?
    var userId: String?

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

    var stateLabel: String {
        switch status {
        case "active": return waiting == true ? "待处理" : "进行中"
        case "idle": return "空闲"
        case "systemError": return "异常"
        case "notLoaded": return "未加载"
        default: return "状态未知"
        }
    }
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
    var errorDescription: String? { message }
}

private struct ImportedCredential: Decodable {
    let id: String
    let email: String
    let password: String?
    let seed: String?

    enum CodingKeys: String, CodingKey {
        case id, email
        case password = "account_password"
        case seed = "two_factor_secret"
    }
}

private struct CredentialRestoreResult {
    var accounts = 0
    var passwords = 0
    var seeds = 0
}

// Keep stdin open while a job is running. Rust owns and reaps the CLI child.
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

    func cancel() {
        lock.lock()
        defer { lock.unlock() }
        cancelled = true
        try? file?.close()
        file = nil
    }
}

enum Runtime {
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
                     onLogin: ((URL, String) throws -> Void)? = nil) throws -> Data {
        try Journal.shared.measure(arguments.first ?? "task", profile: arguments.dropFirst().first) {
            try invoke(arguments, input: input, control: control, onLogin: onLogin)
        }
    }

    private static func invoke(_ arguments: [String], input: Data?, control: JobControl?,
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
        for key in ["CODEXDOCK_DESKTOP", "CODEXDOCK_CLI"] {
            if let path = UserDefaults.standard.string(forKey: key), !path.isEmpty {
                environment[key] = path
            }
        }
        environment["CODEXDOCK_JOB"] = control == nil ? nil : "1"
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
        let bytes = pipe.fileHandleForReading.readDataToEndOfFile()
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
    #endif
    @Published var state: Snapshot?
    @Published var initialLoadFailed = false
    @Published var detailTab = 0
    @Published var recoveryID: String?
    @Published var showTests = false
    @Published var refreshSummary: RefreshProgress?
    @Published var executing = [String: QueuedTask]()
    @Published var selection: String? = "overview" {
        didSet {
            if oldValue != selection {
                detailTab = 0
                notice = nil
                if let selection {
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
    func requestUnbind(_ item: Instance) {
        guard item.pid == nil, !occupied(item) else { error = "请先退出客户端并等待账号任务结束。"; return }
        unbinding = item
    }
    @Published var accounts: [String: Account] = [:]
    @Published var issues: [String: String] = [:]
    @Published var jobs: [String: String] = [:]
    @Published var loginWindows: [String: LoginPanel] = [:]
    @Published var recoveryStatus = [String: String]()
    @Published var menuCounts = [String: SessionCounts]()
    var menuReader: JobControl?
    var nextMenuRead = Date.distantPast
    @Published var recoveryTasks = [String: Task<Void, Never>]()
    var recoveryJobs = [String: JobControl]()
    var nextRecovery = [String: Date]()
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

    init() {
        timer = Timer.publish(every: 30, on: .main, in: .common).autoconnect()
            .sink { [weak self] _ in
                guard let self else { return }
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
        if recoveryTasks[id] != nil { disableRecovery(id); return }
        if let panel = loginWindows[id] { panel.close(); return }
        if let task = batch.first(where: { $0.id == id }) { cancelQueued(task) }
        batch.removeAll { $0.id == id }
        if controls[id] != nil || executing[id] != nil { cancelled.insert(id) }
        controls[id]?.cancel()
    }
    private var pendingLogins = Set<String>()

    static let pages = ["overview", "library", "routes", "activities", "sessions", "recovery"]

    var current: Instance? { state?.instances.first { $0.id == selection } }
    var library: [Instance] { state?.library ?? [] }
    var records: [Instance] { state?.records ?? [] }
    var pool: [Instance] { library.filter { !$0.options.archived && $0.ownerId == nil } }
    var refreshTargets: [Instance] {
        let ids = Set(active.map(\.id))
        return (active + library.filter { !$0.options.archived && !ids.contains($0.ownerId ?? "") }).filter { $0.hasLogin }
    }
    func related(_ item: Instance) -> Instance? { records.first { $0.id == item.linkedID } }
    func setInfo(_ info: Account?, for item: Instance, warning: String? = nil) {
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

    func exportCredentials(for items: [Instance]) throws -> [String: [String: String]] {
        var result = [String: [String: String]]()
        for item in items {
            guard let email = item.email ?? accounts[item.id]?.email,
                  let fields = try LoginFields.load(email) else { continue }
            var values = [String: String]()
            if !fields.password.isEmpty { values["account_password"] = fields.password }
            if !fields.seed.isEmpty { values["two_factor_secret"] = fields.seed }
            if !values.isEmpty { result[item.id] = values }
        }
        return result
    }

    private func restoreImportedCredentials(_ data: Data) throws -> CredentialRestoreResult {
        let rows = try JSONDecoder().decode([ImportedCredential].self, from: data)
        var changes = [(email: String, old: LoginFields?, new: LoginFields, password: Bool, seed: Bool)]()
        for row in rows {
            guard row.email.contains("@"), row.email.count <= 320 else {
                throw LaunchError(message: "导入文件中的账号邮箱无效。")
            }
            guard (row.password?.count ?? 0) <= 4096,
                  (row.seed?.count ?? 0) <= 1024,
                  !(row.password ?? "").contains("\0"),
                  !(row.seed ?? "").contains("\0") else {
                throw LaunchError(message: "导入文件中的密码或 2FA 密钥过长。")
            }
            let old = try LoginFields.load(row.email)
            var fields = old ?? LoginFields()
            var passwordChanged = false
            var seedChanged = false
            if let password = row.password, !password.isEmpty {
                if !fields.password.isEmpty && fields.password != password {
                    throw LaunchError(message: "账号 \(row.email) 的密码与本机钥匙串不一致，已保留本机资料，请先处理冲突后重试。")
                }
                if fields.password.isEmpty { fields.password = password; passwordChanged = true }
            }
            if let seed = row.seed, !seed.isEmpty {
                if !fields.seed.isEmpty && fields.seed != seed {
                    throw LaunchError(message: "账号 \(row.email) 的 2FA 密钥与本机钥匙串不一致，已保留本机资料，请先处理冲突后重试。")
                }
                if fields.seed.isEmpty { fields.seed = seed; seedChanged = true }
            }
            if passwordChanged || seedChanged {
                changes.append((row.email, old: old, new: fields, password: passwordChanged, seed: seedChanged))
            }
        }
        var saved = [(String, LoginFields?)]()
        do {
            for change in changes {
                try change.new.saveImported(change.email)
                saved.append((change.email, change.old))
            }
        } catch {
            for (email, old) in saved {
                try? old?.saveImported(email)
                if old == nil { try? LoginFields().saveImported(email) }
            }
            throw LaunchError(message: "账号列表已导入，但密码或 2FA 未能完整保存。请解锁钥匙串后重新导入同一文件补全。")
        }
        return changes.reduce(into: CredentialRestoreResult()) { result, change in
            result.accounts += 1
            if change.password { result.passwords += 1 }
            if change.seed { result.seeds += 1 }
        }
    }

    func run(_ arguments: [String] = [], input: Data? = nil, completion: ((String?) -> Void)? = nil) {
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
                let (result, snapshot) = try await Task.detached(priority: .userInitiated) {
                    let result = arguments.isEmpty ? Data() : try Runtime.call(arguments, input: input)
                    return (result, try Runtime.read())
                }.value
                let previous = state
                state = snapshot
                var credentialRestore = CredentialRestoreResult()
                if arguments.first == "import" {
                    let data = try JSONSerialization.jsonObject(with: result) as? [String: Any]
                    if let values = data?["credentials"] {
                        credentialRestore = try restoreImportedCredentials(JSONSerialization.data(withJSONObject: values))
                    }
                }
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
                    RecoveryPlan.remove(id)
                    recoveryStatus[id] = nil
                    menuCounts[id] = nil
                    resetLoginCache([id])
                    selection = "overview"
                    do {
                        try FileManager.default.trashItem(at: URL(fileURLWithPath: path), resultingItemURL: nil)
                        notice = "实例已删除，数据已移到废纸篓，项目文件夹已保留。"
                    } catch {
                        notice = "实例已移除，无法移到废纸篓。原数据保留在 \(path)"
                    }
                }
                if arguments.first == "save-account" {
                    selection = "library"
                    notice = "账号已保存，可在账号库中授权或绑定实例。"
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
                        if UserDefaults.standard.bool(forKey: "verifyImported"), snapshot.cli != nil,
                           let ids = data?["imported"] as? [String] {
                            enqueue(snapshot.library.filter { ids.contains($0.id) && $0.hasLogin })
                        }
                    }
                    if action == "import", credentialRestore.accounts > 0 {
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

    func removeArchived(_ item: Instance) {
        guard item.options.archived, !occupied(item), item.pid == nil,
              !item.hasLogin, item.accountId == nil else {
            error = "请先退出客户端、完成任务并解绑账号。"
            return
        }
        do { run(["remove-instance", item.id], input: try JSONEncoder().encode(["name": item.name])) }
        catch { self.error = error.localizedDescription }
    }

    func change(_ items: [Instance], action: String, value: String = "", completion: ((String?) -> Void)? = nil) {
        do {
            if action == "archive", items.contains(where: { item in
                item.pid != nil || launching.contains(item.id) || jobs[item.id] != nil || batch.contains(where: { $0.id == item.id })
            }) { throw LaunchError(message: "有实例仍在运行或排队，请先完成任务并退出客户端。") }
            let fields: [String: Any] = ["ids": items.map(\.id), "action": action, "value": value]
            run(["batch"], input: try JSONSerialization.data(withJSONObject: fields), completion: completion)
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

    func enqueue(_ items: [Instance], action: String = "account", parameters: [String: String] = [:], automatic: Bool = false) {
        guard state?.cli != nil else { error = "请先在设置中选择 Codex CLI。"; return }
        let runID = UUID()
        let requested = Set(items.flatMap { [$0.id, $0.linkedID].compactMap { $0 } })
        if !automatic { batch.removeAll { $0.automatic && requested.contains($0.id) } }
        var scheduled = Set(batch.map(\.id)).union(jobs.keys)
        var additions: [QueuedTask] = []
        for item in items where jobs[item.id] == nil && !scheduled.contains(item.id) && !launching.contains(item.id) {
            if let linked = item.linkedID, scheduled.contains(linked) || launching.contains(linked) { continue }
            if action == "account" && !item.hasLogin && accounts[item.id] == nil && !pendingLogins.contains(item.id) { continue }
            var fields = parameters
            if action != "account" {
                guard !item.options.archived, let info = accounts[item.id], info.limits != nil else { continue }
                fields.merge(info.identity) { _, current in current }
            }
            scheduled.insert(item.id)
            if let linked = item.linkedID { scheduled.insert(linked) }
            additions.append(QueuedTask(id: item.id, action: action, parameters: fields, automatic: automatic,
                                        runID: runID, ordinal: additions.count, label: item.name))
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
                        runID: task.runID, ordinal: task.ordinal, total: task.total, wasCancelled: true))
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
        while let index = batch.firstIndex(where: { task in
            let limit = ["account", "test"].contains(task.action) ? 3 : 1
            return executing.values.filter { $0.action == task.action }.count < limit
        }) {
            let next = batch.remove(at: index)
            guard let item = records.first(where: { $0.id == next.id }),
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
        func finish(_ event: Activity) {
            var event = event
            event.runID = ticket?.runID
            event.ordinal = ticket?.ordinal
            event.total = ticket?.total
            if let ticket, action == "account" && !ticket.automatic {
                refreshSummary?.finish(failed: event.failed, cancelled: event.wasCancelled == true)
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
            if action == "account" {
                setInfo(nil, for: item, warning: error.localizedDescription)
                let login = error.localizedDescription.contains("请先在此实例登录") ||
                    error.localizedDescription.contains("无法核对登录账号")
                refresh.finish(id, failed: true, loginRequired: login)
            }
            finish(Activity(name: item.name, title: title, message: error.localizedDescription, failed: true))
            if action != "account" && ticket == nil { self.error = error.localizedDescription }
        }
    }

    private func checkLowQuota(_ item: Instance, info: Account) {
        guard let limits = info.limits else { return }
        let remaining = min(limits.short ?? 100, limits.week ?? 100)
        let threshold = UserDefaults.standard.integer(forKey: "lowQuotaThreshold")
        if threshold == 0 || remaining > Double(threshold) {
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
                _ = try await Task.detached(priority: .userInitiated) {
                    try Runtime.call(["desktop", id])
                }.value
                let message = "已确认桌面进程，窗口和会话可能仍在载入。"
                record(Activity(name: item.name, title: title, message: message))
                if selection == id { notice = message }
            } catch {
                record(Activity(name: item.name, title: title, message: error.localizedDescription, failed: true))
                self.error = "\(item.name) \(title)失败。\(error.localizedDescription)"
            }
        }
    }

    func openDesktop(_ item: Instance, action: DesktopAction = .show, confirmed: ForceRequest? = nil) {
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
                    return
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
