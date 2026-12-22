import SwiftUI

struct RecoverySettings: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    let selected: [Session]
    var global = false
    var onClose: (() -> Void)?
    @Environment(\.dismiss) private var dismiss
    @State private var original: RecoveryPlan?
    @State private var policy = RecoveryPolicy()
    @State private var backups = Set<String>()
    @State private var short = SharedCore.short
    @State private var week = SharedCore.week
    @State private var prompt = RecoveryPlan.standardPrompt
    @State private var approved = false
    @State private var checking = false
    @State private var message: String?
    @State private var blocked = false
    @State private var copied = false
    @State private var inherit = false
    @State private var advanced = false

    private var scope: String { global ? RecoveryPlan.global : item.id }
    private var pool: [Instance] {
        workspace.pool.filter { $0.binding != nil && !$0.options.flagged }
    }
    private var rows: [[String: String]] {
        if selected.isEmpty { return original?.targets.map(\.selection) ?? [] }
        return selected.map { ["id": $0.id, "cwd": $0.cwd ?? ""] }
    }
    private var marked: [Instance] { pool.filter { backups.contains($0.id) } }

    private func close() {
        if let onClose { onClose() } else { dismiss() }
    }

    private var sending: Bool { !inherit && policy.mode.sends }
    private var locked: Bool { !global && workspace.recoveryTasks[item.id] != nil }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(global ? "全局恢复规则" : "实例恢复规则  ·  \(item.name)")
                    .font(.system(size: 20, weight: .bold)).lineLimit(1).truncationMode(.middle)
                Spacer()
                Button(action: close) { Image(systemName: "xmark").frame(width: 24, height: 24) }
                    .buttonStyle(.plain).foregroundStyle(DockInk.muted).accessibilityLabel("关闭")
            }.padding(.horizontal, 26).frame(height: 68)
            DockInk.line.frame(height: 1)
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if !global {
                        Text("仅对「\(item.name)」生效。其他实例的恢复方式保持不变。")
                        .foregroundStyle(DockInk.muted).frame(minHeight: 20)
                    }
                    modes.padding(.vertical, 17)
                    Text(inherit ? "使用全局恢复规则。保存后将移除此实例的独立设置。" : description)
                        .foregroundStyle(DockInk.muted).fixedSize(horizontal: false, vertical: true)
                    if !inherit && policy.mode != .off {
                        conditions.padding(.top, 22)
                    }
                    if sending {
                        DockInk.line.frame(height: 1).padding(.top, 18).padding(.bottom, 6)
                        option("按推荐顺序选择备用账号", "排除已占用、身份未核实和标记降智的账号。", $policy.automaticPool)
                            .disabled(global).help(global ? "全局规则自动筛选备用账号。" : "开启后也包括以后授权的空闲账号。")
                        if !global && !policy.automaticPool { accounts.padding(.bottom, 8) }
                        option("允许中断运行中的任务", policy.switchWhileRunning == true ?
                            "达到阈值后倒计时 \(SharedCore.switchCountdown) 秒，关闭并重开原桌面。审批和输入仍需手动处理。" :
                            "关闭时等待当前任务完成。审批和输入仍需手动处理。",
                            Binding(get: { policy.switchWhileRunning == true }, set: { policy.switchWhileRunning = $0 }))
                        Text("续跑指令").fontWeight(.medium).padding(.top, 10)
                        TextField("续跑指令", text: $prompt, axis: .vertical).lineLimit(1...6)
                            .textFieldStyle(.plain).padding(.horizontal, 12).frame(minHeight: 40)
                            .dockPanel(8).padding(.top, 7)
                        consent.padding(.top, 18)
                        DisclosureGroup("更多设置", isExpanded: $advanced) {
                            VStack(alignment: .leading, spacing: 10) {
                                sessions
                                HStack {
                                    Button("恢复默认") { prompt = RecoveryPlan.standardPrompt }
                                    Button(copied ? "已复制" : "复制指令") {
                                        NSPasteboard.general.clearContents()
                                        copied = NSPasteboard.general.setString(prompt, forType: .string)
                                    }
                                    Spacer()
                                    if !global { Button("仅检查") { validate(save: false) }.disabled(blocked || locked) }
                                }.buttonStyle(DockButton())
                            }.padding(.vertical, 10)
                        }.foregroundStyle(DockInk.muted).padding(.top, 20)
                    }
                }.padding(.horizontal, 27).padding(.vertical, 20)
            }
            footer
        }.font(.system(size: 13)).foregroundStyle(DockInk.ink)
        .frame(width: onClose == nil ? 742 : nil, height: 692)
        .background(DockInk.panel).interactiveDismissDisabled(checking)
        .disabled(checking)
        .onAppear { load() }
        .onChange(of: policy) { approved = false; message = nil }
        .onChange(of: inherit) { approved = false }
        .onChange(of: short) { approved = false }
        .onChange(of: week) { approved = false }
        .onChange(of: prompt) { copied = false; approved = false }
    }

    private var modes: some View {
        HStack(spacing: 0) {
            if !global { segment("跟随全局", selected: inherit) { inherit = true } }
            ForEach(RecoveryMode.allCases, id: \.self) { mode in
                segment(mode.rawValue, selected: !inherit && policy.mode == mode) {
                    inherit = false
                    policy.mode = mode
                }
            }
        }.padding(3).background(DockInk.line.opacity(0.85), in: RoundedRectangle(cornerRadius: 8))
    }

    private func segment(_ title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).fontWeight(selected ? .semibold : .medium).foregroundStyle(selected ? DockInk.blue : DockInk.muted)
                .frame(maxWidth: .infinity).frame(height: 30)
                .background(selected ? DockInk.panel : Color.clear, in: RoundedRectangle(cornerRadius: 6)).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func choice(_ title: String, value: Binding<Int>, range: ClosedRange<Int>, unit: String) -> some View {
        HStack(spacing: 5) {
            Text(title).fontWeight(.medium).fixedSize()
            Spacer(minLength: 0)
            DockMenuField(title: "\(value.wrappedValue)\(unit)", width: onClose == nil ? 112 : 72) {
                Picker(title, selection: value) {
                    ForEach(range, id: \.self) { n in Text("\(n)\(unit)").tag(n) }
                }.pickerStyle(.inline)
            }
        }.foregroundStyle(DockInk.text)
    }

    private var conditions: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("触发条件").font(.system(size: 16, weight: .bold))
            HStack(spacing: 20) {
                choice("5 小时剩余 ≤", value: $short, range: 0...90, unit: "%")
                choice("或本周剩余 ≤", value: $week, range: 0...90, unit: "%")
                if policy.mode == .multi {
                    choice(global ? "每实例并发" : "并发会话", value: $policy.parallel, range: 1...SharedCore.parallel(.max), unit: " 条")
                }
            }.padding(.trailing, 6)
        }
    }

    private func option(_ name: String, _ detail: String, _ value: Binding<Bool>) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 4) {
                Text(name).font(.system(size: 14, weight: .medium))
                Text(detail).font(.system(size: 12)).foregroundStyle(DockInk.muted)
            }
            Spacer()
            Toggle(name, isOn: value).labelsHidden().toggleStyle(SettingsSwitch())
        }.frame(minHeight: 55).padding(.trailing, 3)
    }

    private var consent: some View {
        Button { approved.toggle() } label: {
            HStack(alignment: .top, spacing: 11) {
                Toggle("确认授权", isOn: $approved).labelsHidden().toggleStyle(DockCheckStyle()).allowsHitTesting(false)
                VStack(alignment: .leading, spacing: 8) {
                    Text(global ? "我确认接替账号有权访问所有沿用规则的实例、项目和本地会话。" : "我确认接替账号有权访问这些项目和本地会话。")
                        .fontWeight(.semibold)
                    Text("恢复会发送原会话上下文和续跑指令，执行真实任务并消耗额度。").foregroundStyle(DockInk.text)
                }
                Spacer(minLength: 0)
            }.padding(15).frame(minHeight: 77).background(Color.orange.opacity(0.13), in: RoundedRectangle(cornerRadius: 10))
                .contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityValue(approved ? "已确认" : "未确认")
    }

    @ViewBuilder private var footer: some View {
        if let message { Text(message).foregroundStyle(DockInk.orange).padding(.horizontal, 27).padding(.bottom, 8) }
        if locked { Text("本批恢复结束后可修改实例规则。").foregroundStyle(DockInk.muted).padding(.horizontal, 27) }
        DockInk.line.frame(height: 1)
        HStack(spacing: 10) {
            if blocked && RecoveryPlan.enabled(scope) {
                Button("停用自动恢复", role: .destructive) { workspace.disableRecovery(scope); close() }.disabled(locked)
            }
            Spacer()
            if checking { ProgressView().controlSize(.small) }
            Button("取消", action: close).buttonStyle(DockButton(width: 76)).keyboardShortcut(.cancelAction)
            Button(sending ? "确认启用并保存" : "保存设置") {
                if inherit { workspace.disableRecovery(item.id, inherit: true); close() }
                else { validate(save: true) }
            }.buttonStyle(DockButton(kind: .main, width: 150))
                .disabled(locked || blocked || (sending && (!approved || (!policy.automaticPool && marked.isEmpty))))
        }.padding(.horizontal, 24).frame(height: 67)
    }

    private var description: String {
        switch policy.mode {
        case .off: return global ? "默认关闭。单独配置的实例保留自己的规则。" : "关闭此实例的自动恢复，不受全局规则影响。"
        case .notify: return "任一额度达到阈值时提醒一次。保留原账号、窗口和任务。"
        case .single: return "额度达到阈值时恢复一条会话。开启运行中切号后，优先恢复正在执行的会话。同时有多个任务执行时暂缓切号。"
        case .multi: return policy.serialDirectory ? (global ? "多个项目可以并行恢复，同一项目目录依次执行。" : "不同项目可并行恢复，同一项目目录依次执行。") : "达到任一阈值时按项目轮流续跑。已完成和手动停止的会话不会重发。"
        }
    }

    @ViewBuilder private var sessions: some View {
        Section("恢复范围") {
            if !global && !rows.isEmpty {
                Picker("会话", selection: $policy.discover) {
                    Text("仅选中的 \(rows.count) 条").tag(false)
                    Text("本次桌面启动后的会话").tag(true)
                }
            }
            if policy.discover {
                Text("只检查本次启动后有更新的本地桌面会话，跳过归档、子代理和其他实例。")
                    .font(.callout).foregroundStyle(.secondary)
            } else {
                ForEach(rows, id: \.self) { row in
                    Text(selected.first { $0.id == row["id"] }?.title ?? row["cwd"] ?? "")
                        .lineLimit(1).truncationMode(.middle)
                }
            }
            if policy.mode == .multi {
                Toggle("同一工作目录一次只运行一条", isOn: $policy.serialDirectory)
            }
            Text("首次启用或更新连接时，请等任务结束，再从工作台重启该实例。")
                .foregroundStyle(.secondary).font(.callout)
            ForEach(policy.excluded.sorted(), id: \.self) { path in
                HStack {
                    Text("已排除 · " + (path as NSString).abbreviatingWithTildeInPath).lineLimit(1).truncationMode(.middle)
                    Spacer()
                    Button("取消排除") { policy.excluded.remove(path) }
                }
            }
            Button("排除工作目录…") {
                let panel = NSOpenPanel()
                panel.canChooseDirectories = true
                panel.canChooseFiles = false
                panel.allowsMultipleSelection = true
                if panel.runModal() == .OK { policy.excluded.formUnion(panel.urls.map(\.path)) }
            }
        }
    }

    @ViewBuilder private var accounts: some View {
        Section("备用账号") {
            if !policy.automaticPool {
                if pool.isEmpty { Text("请先在账号库中授权一个未绑定的备用账号。").foregroundStyle(.secondary) }
                ForEach(pool) { other in
                    Toggle(isOn: Binding(get: { backups.contains(other.id) }, set: { enabled in
                        if enabled { backups.insert(other.id) } else { backups.remove(other.id) }
                        approved = false
                    })) {
                        HStack {
                            Text(other.name).lineLimit(1).truncationMode(.middle)
                            Spacer()
                            let limits = workspace.quotaInfo(other)?.limits
                            Text("5 小时 \(percent(limits?.short)) · 本周 \(percent(limits?.week))")
                                .font(.callout).foregroundStyle(.secondary).monospacedDigit()
                        }
                    }
                }
            }
            Button("刷新额度") { workspace.enqueue(global ? workspace.refreshTargets : [item] + pool) }
        }
    }

    private func load() {
        do {
            inherit = !global && selected.isEmpty && !RecoveryPlan.override(item.id)
            original = try RecoveryPlan.load(scope)
            if let plan = original {
                prompt = plan.prompt
                short = plan.short
                week = plan.week
                backups = Set(plan.backups)
                policy = plan.options
            } else {
                policy.automaticPool = true
            }
            if !selected.isEmpty {
                policy.discover = false
                policy.mode = .multi
            } else if rows.isEmpty { policy.discover = true }
            if global { policy.automaticPool = true; policy.discover = true }
        } catch {
            blocked = true
            message = "无法读取原配置。可在设置 → 常规中导入旧版恢复设置，或关闭原规则。"
        }
    }

    private func validate(save: Bool) {
        if policy.mode == .off { workspace.disableRecovery(scope); close(); return }
        checking = true
        message = nil
        Task {
            defer { checking = false }
            do {
                var inspected = [RecoveryTarget]()
                if policy.mode.sends && !policy.discover {
                    inspected = try await RecoveryTarget.preview(item.id, rows)
                    guard !rows.isEmpty, inspected.count == rows.count, inspected.allSatisfy({ $0.desktop == true }) else {
                        throw LaunchError(message: "仅 \(inspected.count) 条通过。请选择已停止且项目可用的本地桌面会话。")
                    }
                }
                guard save else {
                    if policy.discover {
                        let desktop = try RecoveryDesktop(item)
                        inspected = try await RecoveryTarget.inspect(item.id, [], desktop: desktop, since: desktop.started)
                    }
                    let count = inspected.filter { $0.canSend && !policy.excludes($0) }.count
                    let active = inspected.filter { $0.state == "running" && !policy.excludes($0) }.count
                    message = "已核对 \(inspected.count) 条，范围内有 \(count) 条因额度中断，\(active) 条正在执行。未换号或发送。"
                    return
                }
                let text = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !policy.mode.sends || ((1...2000).contains(text.unicodeScalars.count) && !text.contains("\0")) else {
                    throw LaunchError(message: "请输入 1 至 2000 字的指令。")
                }
                var keys = Set<String>(), ids = [String]()
                if !policy.automaticPool && policy.mode.sends {
                    guard let currentID = item.accountId else { throw LaunchError(message: "请先绑定已授权账号。") }
                    let sources = [item] + marked
                    for source in sources {
                        guard let info = workspace.accounts[source.id], let key = info.loginKey,
                              info.binding != nil, info.binding == source.binding, info.limits != nil,
                              SharedCore.fresh(info.updated, now: Date().timeIntervalSince1970), !workspace.occupied(source),
                              !source.options.flagged && keys.insert(key).inserted else {
                            throw LaunchError(message: "请先刷新额度，确认所选账号身份有效、不同且没有进行中的任务。")
                        }
                    }
                    ids = [currentID] + marked.map(\.id)
                }
                var saved = policy
                if saved.mode == .notify { saved.automaticPool = true; saved.discover = true; saved.switchWhileRunning = nil }
                saved.allowInterrupt = false
                let plan = RecoveryPlan(targets: inspected, backups: ids, logins: keys, short: short, week: week,
                                        prompt: text, quitDesktop: true, policy: saved)
                try plan.save(scope)
                workspace.recoveryChanged(scope)
                close()
            } catch { message = error.localizedDescription }
        }
    }
}
