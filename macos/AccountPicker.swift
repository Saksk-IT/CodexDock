import SwiftUI

struct BindingSheet: View {
    @ObservedObject var workspace: Workspace
    var unit: Instance?
    var account: Instance?
    var initialAccount: String?
    var initialStart = false
    var startTerminal = false
    @Environment(\.dismiss) private var dismiss
    @State private var selection: String?
    @State private var search = ""
    @State private var sorting = 0
    @State private var showFilters = false
    private let orderNames = ["按 5 小时剩余排序", "按本周剩余排序", "按推荐顺序排序"]
    @State private var onlyEligible = false
    @State private var includeOthers = false
    @State private var rule = SwitchRule()
    @State private var startAfter = false
    @State private var clients: DesktopClients?
    @State private var checkedID: String?
    @State private var problem: String?
    @State private var attempt = 0
    @State private var request: SwitchRequest?
    @State private var submitting = false
    @State private var now = Date()

    private var target: Instance? {
        workspace.active.first { $0.id == (unit?.id ?? selection) }
    }

    private var incoming: Instance? {
        workspace.pool.first { $0.id == (account?.id ?? selection) }
    }

    private var live: Bool { clients.map { !$0.idle } ?? (target?.pid != nil) }
    private var action: String {
        if live { return "切换并重启" }
        if startAfter || startTerminal { return "绑定并启动" }
        return target?.hasLogin == true ? "切换账号" : "绑定账号"
    }

    private var instances: [Instance] {
        workspace.active.filter { row in
            search.isEmpty || [row.name, row.project, workspace.related(row)?.name, workspace.quotaInfo(row)?.email]
                .compactMap { $0 }.contains { $0.localizedCaseInsensitiveContains(search) }
        }
    }

    private func ready(_ rows: [SwitchChoice]) -> Bool {
        guard !workspace.busy, !submitting, problem == nil, let target, let incoming,
              checkedID == target.id, clients?.matches(target) == true, workspace.readyForSwitch(target),
              !workspace.occupied(incoming), incoming.binding != nil, incoming.hasLogin else { return false }
        if unit == nil { return instances.contains { $0.id == target.id } }
        return rows.contains { $0.id == incoming.id && $0.selectable }
    }

    private func check(_ row: Instance?) async {
        guard !submitting else { return }
        clients = nil
        checkedID = nil
        problem = nil
        guard let row else { return }
        #if LAYOUT_TEST
        clients = DesktopClients(desktop: row.pid.map { .init(pid: $0, started: row.started ?? 0) }, skydive: [])
        checkedID = row.id
        #else
        do {
            let scope = try await DesktopClients.inspect(row.id)
            guard !Task.isCancelled, row.id == target?.id, !submitting else { return }
            guard scope.matches(row) else { throw LaunchError(message: "实例运行状态已变化，请重新检查。") }
            clients = scope
            checkedID = row.id
        } catch {
            if !Task.isCancelled && !submitting { problem = error.localizedDescription }
        }
        #endif
    }

    private func confirm(_ change: SwitchRequest) {
        submitting = true
        Task {
            defer { submitting = false }
            do {
                try await workspace.switchAccount(change)
                dismiss()
                if startTerminal && !change.restart,
                   let saved = workspace.active.first(where: { $0.id == change.target.id && $0.accountId == change.account.id }) {
                    workspace.openInstance(saved)
                }
            } catch {
                clients = nil
                checkedID = nil
                problem = error.localizedDescription
            }
        }
    }

    private func warning(_ change: SwitchRequest) -> String {
        var lines = ["把「\(change.account.email ?? change.account.name)」绑定到「\(change.target.name)」。"]
        if change.account.options.flagged { lines.append("所选账号已标记为降智，不在推荐范围内。") }
        if !change.clients.idle {
            lines.append("请先保存工作。将退出此实例关联的 Skydive 和桌面版，超时后强制关闭，未保存的内容可能丢失。换号后将重新启动桌面版。")
        }
        if change.target.hasLogin { lines.append("原账号将回到账号库。") }
        if startTerminal { lines.append("绑定后将启动 CLI。") }
        lines.append("新账号可访问此实例的项目和会话。")
        return lines.joined(separator: "\n")
    }

