import SwiftUI

struct BindingSheet: View {
    @ObservedObject var workspace: Workspace
    var unit: Instance?
    var account: Instance?
    @Environment(\.dismiss) private var dismiss
    @State private var selection: String?
    @State private var search = ""
    @State private var onlyEligible = false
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
        if startAfter { return "绑定并启动" }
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
        lines.append("新账号可访问此实例的项目和会话。")
        return lines.joined(separator: "\n")
    }

    var body: some View {
        let all = unit == nil ? [] : (target.map { workspace.choices(for: $0, rule: rule, now: now) } ?? [])
        let rows = all.filter { (!onlyEligible || $0.fit == .ready) && $0.matches(search) }
        let best = all.first { $0.fit == .ready }?.id
        VStack(alignment: .leading, spacing: 12) {
            header
            filters(all)
            ScrollView {
                LazyVStack(spacing: 6) {
                    if unit == nil {
                        ForEach(instances) { row in instanceRow(row) }
                    } else {
                        ForEach(rows) { row in choiceRow(row, best: row.id == best) }
                    }
                }.padding(2)
            }
            .overlay {
                if unit == nil ? instances.isEmpty : rows.isEmpty {
                    Text(!search.isEmpty || onlyEligible ? "没有匹配的结果" :
                         (unit == nil ? "请先从侧栏新建实例" : "请先在账号库添加并授权其他账号"))
                        .foregroundStyle(.secondary)
                }
            }
            Divider()
            footer(rows)
        }.padding(20).frame(width: 684, height: 516)
        .onAppear {
            if let unit {
                if let plan = try? RecoveryPlan.load(unit.id) {
                    rule = SwitchRule(short: plan.short, week: plan.week)
                }
                selection = workspace.choices(for: unit, rule: rule, now: now).first { $0.fit == .ready }?.id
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

    private var header: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(unit == nil ? "选择实例" : (target?.hasLogin == true ? "切换账号" : "选择账号"))
                    .font(.title2.bold()).fixedSize()
                if let unit {
                    Text(unit.name).lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary)
                }
                Spacer()
                if live {
                    Label("切换后重启", systemImage: "arrow.clockwise").foregroundStyle(.secondary).fixedSize()
                }
            }
            if let item = unit != nil ? target : incoming {
                let info = workspace.quotaInfo(item)
                let identity = unit != nil ? workspace.related(item) : item
                HStack(spacing: 14) {
                    VStack(alignment: .leading, spacing: 5) {
                        HStack {
                            Text(unit != nil ? "当前账号" : "待绑定账号").foregroundStyle(.secondary)
                            if let plan = info?.plan { Text(plan).fontWeight(.medium) }
                        }.font(.callout)
                        let name = info?.email ?? identity?.email ?? identity?.name ?? "未绑定"
                        Text(name).fontWeight(.medium).lineLimit(1).truncationMode(.middle).help(name)
                    }.frame(maxWidth: .infinity, alignment: .leading)
                    if let limits = info?.limits { QuotaPair(limits: limits) }
                }.frame(minHeight: 57).padding(.horizontal, 14).padding(.vertical, 10)
                    .background(.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 9))
            }
        }
    }

    @ViewBuilder
    private func filters(_ all: [SwitchChoice]) -> some View {
        HStack {
            TextField(unit == nil ? "搜索实例、项目或当前账号" : "搜索名称、邮箱、分组或标签", text: $search)
                .textFieldStyle(.roundedBorder)
            if unit != nil {
                Picker("候选账号", selection: $onlyEligible) {
                    Text("全部").tag(false)
                    Text("符合规则").tag(true)
                }.labelsHidden().pickerStyle(.segmented).frame(width: 144)
                Button("刷新额度") { workspace.enqueue(workspace.pool.filter(\.hasLogin)) }
                    .disabled(workspace.state?.cli == nil || workspace.refreshSummary?.finished == false)
            }
        }
        if unit != nil {
            let count = all.filter { $0.fit == .ready }.count
            HStack(spacing: 6) {
                Text(count == 0 ? "暂无符合规则的账号" : "符合规则 \(count) 个")
                    .fontWeight(.medium)
                Text("·  5 小时 > \(rule.short)%   本周 > \(rule.week)%   ·  10 分钟内更新")
                    .foregroundStyle(.secondary)
                Spacer()
                if let run = workspace.refreshSummary, !run.finished {
                    ProgressView().controlSize(.small)
                    Text("\(run.completed) / \(run.total)").monospacedDigit()
                } else {
                    Text("空闲 \(workspace.pool.count) 个").foregroundStyle(.secondary)
                }
            }.font(.callout)
        }
    }

    private func choiceRow(_ row: SwitchChoice, best: Bool) -> some View {
        let item = row.item
        let info = row.info
        let name = item.name
        let email = item.email ?? info?.email
        let details = [email == name ? nil : email, info?.plan, info?.workspace, item.options.group.isEmpty ? nil : item.options.group]
            .compactMap { $0 }.joined(separator: " · ")
        let color: Color = row.fit == .ready ? .green : (row.selectable ? .orange : .secondary)
        return option(item, selectable: row.selectable) {
            VStack(alignment: .leading, spacing: 5) {
                Text(name).fontWeight(.semibold).lineLimit(1).truncationMode(.middle).help(name)
                HStack(spacing: 7) {
                    Label(best ? "推荐" : row.reason, systemImage: best ? "star.fill" :
                          (item.options.flagged ? "flag.fill" : (row.fit == .ready ? "checkmark.circle" : "info.circle")))
                        .fontWeight(.medium).foregroundStyle(color).fixedSize()
                    if !details.isEmpty {
                        Text(details).lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary).help(details)
                    }
                }.font(.callout)
            }.frame(maxWidth: .infinity, alignment: .leading)
            if let limits = info?.limits { QuotaPair(limits: limits) }
        }
    }

    private func instanceRow(_ row: Instance) -> some View {
        option(row, selectable: workspace.readyForSwitch(row)) {
            VStack(alignment: .leading, spacing: 5) {
                Text(row.name).fontWeight(.semibold).lineLimit(1).truncationMode(.middle)
                Text(workspace.related(row)?.name ?? (row.hasLogin ? "原登录待核对" : "未绑定"))
                    .lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary)
            }.frame(maxWidth: .infinity, alignment: .leading)
            Text(workspace.occupied(row) ? "任务中" : row.pid == nil ? "已停止" : "运行中")
                .foregroundStyle(.secondary)
            if let limits = workspace.quotaInfo(row)?.limits { QuotaPair(limits: limits) }
        }
    }

    private func option<Content: View>(_ item: Instance, selectable: Bool, @ViewBuilder content: () -> Content) -> some View {
        let selected = selection == item.id
        let shape = RoundedRectangle(cornerRadius: 9)
        return Button {
            selection = item.id
            if problem != nil { attempt += 1 }
        } label: {
            HStack(spacing: 12) {
                Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(selected ? Color.accentColor : Color.secondary).font(.title3)
                content()
            }.padding(.horizontal, 12).padding(.vertical, 9).frame(minHeight: 66)
                .background(selected ? Color.accentColor.opacity(0.09) : Color(nsColor: .controlBackgroundColor), in: shape)
                .overlay { shape.strokeBorder(selected ? Color.accentColor : Color.secondary.opacity(0.18)) }
                .contentShape(shape)
        }.buttonStyle(.plain).disabled(!selectable)
            .accessibilityAddTraits(selected ? [.isSelected] : [])
    }

    @ViewBuilder
    private func footer(_ rows: [SwitchChoice]) -> some View {
        if let problem {
            HStack {
                Label(problem, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 4)
                Button("重新检查") {
                    workspace.run { message in
                        if let message { self.problem = message } else { attempt += 1 }
                    }
                }.fixedSize()
            }
        }
        HStack(spacing: 10) {
            if submitting || (target != nil && checkedID == nil && problem == nil) {
                ProgressView().controlSize(.small)
                Text(target.flatMap { workspace.desktopProgress[$0.id]?.rawValue } ?? "正在检查实例…")
            } else if live {
                Label("将关闭此实例的桌面版和关联的 Skydive", systemImage: "info.circle")
                    .font(.callout).foregroundStyle(.secondary)
            } else if workspace.state?.desktop != nil {
                Toggle("绑定后启动桌面版", isOn: $startAfter).toggleStyle(.checkbox)
            }
            Spacer(minLength: 0)
            Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
            Button(action + "…") {
                guard ready(rows), let target, let incoming, let clients else { return }
                request = SwitchRequest(target: target, account: incoming, clients: clients,
                                        bundle: workspace.state?.desktop, restart: live || startAfter)
            }.keyboardShortcut(.defaultAction).disabled(!ready(rows))
        }
    }
}
