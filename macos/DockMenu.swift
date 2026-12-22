import SwiftUI

struct MenuLabel: View {
    @ObservedObject var workspace: Workspace
    @AppStorage("menuQuota") private var quota = true
    @AppStorage("menuWeek") private var week = true
    @AppStorage("menuAllInstances") private var all = true

    private var items: [Instance] {
        if all { return Array(workspace.menuInstances.prefix(3)) }
        return [workspace.current ?? workspace.active.first(where: { $0.pid != nil }) ?? workspace.active.first]
            .compactMap { $0 }
    }

    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let title = statusText()
        Image(nsImage: statusImage(title)).accessibilityLabel("CodexDock " + title.string)
    }

    private func statusText() -> NSAttributedString {
        let title = NSMutableAttributedString()
        let ink = scheme == .dark ? NSColor.white : NSColor.black
        let orange = scheme == .dark ? NSColor.systemOrange : NSColor(srgbRed: 0.70, green: 0.32, blue: 0.04, alpha: 1)
        func add(_ text: String, _ color: NSColor? = nil, size: CGFloat = 12) {
            title.append(NSAttributedString(string: text, attributes: [
                .font: NSFont.systemFont(ofSize: size, weight: .medium), .foregroundColor: color ?? ink
            ]))
        }
        func separator() {
            if title.length > 0 { add("   │   ", ink.withAlphaComponent(0.35)) }
        }
        if quota {
            for item in items {
                separator()
                let q = workspace.quotaInfo(item)?.limits
                add(all ? String(item.name.prefix(8)) + "  " : "5h ")
                add(percent(q?.short), (q?.short ?? 100) <= 10 ? orange : ink)
                if week {
                    add(all ? " / " : "   ·   周 ")
                    add(percent(q?.week), (q?.week ?? 100) <= 10 ? orange : ink)
                }
            }
            if all && workspace.menuInstances.count > 3 { add("  +\(workspace.menuInstances.count - 3)") }
        }
        let counts = workspace.menuSessionTotals
        if counts.waiting + counts.running > 0 {
            separator()
            if counts.waiting > 0 { add("●", orange, size: 8); add("  待处理 \(counts.waiting)") }
            if counts.running > 0 {
                if counts.waiting > 0 { add("  ") }
                add("●", NSColor.systemBlue, size: 8)
                add("  进行中 \(counts.running)")
            }
        }
        return title
    }

    private func statusImage(_ title: NSAttributedString) -> NSImage {
        let width = min(ceil(title.size().width) + 23, (NSScreen.main?.frame.width ?? 1280) * 0.49)
        let icon = NSImage(size: NSSize(width: width, height: 20))
        icon.lockFocus()
        let markRect = NSRect(x: 1, y: 2, width: 16, height: 16)
        if let mark = NSImage(named: "MenuMark") {
            mark.draw(in: markRect)
            (scheme == .dark ? NSColor.white : NSColor.black).setFill()
            markRect.fill(using: .sourceAtop)
        } else {
            DockInk.logo.draw(in: markRect)
        }
        title.draw(in: NSRect(x: 22, y: (20 - title.size().height) / 2, width: width - 22, height: 18))
        icon.unlockFocus()
        icon.isTemplate = title.length == 0
        return icon
    }
}