    var body: some View {
        let all = unit == nil ? [] : (target.map { workspace.choices(for: $0, rule: rule, now: now) } ?? [])
        let rows = displayed(all)
        let best = all.first { $0.fit == .ready }?.id
        VStack(spacing: 0) {
            header
            DockInk.line.frame(height: 1)
            VStack(spacing: 0) {
                identity
                DockInk.line.frame(height: 1)
                if unit == nil {
                    DockSearchField(prompt: "搜索实例、项目或当前账号", text: $search).frame(height: 72)
                } else {
                    filters(all, count: rows.count)
                    columns
                }
                ScrollViewReader { scrolling in
                    ScrollView {
                        LazyVStack(spacing: 0) {
                            if unit == nil {
                                ForEach(instances) { row in instanceRow(row) }
                            } else {
                                ForEach(rows) { row in choiceRow(row, best: row.id == best) }
                            }
                        }
                    }
                    .onAppear {
                        if let selection { scrolling.scrollTo(selection, anchor: .center) }
                    }
                    .onChange(of: selection) { old, selected in
                        if old == nil, let selected { scrolling.scrollTo(selected, anchor: .center) }
                    }
                    .overlay {
                        if unit == nil ? instances.isEmpty : rows.isEmpty {
                            Text(!search.isEmpty || onlyEligible ? "没有匹配的结果" :
                                 (unit == nil ? "请先从侧栏新建实例" : "请先在账号库添加并授权其他账号"))
                                .foregroundStyle(DockInk.muted)
                        }
                    }
                }
                DockInk.line.frame(height: 1)
                notice
            }.padding(.horizontal, 26)
            DockInk.line.frame(height: 1)
            footer(rows)
        }.font(.system(size: 13)).foregroundStyle(DockInk.ink)
            .frame(width: 750, height: 640).background(DockInk.panel)
        .onAppear {
            if let unit {
                if let plan = try? RecoveryPlan.load(unit.id) {
                    rule = SwitchRule(short: plan.short, week: plan.week)
                }
                let available = workspace.choices(for: unit, rule: rule, now: now)
                if let initialAccount {
                    selection = available.first { $0.id == initialAccount && $0.selectable }?.id
                    startAfter = initialStart
                } else { selection = available.first { $0.fit == .ready }?.id }
            }
        }
        .task(id: "\(target?.id ?? "")-\(target?.pid ?? 0)-\(target?.started ?? 0)-\(attempt)") {
            await check(target)
        }
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(15))
                if !Task.isCancelled { now = Date() }
            }
        }
        .onChange(of: workspace.refreshSummary?.completed) { _, _ in now = Date() }
        .disabled(submitting || workspace.busy)
        .interactiveDismissDisabled(submitting || workspace.busy)
        .alert(item: $request) { change in
            let title = Text(!change.clients.idle ? "切换并重启" :
                                (change.restart ? "绑定并启动" : (change.target.hasLogin ? "切换账号" : "绑定账号")))
            return Alert(title: title, message: Text(warning(change)),
                         primaryButton: change.clients.idle ? .default(title) { confirm(change) } :
                            .destructive(title) { confirm(change) }, secondaryButton: .cancel(Text("取消")))
        }
    }

    private func displayed(_ all: [SwitchChoice]) -> [SwitchChoice] {
        let spare = Set(workspace.authorizedPool.map(\.id))
        let matching = all.filter { choice in
            let available = spare.contains(choice.id)
            return (includeOthers || available) && (!onlyEligible || choice.fit == .ready) && choice.matches(search)
        }
        guard sorting != 2 else { return matching }
        func key(_ choice: SwitchChoice) -> Double {
            let q = choice.info?.limits
            return SharedCore.accountSortKey(sorting == 0 ? q?.short : q?.week)
        }
        return matching.sorted { key($0) < key($1) }
    }

    private var header: some View {
        HStack {
            Text(unit == nil ? "选择实例" : (target?.hasLogin == true ? "切换账号" : "选择账号"))
                .font(.system(size: 20, weight: .bold))
            Spacer()
            Button { dismiss() } label: {
                Image(systemName: "xmark").font(.system(size: 14)).frame(width: 26, height: 26)
            }.buttonStyle(.plain).foregroundStyle(DockInk.muted).accessibilityLabel("关闭")
        }.padding(.horizontal, 26).frame(height: 68)
    }

    private var identity: some View {
        HStack(spacing: 10) {
            let item = unit == nil ? incoming : target
            let info = item.flatMap { workspace.quotaInfo($0) }
            let identity = item.flatMap { unit == nil ? $0 : workspace.related($0) }
            let email = info?.email ?? identity?.email ?? identity?.name ?? "未绑定"
            if let unit {
                UnitNumber(number: (workspace.active.firstIndex { $0.id == unit.id } ?? 0) + 1, size: 28)
                Text(unit.name).lineLimit(1).truncationMode(.middle).font(.system(size: 15, weight: .semibold))
                    .frame(width: 106, alignment: .leading).help(unit.name)
            } else {
                Text("待绑定账号").fontWeight(.semibold)
            }
            Text(email).lineLimit(1).truncationMode(.middle).foregroundStyle(DockInk.muted).help(email)
            Spacer()
            if let value = info?.limits?.short {
                Text("5 小时剩余 \(percent(value))").font(.system(size: 12)).foregroundStyle(DockInk.blue)
                    .padding(.horizontal, 8).frame(height: 24).background(DockInk.tint, in: RoundedRectangle(cornerRadius: 6))
            }
        }.padding(.trailing, 4).frame(height: 68)
    }

    private func filters(_ all: [SwitchChoice], count: Int) -> some View {
        HStack(spacing: 12) {
            Text("备用账号").font(.system(size: 16, weight: .bold))
            Text("\(count) 个").font(.system(size: 12)).foregroundStyle(DockInk.muted)
            if onlyEligible || includeOthers || !search.isEmpty {
                Button("清除筛选") { onlyEligible = false; includeOthers = false; search = "" }.buttonStyle(.plain).foregroundStyle(DockInk.blue)
            }
            Spacer()
            if let run = workspace.refreshSummary, !run.finished {
                ProgressView().controlSize(.small)
                Text("\(run.completed) / \(run.total)").monospacedDigit()
            }
            DockMenuField(title: orderNames[sorting], width: 209) {
                ForEach(orderNames.indices, id: \.self) { i in Button(orderNames[i]) { sorting = i } }
                Divider()
                Button("搜索与筛选…") { showFilters = true }.keyboardShortcut("f")
                Button("刷新额度") { workspace.enqueue(workspace.authorizedPool) }
                    .disabled(workspace.state?.cli == nil || workspace.refreshSummary?.finished == false)
            }.popover(isPresented: $showFilters) {
                VStack(alignment: .leading, spacing: 14) {
                    DockSearchField(prompt: "搜索名称、邮箱、分组或标签", text: $search)
                    EditorCheck(title: "同时显示已绑定和待处理的账号", checked: $includeOthers)
                    EditorCheck(title: "只显示符合规则的账号（\(all.filter { $0.fit == .ready }.count) 个）", checked: $onlyEligible)
                    Text("5 小时 > \(rule.short)%   本周 > \(rule.week)%   ·  10 分钟内更新")
                        .foregroundStyle(DockInk.muted)
                }.padding(18).frame(width: 360)
            }
        }.padding(.top, 12).frame(height: 58)
    }

    private var columns: some View {
        HStack(spacing: 0) {
            Text("账号").frame(width: 270, alignment: .leading)
            Text("5 小时剩余").frame(width: 131, alignment: .leading)
            Text("本周剩余").frame(width: 132, alignment: .leading)
            Text("可用状态")
        }.font(.system(size: 12, weight: .medium)).foregroundStyle(DockInk.muted)
            .padding(.leading, 34).frame(maxWidth: .infinity, alignment: .leading).frame(height: 39)
    }

    private func quota(_ value: Double?, _ color: Color) -> some View {
        HStack(spacing: 7) {
            Text(percent(value)).font(.system(size: 14, weight: .semibold)).lineLimit(1)
                .minimumScaleFactor(0.76).frame(width: 40, alignment: .leading)
            MeterLine(value: value, tone: color, height: 5).frame(width: 60)
        }.frame(width: 131, alignment: .leading)
    }

    private func choiceRow(_ row: SwitchChoice, best: Bool) -> some View {
        let item = row.item
        let email = item.email ?? row.info?.email ?? item.name
        let title = best ? "推荐" : (row.fit == .ready ? "可用" : (row.fit == .flagged ? "降智 · 仅手动" : row.reason))
        let color = best ? DockInk.palette[0] : (row.fit == .ready || !row.selectable ? DockInk.muted : DockInk.orange)
        let details = [email, item.name == email ? nil : item.name, row.info?.plan, row.info?.workspace,
                       item.options.group.isEmpty ? nil : item.options.group, row.reason].compactMap { $0 }.joined(separator: " · ")
        return option(item, selectable: row.selectable) {
            Text(email).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                .padding(.trailing, 10).frame(width: 270, alignment: .leading)
            quota(row.info?.limits?.short, DockInk.palette[0])
            quota(row.info?.limits?.week, DockInk.palette[1]).padding(.trailing, 1)
            Text(title).font(.system(size: 12, weight: .medium)).lineLimit(1)
                .padding(.horizontal, 8).frame(height: 22).foregroundStyle(color)
                .background(color.opacity(0.10), in: RoundedRectangle(cornerRadius: 6))
        }.help(details)
    }

    private func instanceRow(_ row: Instance) -> some View {
        option(row, selectable: workspace.readyForSwitch(row)) {
            VStack(alignment: .leading, spacing: 4) {
                Text(row.name).fontWeight(.semibold).lineLimit(1).truncationMode(.middle)
                Text(workspace.related(row)?.name ?? (row.hasLogin ? "原登录待核对" : "未绑定"))
                    .lineLimit(1).truncationMode(.middle).foregroundStyle(DockInk.muted)
            }.frame(maxWidth: .infinity, alignment: .leading)
            Text(workspace.occupied(row) ? "任务中" : workspace.desktopStatus(row))
                .foregroundStyle(DockInk.muted).padding(.trailing, 18)
            if let limits = workspace.quotaInfo(row)?.limits {
                quota(limits.short, DockInk.palette[0])
                quota(limits.week, DockInk.palette[1])
            }
        }
    }

    private func option<Content: View>(_ item: Instance, selectable: Bool, @ViewBuilder content: () -> Content) -> some View {
        let selected = selection == item.id
        let shape = RoundedRectangle(cornerRadius: 9)
        return Button {
            selection = item.id
            if problem != nil { attempt += 1 }
        } label: {
            HStack(spacing: 0) {
                Image(systemName: selected ? "circle.inset.filled" : "circle")
                    .foregroundStyle(selected ? DockInk.blue : DockInk.muted).font(.system(size: 15))
                    .frame(width: 34)
                content()
                Spacer(minLength: 0)
            }.padding(.trailing, 7).frame(height: 53)
                .background(selected ? DockInk.tint.opacity(0.55) : Color.clear, in: shape)
                .overlay { if selected { shape.strokeBorder(DockInk.blue.opacity(0.22)) } }
                .contentShape(shape)
        }.buttonStyle(.plain).disabled(!selectable).frame(height: 57)
            .overlay(alignment: .bottom) { if !selected { DockInk.line.frame(height: 1).padding(.horizontal, 3) } }
            .accessibilityAddTraits(selected ? [.isSelected] : [])
    }

    private var notice: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let problem {
                HStack {
                    Label(problem, systemImage: "exclamationmark.triangle").foregroundStyle(DockInk.orange)
                        .lineLimit(3).help(problem)
                    Spacer()
                    Button("重新检查") {
                        workspace.run { message in
                            if let message { self.problem = message } else { attempt += 1 }
                        }
                    }.buttonStyle(DockButton()).fixedSize()
                }
            } else if submitting || (target != nil && checkedID == nil) {
                HStack {
                    ProgressView().controlSize(.small)
                    Text(target.flatMap { workspace.desktopProgress[$0.id]?.rawValue } ?? "正在检查实例…")
                }
            } else if live {
                Text("请先保存工作。切换会关闭当前实例并重新启动，项目和会话保留。")
                Text("若退出超时，将强制关闭关联的客户端。").foregroundStyle(DockInk.orange)
            } else if startTerminal {
                Text("绑定后启动 CLI")
            } else if workspace.state?.desktop != nil {
                EditorCheck(title: "绑定后启动桌面版", checked: $startAfter)
            } else {
                Text("新账号可访问此实例的项目和会话。")
            }
        }.foregroundStyle(DockInk.text).padding(.top, 18).frame(maxWidth: .infinity, alignment: .leading)
            .frame(height: 102, alignment: .top)
    }

    private func footer(_ rows: [SwitchChoice]) -> some View {
        HStack(spacing: 10) {
            Spacer()
            Button("取消") { dismiss() }.buttonStyle(DockButton(width: 76)).keyboardShortcut(.cancelAction)
            Button(action) {
                guard ready(rows), let target, let incoming, let clients else { return }
                request = SwitchRequest(target: target, account: incoming, clients: clients,
                                        bundle: workspace.state?.desktop, restart: live || startAfter)
            }.buttonStyle(DockButton(kind: .main, width: 122)).keyboardShortcut(.defaultAction).disabled(!ready(rows))
        }.padding(.horizontal, 24).frame(height: 67)
    }
}
