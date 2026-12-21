import SwiftUI
import WebKit
import Network

enum LoginNavigation {
    static func queries(_ url: URL, _ name: String) -> String? {
        let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.filter { $0.name == name }
        return items?.count == 1 ? items?.first?.value : nil
    }
    static func callback(_ url: URL, for start: URL) -> Bool {
        guard let destination = queries(start, "redirect_uri"), let expected = URL(string: destination),
              expected.scheme == "http", ["localhost","127.0.0.1","[::1]"].contains(expected.host ?? ""),
              let port = expected.port, (1024...65535).contains(port), expected.path == "/auth/callback",
              url.absoluteString.utf8.count <= 16_384, url.absoluteString.hasPrefix(destination + "?"),
              url.scheme == expected.scheme, url.host == expected.host, url.port == port,
              url.path == expected.path, url.user == nil, url.password == nil, url.fragment == nil,
              let state = queries(start, "state"), !state.isEmpty, queries(url, "state") == state else { return false }
        let outcomes = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?
            .filter { $0.name == "code" || $0.name == "error" }
        return outcomes?.count == 1 && outcomes?.first?.value?.isEmpty == false
    }
    static func trusted(_ url: URL) -> Bool {
        guard url.scheme == "https", url.user == nil, url.password == nil,
              url.port == nil || url.port == 443, let host = url.host?.lowercased() else { return false }
        return ["auth.openai.com", "auth0.openai.com", "chatgpt.com", "www.chatgpt.com", "accounts.google.com",
                "login.microsoftonline.com", "login.live.com", "appleid.apple.com", "account.apple.com"].contains(host)
    }
}

extension Workspace {
    func openLogin(_ item: Instance) {
        if let panel = loginWindows[item.id] { panel.show(); return }
        guard item.pid == nil, !launching.contains(item.id), !item.options.archived,
              !occupied(item), !busy else {
            error = "请先完成任务并退出此实例的客户端。"
            return
        }
        let panel = LoginPanel(item: item, owner: self)
        loginWindows[item.id] = panel
        jobs[item.id] = "授权窗口"
        panel.show()
    }
}

@MainActor
final class LoginPanel: NSObject, ObservableObject, NSWindowDelegate, WKNavigationDelegate {
    let item: Instance
    private weak var owner: Workspace?
    private var window: NSWindow?
    private let clipboard = LoginClipboard()
    private var control: JobControl?
    private var route = ""
    private var started: URL?
    @Published var web: WKWebView?
    @Published var email: String
    @Published var status = "可选填邮箱核对身份。登录后由官方 Codex CLI 核对账号。"
    @Published var running = false
    @Published var hasLink = false
    @Published var deadline: Date?
    @Published var host = ""
    @Published var failure: String? {
        didSet { if let failure { Journal.shared.add("login-panel", "failed", error: failure, profile: item.id) } }
    }

    init(item: Instance, owner: Workspace) {
        self.item = item
        self.owner = owner
        email = item.email ?? owner.accounts[item.id]?.email ?? (item.name.contains("@") ? item.name : "")
        super.init()
    }

