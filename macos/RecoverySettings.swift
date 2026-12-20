import SwiftUI

struct RecoverySettings: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    let selected: [Session]
    @Environment(\.dismiss) private var dismiss
    @State private var original: RecoveryPlan?
    @State private var backups = Set<String>()
    @State private var short = 5
    @State private var week = 10
    @State private var prompt = "继续完成上次因额度不足而中断的任务。先检查已有进度，避免重复已经完成的操作。"
    @State private var quitDesktop = false
    @State private var approved = false
    @State private var checking = false
    @State private var message: String?
    @State private var blocked = false

    private var pool: [Instance] {
        workspace.pool.filter { $0.binding != nil && !$0.options.flagged }
    }
    private var rows: [[String: String]] {
        if selected.isEmpty { return original?.targets.map(\.selection) ?? [] }
        return selected.map { ["id": $0.id, "cwd": $0.cwd ?? ""] }
    }
    private var marked: [Instance] { pool.filter { backups.contains($0.id) } }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("自动换号续跑").font(.title2.bold())
            Text("「\(item.name)」只在工作台运行期间检查。每分钟查看一次，仅处理明确因额度不足失败的最后一轮。")
                .fixedSize(horizontal: false, vertical: true)
            Form {
                Section("原项目 · \(rows.count) 个会话") {
                    if rows.isEmpty {
                        Text("请先回到会话页勾选 1 至 12 条会话。").foregroundStyle(.secondary)
                    } else if selected.isEmpty, let original {
                        ForEach(original.targets) { target in
                            Text("\(target.id.prefix(8))  ·  \(target.cwd)").lineLimit(1).truncationMode(.middle)
                        }
                    } else {
                        ForEach(selected) { session in
                            Text(session.title).lineLimit(1).help(session.cwd ?? "缺少项目目录")
                        }
                        if original != nil { Text("保存后将用本次勾选替换原会话清单。").foregroundStyle(.secondary) }
                    }
                }
                Section("备用账号 · 两项余额均需高于阈值") {
                    if pool.isEmpty { Text("请先在账号库中授权一个未绑定的备用账号。").foregroundStyle(.secondary) }
                    ForEach(pool) { other in
                        Toggle(isOn: Binding(get: { backups.contains(other.id) }, set: { enabled in
                            if enabled { backups.insert(other.id) } else { backups.remove(other.id) }
                            approved = false
                        })) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(other.name).lineLimit(1).truncationMode(.middle).help(other.name)
                                if let info = workspace.accounts[other.id], let limits = info.limits {
                                    Text("5 小时 \(percent(limits.short))   本周 \(percent(limits.week))")
                                        .font(.callout).foregroundStyle(.secondary).monospacedDigit()
                                } else { Text("请刷新额度").font(.callout).foregroundStyle(.secondary) }
                            }
                        }
                    }
                    HStack {
                        Stepper("短期 \(short)%", value: $short, in: 0...90)
                        Spacer()
                        Stepper("每周 \(week)%", value: $week, in: 0...90)
                    }
                    Button("刷新账号和额度") { workspace.enqueue([item] + pool) }
                        .disabled(workspace.jobs[item.id] != nil)
                }
                Section("交给原项目执行的指令") {
                    TextField("续跑指令", text: $prompt, axis: .vertical).lineLimit(2...5)
                    Toggle("允许正常退出并重新打开本实例的桌面版", isOn: $quitDesktop)
                    Text("退出会影响该窗口的其他工作和 Skydive。默认等待手动退出，不强制结束进程。")
                        .font(.callout).foregroundStyle(.secondary)
                }
            }.formStyle(.grouped)
            Toggle("允许切换到所选账号，并通过 CLI 在原项目发送指令。新账号可访问原实例的会话和文件。", isOn: $approved)
                .fixedSize(horizontal: false, vertical: true)
            if let message { Text(message).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true) }
            HStack {
                if RecoveryPlan.enabled(item.id) {
                    Button("停用并清除", role: .destructive) { workspace.disableRecovery(item.id); dismiss() }
                }
                Spacer()
                if checking { ProgressView().controlSize(.small) }
                Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("仅检查") { validate(save: false) }.disabled(rows.isEmpty || blocked)
                Button("保存并启用") { validate(save: true) }
                    .buttonStyle(.borderedProminent)
                    .disabled(rows.isEmpty || !approved || marked.isEmpty || blocked)
            }
        }
        .padding(20).frame(width: 570, height: 620)
        .disabled(checking).interactiveDismissDisabled(checking)
        .onAppear {
            do {
                if let plan = try RecoveryPlan.load(item.id) {
                    original = plan
                    prompt = plan.prompt
                    short = plan.short
                    week = plan.week
                    quitDesktop = plan.quitDesktop
                    backups = Set(plan.backups)
                }
            } catch {
                blocked = true
                message = "无法读取原配置，请解锁钥匙串，或停用并清除后重新设置。"
            }
        }
    }

    private func validate(save: Bool) {
        checking = true
        message = nil
        Task {
            defer { checking = false }
            do {
                let inspected = try await RecoveryTarget.inspect(item.id, rows)
                guard inspected.count == rows.count else {
                    throw LaunchError(message: "仅 \(inspected.count) 条通过。请排除运行中、非本地、子代理或缺少项目的会话。")
                }
                let count = inspected.filter(\.canSend).count
                guard save else {
                    message = "已核对 \(inspected.count) 条会话，其中 \(count) 条因额度中断且尚未续跑。本次未换号或发送。"
                    return
                }
                let text = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
                guard (1...2000).contains(text.unicodeScalars.count) else { throw LaunchError(message: "请输入 1 至 2000 字的指令。") }
                let sources = [item] + marked
                let keys = sources.compactMap { source -> String? in
                    guard let info = workspace.accounts[source.id], info.binding != nil, info.limits != nil,
                          Date().timeIntervalSince1970 - info.updated < 600, workspace.jobs[source.id] == nil,
                          !source.options.flagged && !source.options.archived else { return nil }
                    return info.loginKey
                }
                guard Set(keys).count == sources.count else {
                    throw LaunchError(message: "请先刷新所有勾选账号，确认文件登录有效、账号不同且没有正在执行的任务。")
                }
                guard let currentID = item.accountId else {
                    throw LaunchError(message: "请先在此实例绑定已授权账号。")
                }
                let plan = RecoveryPlan(targets: inspected, backups: [currentID] + marked.map(\.id), logins: Set(keys),
                                        short: short, week: week, prompt: text, quitDesktop: quitDesktop)
                try plan.save(item.id)
                workspace.recoveryStatus[item.id] = "已启用 · \(inspected.count) 个会话"
                workspace.nextRecovery[item.id] = .distantPast
                dismiss()
            } catch { message = error.localizedDescription }
        }
    }
}