struct DockMenu: View {
    @ObservedObject var workspace: Workspace
    @Environment(\.openWindow) private var openWindow
    @State private var selected: String?
    @State private var hover: String?
    var body: some View {
        VStack(spacing: 0) {
            HStack {
                DockLogo(size: 26)
                Text("CodexDock").font(.system(size: 16, weight: .bold))
                Spacer()
                if let last = workspace.active.compactMap({ workspace.quotaInfo($0)?.updated }).max() {
                    Text("更新于 " + Date(timeIntervalSince1970: last).formatted(date: .omitted, time: .shortened))
                        .font(.system(size: 12)).foregroundStyle(DockInk.muted)
                }
            }.frame(height: 30)
            if workspace.active.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    Text("还没有实例").font(.system(size: 14, weight: .semibold))
                    Text("添加账号并绑定实例后，即可查看剩余额度。")
                        .font(.system(size: 12)).foregroundStyle(DockInk.muted)
                    command("新建实例", "plus") {
                        workspace.newInstanceRequested = true
                        show("overview")
                    }.disabled(workspace.state == nil || workspace.busy)
                }.padding(.top, 14).frame(height: 114)
            } else {
                if workspace.menuTracking { sessionStatus }
                Divider().padding(.vertical, 8)
                HStack {
                    Text("我的实例")
                    Spacer()
                    Text("5 小时剩余")
                    Text("本周剩余").frame(width: 64)
                }.padding(.trailing, 24).font(.system(size: 11)).foregroundStyle(DockInk.muted).frame(height: 24)
                ScrollView {
                    VStack(spacing: 0) {
                        ForEach(Array(workspace.active.enumerated()), id: \.element.id) { index, item in
                            row(item, index + 1)
                        }
                    }
                }.frame(height: CGFloat(min(4, workspace.active.count)) * 52)
            }
            Divider().padding(.vertical, 6)
            command("显示工作台", "desktopcomputer") { show(nil) }
            command("账号库", "person.2") { show("library") }
            if !workspace.active.isEmpty {
                command("任务记录", "clock.arrow.circlepath") { show("activities") }
                command("会话总览", "bubble.left") { show("sessions") }
                command("会话恢复", "arrow.counterclockwise.circle") { show("recovery") }
                command("刷新全部额度", "arrow.clockwise") { workspace.enqueue(workspace.refreshTargets) }
                    .disabled(workspace.refreshTargets.isEmpty || workspace.state?.cli == nil)
            }
            Divider().padding(.vertical, 5)
            command("设置…", "slider.horizontal.3", "⌘ ,") { show("settings") }
            command("退出 CodexDock", "rectangle.portrait.and.arrow.right", "⌘ Q") { NSApp.terminate(nil) }
        }.padding(.horizontal, 16).padding(.vertical, 12).frame(width: 344)
            .background(DockInk.paper.opacity(0.96)).foregroundStyle(DockInk.ink)
            .task(id: hover) {
                guard let hover, workspace.active.contains(where: { $0.id == hover }), selected == nil else { return }
                do { try await Task.sleep(for: .milliseconds(320)) } catch { return }
                if !Task.isCancelled && selected == nil { selected = hover }
            }
            .onDisappear {
                selected = nil
                hover = nil
            }
    }

    private var sessionStatus: some View {
        HStack {
            let totals = workspace.menuSessionTotals
            if totals.waiting > 0 {
                Circle().fill(DockInk.orange).frame(width: 6, height: 6)
                Text("待处理 \(totals.waiting)")
            }
            if totals.running > 0 {
                Circle().fill(DockInk.blue).frame(width: 6, height: 6)
                Text("进行中 \(totals.running)")
            }
            if totals.waiting + totals.running == 0 {
                if workspace.menuCountsExpired {
                    Label("会话计数已过期", systemImage: "info.circle").foregroundStyle(DockInk.orange)
                } else if workspace.active.contains(where: { $0.pid != nil && workspace.counts(for: $0) == nil }) {
                    Text("会话状态暂不可用").foregroundStyle(DockInk.muted)
                } else {
                    Text("暂无进行中的会话").foregroundStyle(DockInk.muted)
                }
            }
            Spacer()
            Button("刷新会话状态") { workspace.refreshMenuSessions(force: true) }.buttonStyle(.plain)
                .foregroundStyle(DockInk.blue)
                .disabled(workspace.state?.cli == nil || !workspace.active.contains { $0.pid != nil })
        }.font(.system(size: 12)).frame(height: 32)
    }

    private func row(_ item: Instance, _ number: Int) -> some View {
        let q = workspace.quotaInfo(item)?.limits
        return Button {
            selected = item.id
        } label: {
            HStack(spacing: 9) {
                UnitNumber(number: number, size: 28)
                VStack(alignment: .leading, spacing: 4) {
                    Text(item.name).font(.system(size: 13, weight: .semibold)).lineLimit(1)
                    HStack(spacing: 5) {
                        Circle().fill(item.pid == nil ? DockInk.muted : DockInk.green).frame(width: 6, height: 6)
                        Text(workspace.desktopStatus(item)).font(.system(size: 11)).foregroundStyle(DockInk.muted)
                    }
                }
                Spacer(minLength: 0)
                value(q?.short)
                value(q?.week)
                Image(systemName: "chevron.right").font(.caption).foregroundStyle(DockInk.muted)
            }.padding(.horizontal, 4).frame(height: 52).contentShape(Rectangle())
                .background(
                    selected == item.id || hover == item.id ? DockInk.tint : Color.clear,
                    in: RoundedRectangle(cornerRadius: 8))
        }.buttonStyle(.plain).onHover { hover = $0 ? item.id : nil }
            .popover(
                isPresented: Binding(
                    get: { selected == item.id }, set: { if !$0 && selected == item.id { selected = nil } }),
                arrowEdge: .leading
            ) {
                instanceCommands(item, number)
            }
    }

    func instanceCommands(_ item: Instance, _ number: Int) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                UnitNumber(number: number, size: 25)
                Text(item.name).font(.system(size: 13, weight: .semibold)).lineLimit(1).truncationMode(.middle)
            }
            Text(workspace.quotaInfo(item)?.email ?? workspace.related(item)?.email ?? "未绑定账号").font(.system(size: 13))
                .foregroundStyle(DockInk.muted)
                .lineLimit(1).padding(.vertical, 7)
            if item.pid == nil {
                Text("已停止，启动后才能读取会话").font(.system(size: 12))
            } else if let counts = workspace.counts(for: item) {
                Text("待处理 \(counts.waiting)     进行中 \(counts.running)").font(.system(size: 12))
            } else if workspace.menuTracking {
                Text("会话状态暂不可用").font(.system(size: 12)).foregroundStyle(DockInk.muted)
            }
            Divider().padding(.vertical, 7)
            command("查看账号与额度", "person.crop.circle") { show(item.id) }
            command("最近会话", "bubble.left") { show(item.id, 1) }
            command(item.pid == nil ? "启动实例" : "定位窗口", item.pid == nil ? "play" : "viewfinder") { workspace.openInstance(item) }
                .disabled(
                    !workspace.canOpenInstance(item) || workspace.busy)
            command("启动 CLI", "terminal") { workspace.run(["terminal", item.id]) }.disabled(
                workspace.state?.cli == nil || workspace.busy)
            command("刷新额度", "arrow.clockwise") { workspace.enqueue([item]) }
                .disabled(!item.hasLogin || workspace.occupied(item) || workspace.state?.cli == nil)
        }.padding(.horizontal, 16).padding(.vertical, 13).frame(width: 264, height: 278, alignment: .top).foregroundStyle(DockInk.ink)
    }

    private func value(_ n: Double?) -> some View {
        Text(percent(n)).font(.system(size: 14, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.75)
            .foregroundStyle((n ?? 100) <= 10 ? DockInk.orange : DockInk.ink).frame(width: 55, alignment: .trailing)
    }
    private func command(_ title: String, _ icon: String, _ shortcut: String = "", action: @escaping () -> Void)
        -> some View
    {
        Button(action: action) {
            HStack(spacing: 10) {
                Image(systemName: icon).frame(width: 16).foregroundStyle(DockInk.muted)
                Text(title).font(.system(size: 13, weight: .medium))
                Spacer()
                Text(shortcut).foregroundStyle(DockInk.muted)
            }.padding(.horizontal, 4).frame(height: 30).contentShape(Rectangle())
                .background(hover == title ? DockInk.tint : Color.clear, in: RoundedRectangle(cornerRadius: 6))
        }.buttonStyle(.plain).onHover { hover = $0 ? title : nil }
    }
    private func show(_ page: String?, _ tab: Int = 0) {
        selected = nil
        if let page {
            workspace.selection = page
            workspace.detailTab = tab
        }
        openWindow(id: "workspace")
        NSApp.activate()
    }
}