    func show() {
        Journal.shared.add("login-panel", "open", profile: item.id)
        if window == nil {
            let panel = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 760, height: 640),
                styleMask: [.titled,.closable,.miniaturizable,.resizable], backing: .buffered, defer: false)
            panel.title = "授权 · " + item.name + " · " + String(item.id.prefix(6))
            panel.isReleasedWhenClosed = false
            panel.delegate = self
            panel.contentView = NSHostingView(rootView: LoginPage(panel: self))
            panel.center()
            window = panel
        }
        window?.deminiaturize(nil)
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }
    func close() { window?.close() }
    func minimize() { window?.miniaturize(nil) }
    func windowWillClose(_ notification: Notification) {
        stop()
        clipboard.clear()
        if let owner, owner.loginWindows[item.id] === self {
            owner.loginWindows[item.id] = nil
            owner.jobs[item.id] = nil
        }
        window?.contentView = nil
        window = nil
    }

    func stop() {
        if let control {
            LoginCallbacks.shared.remove(control)
            control.cancel()
        }
        control = nil
        web?.stopLoading()
        web?.navigationDelegate = nil
        web = nil
        host = ""
        started = nil
        running = false
        hasLink = false
        deadline = nil
        status = "授权已结束，可以重新开始。"
        clipboard.clear()
    }

    func begin(embedded: Bool) {
        guard !running, let owner else { return }
        let id = item.id
        let expected = email.trimmingCharacters(in: .whitespacesAndNewlines)
        let job = JobControl()
        control = job
        running = true
        failure = nil
        status = "正在创建本次授权…"
        Task { [self] in
            do {
                let port = try await LoginCallbacks.shared.register(job) { [weak self] url in
                    guard let self, self.control === job else { return false }
                    return self.receiveCallback(url)
                }
                guard control === job else { return }
                let result = try await Task.detached { [weak self] in
                    let input = try JSONSerialization.data(withJSONObject: ["email": expected, "callbackPort": port] as [String: Any])
                    let data = try Runtime.call(["web-login", id], input: input, control: job, onLogin: { [weak self] url, route in
                        DispatchQueue.main.async { [weak self] in
                            guard let self, self.control === job else { return }
                            self.started = url
                            self.route = route
                            self.deadline = Date().addingTimeInterval(300)
                            self.status = "请在官方登录页完成授权。"
                            self.hasLink = true
                            if embedded { self.reopen() } else { self.external() }
                        }
                    })
                    return try JSONDecoder().decode(Account.self, from: data)
                }.value
                guard control === job else { owner.run(); return }
                owner.setInfo(result, for: item)
                owner.refresh.finish(id)
                owner.notice = "\(item.name) 已完成授权并核对身份。"
                owner.record(Activity(name: item.name, title: "浏览器授权", message: "已完成授权"))
                close()
                owner.run()
            } catch {
                guard control === job else { return }
                stop()
                failure = error.localizedDescription
                owner.record(Activity(name: item.name, title: "浏览器授权", message: "授权未完成", failed: true))
            }
        }
    }

    func external() {
        guard let url = started else { return }
        Journal.shared.add("login-browser", "open", profile: item.id)
        web?.stopLoading()
        web = nil
        host = ""
        status = "请在系统浏览器完成登录，使用浏览器自身的网络。"
        if !NSWorkspace.shared.open(url) { failure = "无法打开系统浏览器。" }
    }

    func reopen() {
        guard let url = started else { return }
        Journal.shared.add("login-embedded", "open", profile: item.id)
        web?.stopLoading()
        web?.navigationDelegate = nil
        let configuration = WKWebViewConfiguration()
        let website = WKWebsiteDataStore.nonPersistent()
        if !route.isEmpty && route != "direct" {
            let value = route.hasPrefix("http://") ? String(route.dropFirst(7)) : route
            guard let parsed = URL(string: "http://" + value), let hostname = parsed.host,
                  let port = parsed.port.flatMap({ UInt16(exactly: $0) }).flatMap({ NWEndpoint.Port(rawValue: $0) }) else {
                failure = "无法设置内置授权代理。"; return
            }
            var proxy = ProxyConfiguration(httpCONNECTProxy: .hostPort(host: NWEndpoint.Host(hostname), port: port))
            proxy.excludedDomains = ["localhost", "127.0.0.1", "::1"]
            website.proxyConfigurations = [proxy]
        }
        configuration.websiteDataStore = website
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = false
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.navigationDelegate = self
        view.allowsBackForwardNavigationGestures = true
        web = view
        host = url.host ?? ""
        failure = nil
        status = route == "direct" ? "内置页面沿用 macOS 网络，CLI 使用直连。" : "核对上方域名后在官方页面登录。"
        view.load(URLRequest(url: url))
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
                 decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void) {
        guard webView === web, let url = navigationAction.request.url, let started else {
            decisionHandler(.cancel); return
        }
        let subframe = navigationAction.targetFrame?.isMainFrame == false
        if subframe && (url.scheme == "https" || url.absoluteString == "about:blank") {
            decisionHandler(.allow); return
        }
        if !subframe && LoginNavigation.callback(url, for: started) {
            decisionHandler(.cancel)
            _ = receiveCallback(url)
            return
        }
        if LoginNavigation.trusted(url) {
            if navigationAction.targetFrame == nil {
                decisionHandler(.cancel)
                webView.load(navigationAction.request)
            } else {
                host = url.host ?? ""
                decisionHandler(.allow)
            }
        } else {
            failure = "已阻止未知登录地址。如需其他登录方式，请选系统浏览器。"
            decisionHandler(.cancel)
        }
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        guard webView === web, (error as NSError).code != NSURLErrorCancelled else { return }
        failure = "网页未加载，请检查网络，或切换到系统浏览器。"
    }

    func submit(_ value: String) {
        guard let url = URL(string: value.trimmingCharacters(in: .whitespacesAndNewlines), encodingInvalidCharacters: false),
              receiveCallback(url) else {
            failure = "回调与本窗口的地址或授权状态不符。"
            return
        }
    }

    private func receiveCallback(_ url: URL) -> Bool {
        guard let start = started, let control, LoginNavigation.callback(url, for: start) else { return false }
        // Never load the plain HTTP page in WebKit. Deliver once to the
        // matching helper and wait for its identity check before reporting success.
        started = nil
        hasLink = false
        web?.navigationDelegate = nil
        web?.stopLoading()
        web = nil
        host = ""
        failure = nil
        deadline = nil
        do {
            try control.sendCallback(url)
            status = "已收到回调，正在核对登录账号…"
            Journal.shared.add("login-callback", profile: item.id)
            return true
        } catch {
            stop()
            failure = "本机回调未能提交，请重新授权。"
            return false
        }
    }

    enum Field { case email, password, code, link }
    func copy(_ field: Field) {
        do {
            var seconds = 30
            let text: String
            switch field {
            case .email: text = email
            case .link: text = started?.absoluteString ?? ""
            case .password: text = try LoginFields.load(email)?.password ?? ""
            case .code:
                text = try LoginFields.load(email)?.code() ?? ""
                seconds = 30 - (Int(Date().timeIntervalSince1970) % 30)
            }
            try clipboard.copy(text, seconds: seconds)
            Journal.shared.add("login-copy", profile: item.id)
            failure = nil
            status = "已复制到本机。\(seconds) 秒后清除，期间新复制的内容会保留。"
        } catch { failure = error.localizedDescription }
    }
}

