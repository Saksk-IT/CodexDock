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

    var body: some View {
        if onClose != nil {
            editor.padding(14).background(.quaternary.opacity(0.45), in: RoundedRectangle(cornerRadius: 12))
        } else {
            editor.padding(20).frame(width: 570, height: 620).interactiveDismissDisabled(checking)
        }
    }

    private var editor: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text(global ? "全局恢复规则" : "实例恢复规则").font(.headline)
                if !global { Text(item.name).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle) }
                Spacer()
                if !global && RecoveryPlan.override(item.id) {
                    Button("改用全局设置") { workspace.disableRecovery(item.id, inherit: true); close() }
                }
            }
            Picker("恢复模式", selection: $policy.mode) {
                ForEach(RecoveryMode.allCases, id: \.self) { mode in Text(mode.rawValue).tag(mode) }
            }.pickerStyle(.segmented).labelsHidden()
            if onClose != nil {
                VStack(alignment: .leading, spacing: 9) { fields }
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                Form { fields }.formStyle(.grouped)
            }
            footer
        }
        .disabled(checking)
        .onAppear { load() }
        .onChange(of: policy) { approved = false; message = nil }
        .onChange(of: short) { approved = false }
        .onChange(of: week) { approved = false }
        .onChange(of: prompt) { copied = false; approved = false }
    }

    @ViewBuilder private var fields: some View {
        Section {
            Text(description).fixedSize(horizontal: false, vertical: true)
            if policy.mode != .off {
                Stepper("5 小时剩余 ≤ \(short)%", value: $short, in: 0...90)
                Stepper("本周剩余 ≤ \(week)%", value: $week, in: 0...90)
            }
        }
        if policy.mode.sends {
            sessions
            accounts
            Section("续跑指令") {
                TextField("续跑指令", text: $prompt, axis: .vertical).lineLimit(2...6)
                HStack {
                    Button("恢复默认") { prompt = RecoveryPlan.standardPrompt }
                    Spacer()
                    Button(copied ? "已复制" : "复制指令") {
                        NSPasteboard.general.clearContents()
                        copied = NSPasteboard.general.setString(prompt, forType: .string)
                    }
                }
            }
        }
    }

    @ViewBuilder private var footer: some View {
        if policy.mode.sends {
            Toggle("允许\(global ? "所有沿用规则的实例" : "此实例")换号并发送指令。新账号可访问原会话和项目文件，任务会消耗额度。", isOn: $approved)
                .fixedSize(horizontal: false, vertical: true)
        }
        if let message { Text(message).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true) }
        HStack {
            if RecoveryPlan.enabled(scope) {
                Button(global ? "关闭全局规则" : "停用自动恢复", role: .destructive) {
                    workspace.disableRecovery(scope); close()
                }
            }
            Spacer()
            if checking { ProgressView().controlSize(.small) }
            Button("取消") { close() }.keyboardShortcut(.cancelAction)
            if policy.mode.sends && !global { Button("仅检查") { validate(save: false) }.disabled(blocked) }
            Button("保存") { validate(save: true) }
                .buttonStyle(.borderedProminent)
                .disabled(blocked || (policy.mode.sends && (!approved || (!policy.automaticPool && marked.isEmpty))))
        }
    }

    private var description: String {
        switch policy.mode {
        case .off: return global ? "默认关闭。单独配置的实例保留自己的规则。" : "关闭此实例的自动恢复，不受全局规则影响。"
        case .notify: return "任一额度达到阈值时提醒一次。保留原账号、窗口和任务。"
        case .single: return "额度达到阈值时恢复一条会话。开启运行中切号后，优先恢复正在执行的会话。同时有多个任务执行时暂缓切号。"
        case .multi: return "达到任一阈值时按项目轮流续跑。已完成和手动停止的会话不会重发。"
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
                Stepper("每个实例最多同时 \(policy.parallel) 条", value: $policy.parallel, in: 1...SharedCore.parallel(.max))
                Toggle("同一工作目录一次只运行一条", isOn: $policy.serialDirectory)
            }
            Toggle("允许任务运行期间自动切号", isOn: Binding(
                get: { policy.switchWhileRunning == true }, set: { policy.switchWhileRunning = $0 }
            ))
            Text(policy.switchWhileRunning == true ?
                 "达到阈值后倒计时 \(SharedCore.switchCountdown) 秒，关闭并重开原桌面。只续跑本次切号中断的任务和因额度中断的会话。遇到审批、输入或范围外任务时暂缓。" :
                 "只恢复因额度中断的会话。有任务执行或等待交互时暂缓换号。")
                .fixedSize(horizontal: false, vertical: true).foregroundStyle(.secondary).font(.callout)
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
            if !global { Toggle("自动选择账号库中的空闲账号", isOn: $policy.automaticPool) }
            if policy.automaticPool {
                Text("包括以后授权的账号。跳过已绑定、降智、归档、额度不足或身份不明的账号，换号前再次核对。")
                    .fixedSize(horizontal: false, vertical: true).foregroundStyle(.secondary)
            } else {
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
