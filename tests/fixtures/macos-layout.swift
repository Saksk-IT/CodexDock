// Compiled only for CI. The layout run has no helper and never reads account data.
import SwiftUI

@MainActor
enum LayoutTest {
    static func run(_ workspace: Workspace) async {
        do {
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
            for (page, tab, width, height) in [("paths", 2, 940, 620), ("account", 0, 800, 540),
                                               ("library", 0, 800, 540), ("routes", 0, 940, 620)] {
                workspace.selection = ["paths","account"].contains(page) ? a.id : page
                workspace.detailTab = tab
                NSApp.appearance = NSAppearance(named: page == "library" ? .darkAqua : .aqua)
                window.appearance = NSApp.appearance
                window.setContentSize(NSSize(width: width, height: height))
                try await Task.sleep(for: .milliseconds(420))
                guard var view = window.contentView else { throw LaunchError(message: "窗口内容为空") }
                while let parent = view.superview { view = parent }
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
            exit(0)
        } catch {
            print(error.localizedDescription)
            exit(1)
        }
    }
}