private struct EmbeddedLogin: NSViewRepresentable {
    let view: WKWebView
    func makeNSView(context: Context) -> WKWebView { view }
    func updateNSView(_ nsView: WKWebView, context: Context) {}
}

struct LoginPage: View {
    @ObservedObject var panel: LoginPanel
    @State private var editing = false
    @State private var manual = false
    @State private var callback = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text(panel.item.name).font(.title2.bold()).lineLimit(1)
                Spacer()
                if let deadline = panel.deadline {
                    Text(deadline, style: .timer).monospacedDigit()
                }
                Button("收起") { panel.minimize() }
                Button("关闭") { panel.close() }.keyboardShortcut(.cancelAction)
            }
            HStack {
                TextField("登录邮箱（可选）", text: $panel.email).disabled(panel.running || panel.item.email != nil)
                Menu("复制") {
                    Button("复制账号") { panel.copy(.email) }
                    Button("复制密码") { panel.copy(.password) }
                }.fixedSize().disabled(panel.email.isEmpty)
                TimelineView(.periodic(from: .now, by: 1)) { tick in
                    let left = 30 - Int(tick.date.timeIntervalSince1970) % 30
                    Button("复制验证码 · \(String(format: "%02d", left))s") { panel.copy(.code) }.monospacedDigit()
                        .disabled(panel.email.isEmpty)
                }
                Button("本机资料…") { editing = true }.disabled(panel.email.isEmpty)
            }
            HStack {
                if panel.running {
                    if panel.hasLink {
                        Button("重开独立网页") { panel.reopen() }
                        Button("系统浏览器") { panel.external() }
                        MoreActions(title: "授权链接和回调") {
                            Button("复制授权链接") { panel.copy(.link) }
                            Button("提交回调…") { manual = true }
                        }
                    } else { ProgressView().controlSize(.small) }
                    Spacer()
                    Button("取消授权") { panel.stop() }
                } else {
                    Button("使用系统浏览器") { panel.begin(embedded: false) }.buttonStyle(.borderedProminent)
                    Button("打开内置登录页") { panel.begin(embedded: true) }
                }
            }
            if let issue = panel.failure { Text(issue).foregroundStyle(.orange).lineLimit(3) }
            Text(panel.status).foregroundStyle(.secondary).lineLimit(2)
            if let page = panel.web {
                Label(panel.host, systemImage: "globe").font(.headline).lineLimit(1)
                EmbeddedLogin(view: page).id(ObjectIdentifier(page))
            } else {
                ContentUnavailableView("ChatGPT 登录", systemImage: "person.badge.key",
                    description: Text("推荐使用系统浏览器。内置网页使用独立临时会话，部分登录服务仅支持外部浏览器。密码和验证器密钥仅按需保存在本机。"))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }.padding(20).frame(minWidth: 690, minHeight: 480).dockControls()
        .sheet(isPresented: $editing) { LoginFieldEditor(email: panel.email) }
        .sheet(isPresented: $manual, onDismiss: { callback = "" }) {
            VStack(alignment: .leading, spacing: 12) {
                Text("提交当前窗口的完整本机回调链接").font(.headline)
                SecureField("http://localhost:…/auth/callback?…", text: $callback)
                HStack {
                    Spacer()
                    Button("取消") { manual = false }
                    Button("提交") { panel.submit(callback); manual = false }.disabled(callback.isEmpty)
                }
            }.padding(20).frame(width: 440)
        }
    }
}

