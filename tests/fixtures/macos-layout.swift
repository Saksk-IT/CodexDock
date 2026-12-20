// The layout host has its own bundle identifier and no account helper.
import SwiftUI

struct LayoutProbe: View {
    let name: String
    var body: some View {
        GeometryReader { proxy in
            Color.clear.onChange(of: proxy.frame(in: .global), initial: true) { _, frame in
                LayoutTest.frames[name] = frame
            }
        }
    }
}

@MainActor
enum LayoutTest {
    static var frames = [String: CGRect]()

    static func verifyPaths() throws {
        let buttons = ["项目目录", "实例目录", "桌面版", "Codex CLI"].compactMap { frames[$0] }
        guard buttons.count == 4, let first = buttons.first, let divider = frames["divider"],
              abs(divider.minX - 220) <= 1, divider.width <= 1,
              buttons.allSatisfy({ abs($0.midX - first.midX) <= 0.5 && $0.width >= 22 && $0.height >= 22 })
        else { throw LaunchError(message: "目录按钮或分栏未对齐 \(frames)") }
    }

    static func capture(_ view: NSView, page: String) throws {
        view.layoutSubtreeIfNeeded()
        guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
            throw LaunchError(message: "窗口渲染失败")
        }
        view.cacheDisplay(in: view.bounds, to: bitmap)
        guard let data = bitmap.representation(using: .png, properties: [:]) else {
            throw LaunchError(message: "无法编码界面")
        }
        try data.write(to: URL(fileURLWithPath: "target/layout/\(page).png"))
    }

    static func panel<Content: View>(_ view: Content, page: String, size: NSSize) async throws {
        let panel = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: .borderless,
                             backing: .buffered, defer: false)
        let content = NSHostingView(rootView: view
            .frame(width: size.width, height: size.height)
            .background(Color(nsColor: .windowBackgroundColor)))
        panel.contentView = content
        panel.setContentSize(size)
        panel.orderFront(nil)
        defer { panel.orderOut(nil) }
        try await Task.sleep(for: .milliseconds(350))
        try capture(content, page: page)
    }

    static func run(_ workspace: Workspace) async {
        do {
            guard !Updates.version.isEmpty,
                  let url = Bundle.main.url(forResource: "CodexDock", withExtension: "icns"),
                  let icon = NSImage(contentsOf: url) else {
                throw LaunchError(message: "无法读取安装包版本或图标")
            }
            NSApp.applicationIconImage = icon
            let base = "/Library/Application Support/CodexDock/instances/"
            let app = "/Applications/ChatGPT.app"
            let a = Instance(id: "a", name: "codex", project: nil, home: base + "47a67bc0-cc00-4000-8000-bc30f7000000",
                workdir: "/Applications", pid: 1234, options: Options(group: "开发"), hasLogin: true)
            let b = Instance(id: "b", name: "文档项目", project: nil, home: base + "b",
                workdir: "/Applications", pid: nil, options: Options(flagged: true), hasLogin: false)
            workspace.state = Snapshot(instances: [a, b], desktop: app, desktopError: nil,
                cli: app + "/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
                cliError: nil, models: [], efforts: ["medium"])
            let now = Date().timeIntervalSince1970
            let limits = Limits(short: 72.5, week: 48, shortReset: now + 9000, weekReset: now + 325000,
                                allowed: true, credits: 1, expiry: nil)
            workspace.accounts[a.id] = Account(email: "example@example.invalid", plan: "Plus",
                workspace: "开发", updated: now, limits: limits, warning: nil, message: nil, reply: nil,
                daily: (10...23).map { UsageDay(date: "2026-01-\($0)", tokens: ($0 * 179) % 1400 + 200) })
            workspace.selection = a.id
            try await Task.sleep(for: .milliseconds(650))
            guard let window = NSApp.windows.first(where: { $0.contentView != nil && $0.frame.width > 600 }) else {
                throw LaunchError(message: "未找到工作台窗口")
            }
            for (page, tab, width, height) in [("paths", 2, 940, 620), ("paths-small", 2, 800, 540), ("account", 0, 800, 540),
                                               ("library", 0, 800, 540), ("routes", 0, 940, 620)] {
                workspace.selection = tab == 2 || page == "account" ? a.id : page
                workspace.detailTab = tab
                NSApp.appearance = NSAppearance(named: page == "library" ? .darkAqua : .aqua)
                window.appearance = NSApp.appearance
                window.setContentSize(NSSize(width: width, height: height))
                try await Task.sleep(for: .milliseconds(420))
                guard var view = window.contentView else { throw LaunchError(message: "窗口内容为空") }
                while let parent = view.superview { view = parent }
                try capture(view, page: page)
                if tab == 2 { try verifyPaths() }
            }
            try await panel(UpdateSettings(), page: "about", size: NSSize(width: 550, height: 490))
            try await panel(EmailImportView(workspace: workspace, imported: {}), page: "contacts",
                            size: NSSize(width: 470, height: 365))
            exit(0)
        } catch {
            print(error.localizedDescription)
            exit(1)
        }
    }
}