private struct LoginFieldEditor: View {
    let email: String
    @Environment(\.dismiss) private var dismiss
    @State private var fields = LoginFields()
    @State private var error: String?
    @State private var deleting = false
    @State private var loaded = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("本机资料").font(.title2.bold())
            Text(email).lineLimit(1)
            SecureField("密码（可选）", text: $fields.password)
            SecureField("验证器 Base32 密钥（可选）", text: $fields.seed)
            Text("密码和验证器密钥以明文保存在本机，请勿共享应用数据目录。验证码每 30 秒变化。只有完整迁移导出才包含私密资料。")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            if let error { Text(error).foregroundStyle(.orange) }
            HStack {
                Button("删除…", role: .destructive) { deleting = true }.disabled(!loaded)
                if loaded && fields.password.isEmpty && fields.seed.isEmpty {
                    Button("从旧钥匙串读取") {
                        do { fields = try LocalSecrets.legacyLogin(email); error = "点“保存”完成迁移，原件会保留。" }
                        catch { self.error = error.localizedDescription }
                    }
                }
                Spacer()
                Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("保存") {
                    do { try fields.save(email); dismiss() } catch { self.error = error.localizedDescription }
                }.disabled(!loaded || (fields.password.isEmpty && fields.seed.isEmpty))
            }
        }.padding(22).frame(width: 430)
        .onAppear {
            do { fields = try LoginFields.load(email) ?? LoginFields(); loaded = true }
            catch { self.error = error.localizedDescription }
        }
        .confirmationDialog("删除此邮箱的本机密码和验证器密钥？", isPresented: $deleting, titleVisibility: .visible) {
            Button("确认删除", role: .destructive) {
                do { try LoginFields().save(email); dismiss() } catch { self.error = error.localizedDescription }
            }
        }
    }
}
