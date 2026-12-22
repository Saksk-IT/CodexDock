import SwiftUI

struct RecoveryInstanceRow: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    let rule: RecoveryPlan?
    let independent: Bool
    let display: RecoveryDisplay
    @Binding var expanded: Bool
    let result: RecoveryCheck?
    let checking, scanBusy: Bool
    let check, clear, edit: () -> Void
    @State private var confirmation: Confirmation?
    @State private var binding = false

    private enum Confirmation {
        case restart(Instance), discard(UUID), handoff(Instance, UUID)
        #if RECOVERY_TEST
        case test(Instance)
        #endif

        var message: String {
            switch self {
            case .restart: return "确认任务已结束并保存工作后，重启此实例以更新连接。"
            case .discard: return "放弃本批未发送的任务？已接收的任务会继续执行。"
            case .handoff: return "用当前账号核验并继续未发送的原会话？新账号可访问项目和会话，并消耗额度。"
            #if RECOVERY_TEST
            case .test: return "仅本次忽略额度阈值，\(SharedCore.switchCountdown) 秒后真实切号并重开桌面。运行中的任务可能中断，新账号可访问项目和会话，并消耗额度。"
            #endif
            }
        }
        var action: String {
            switch self {
            case .restart: return "已保存，重启实例"
            case .discard: return "放弃队列"
            case .handoff: return "核验并继续"
            #if RECOVERY_TEST
            case .test: return "开始测试"
            #endif
            }
        }
    }

    private var id: String { item.id }
    private var busy: Bool { workspace.recoveryTasks[id] != nil }
    private var recent: RecoveryBatch? { workspace.recoveryLog[id]?.first }
    private var unavailable: Bool { workspace.busy || workspace.occupied(item) }
    private var needsRestart: Bool {
        guard item.pid != nil else { return false }
        if recent?.intent != nil { return recent?.blockedBy == "bridge_incompatible" }
        guard let paused = workspace.pausedDesktop[id] else { return false }
        return paused == (try? RecoveryDesktop(item)) && workspace.accounts[id]?.activeQuitCompatible != true
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) {
                    identity.frame(minWidth: 150, maxWidth: .infinity, alignment: .leading)
                    state.frame(minWidth: 175, maxWidth: .infinity, alignment: .leading)
                    actions.fixedSize()
                }
                VStack(alignment: .leading, spacing: 8) {
                    HStack { identity; Spacer(minLength: 0); actions.fixedSize() }
                    state.padding(.leading, 20)
                }
            }.padding(.horizontal, 14).padding(.vertical, 11)
            #if LAYOUT_TEST
            .background(LayoutProbe(name: "recovery-row-" + id))
            #endif
            if let confirmation, !busy {
                HStack(spacing: 10) {
                    Text(confirmation.message).fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                    Button("取消") { self.confirmation = nil }
                    Button(confirmation.action) { perform(confirmation) }
                        .disabled(unavailable).buttonStyle(.borderedProminent)
                }.font(.callout).padding(10).background(.orange.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
                .padding(.horizontal, 14).padding(.bottom, 10)
            }
            if let result, !expanded {
                HStack {
                    Button { expanded = true } label: {
                        Text(result.summary).lineLimit(2).multilineTextAlignment(.leading)
                    }.buttonStyle(.link)
                    Spacer()
                    dismissCheck
                }.font(.callout).padding(.leading, 35).padding(.trailing, 16).padding(.bottom, 10)
            }
            if expanded {
                details.padding(.leading, 34).padding(.trailing, 14).padding(.bottom, 13)
            }
        }
        .sheet(isPresented: $binding) { BindingSheet(workspace: workspace, unit: item) }
        .onChange(of: item.binding) { clear(); confirmation = nil }
        .onChange(of: item.started) { clear(); confirmation = nil }
        .onChange(of: busy) { if busy { confirmation = nil } }
    }

    private var identity: some View {
        Button { expanded.toggle() } label: {
            HStack(spacing: 8) {
                if let index = workspace.active.firstIndex(where: { $0.id == id }) {
                    UnitNumber(number: index + 1, size: 28)
                }
                Image(systemName: expanded ? "chevron.down" : "chevron.right")
                    .font(.caption.bold()).frame(width: 11).foregroundStyle(.secondary)
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 7) {
                        Text(item.name).font(.headline).lineLimit(1).help(item.name)
                        if let rule {
                            Text(rule.options.mode.rawValue).font(.caption.bold()).foregroundStyle(DockInk.blue)
                                .padding(.horizontal, 6).padding(.vertical, 3)
                                .background(DockInk.tint, in: RoundedRectangle(cornerRadius: 5))
                                .help(independent ? "独立设置" : "跟随全局")
                        } else if independent {
                            Text("独立设置").font(.caption).foregroundStyle(.secondary).fixedSize()
                        }
                    }
                    let name = workspace.related(item)?.name ?? item.email ?? workspace.desktopStatus(item)
                    Text(name).font(.callout).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle).help(name)
                }
                Spacer(minLength: 0)
            }.contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityHint(expanded ? "收起会话" : "展开会话")
    }

    private var state: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                if display.tone == .working {
                    ProgressView().controlSize(.small).frame(width: 15, height: 15)
                } else {
                    Image(systemName: display.tone.icon).frame(width: 15)
                }
                Text(display.title).fontWeight(.semibold).fixedSize()
                if !display.count.isEmpty {
                    Text(display.count).font(.caption).monospacedDigit().foregroundStyle(Color.secondary).lineLimit(1)
                }
            }.foregroundStyle(display.tone.color)
            Text(display.detail).font(.callout)
                .foregroundStyle(display.tone == .failure ? Color.red : Color.secondary)
                .fixedSize(horizontal: false, vertical: true).padding(.leading, 21)
        }.accessibilityElement(children: .combine)
    }

    @ViewBuilder private var actions: some View {
        HStack(spacing: 10) {
            if workspace.activeCountdown.contains(id) {
                Button("等任务结束") { workspace.deferActiveSwitch(item) }
                Button("取消切号") { workspace.cancelRecovery(id) }
            } else if busy {
                Button("停止派发") { workspace.cancelRecovery(id) }
                    .help("停止后续派发，原桌面已接收的任务仍会执行")
            } else if item.accountId == nil || !item.hasLogin {
                Button("绑定账号") { binding = true }.disabled(!workspace.readyForSwitch(item))
            } else if needsRestart {
                Button("更新连接") { confirmation = .restart(item) }.disabled(unavailable)
            } else if let recent, recent.retryCount > 0,
                      let account = item.accountId, account != recent.previous, item.pid != nil, rule != nil {
                if recent.intent?.automaticBinding == true && recent.incoming == account {
                    Button("重试 \(recent.retryCount) 条") {
                        expanded = true
                        workspace.confirmRecovery(item, batch: recent.id)
                    }.buttonStyle(.borderedProminent).disabled(unavailable)
                    .help("用当前账号复核原队列，只继续尚未发送的任务")
                } else {
                    Button("核验并继续") { confirmation = .handoff(item, recent.id) }.disabled(unavailable)
                }
            } else if recent?.needsReceiptCheck == true {
                Button(expanded ? "收起详情" : "核对会话") { expanded.toggle() }
            } else if item.pid == nil && rule?.options.mode.sends == true {
                Button("启动实例") { workspace.openDesktop(item) }
                    .disabled(unavailable || workspace.state?.desktop == nil)
            } else {
                #if RECOVERY_TEST
                testButton
                #else
                checkButton
                #endif
            }
            Button(action: edit) {
                Image(systemName: "slider.horizontal.3").frame(width: 22, height: 22)
            }.buttonStyle(.plain).foregroundStyle(.secondary).help("实例设置").accessibilityLabel("实例设置")
                .disabled(busy)
        }
    }

    private var checkButton: some View {
        Button(checking ? "检查中…" : "检查会话", action: check)
            .buttonStyle(.plain).foregroundStyle(DockInk.blue)
            .disabled(scanBusy).help("只读取当前会话，不切号也不发送消息")
    }

    #if RECOVERY_TEST
    private var testButton: some View {
        Button("测试") {
            if rule?.options.mode.sends != true { edit() }
            else if item.pid == nil { workspace.recoveryStatus[id] = "请先从测试版工作台打开此实例，再启动要测试的任务。" }
            else { confirmation = .test(item) }
        }.disabled(unavailable)
        .help("仅本次忽略当前账号的额度阈值，真实切号并续跑")
        #if LAYOUT_TEST
        .background(LayoutProbe(name: "recovery-test-" + id))
        #endif
    }
    #endif

    private var dismissCheck: some View {
        Button(action: clear) { Image(systemName: "xmark.circle.fill") }
            .buttonStyle(.plain).foregroundStyle(.secondary).accessibilityLabel("收起检查结果")
    }

    private var details: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                if let limits = workspace.quotaInfo(item)?.limits {
                    Text("5 小时剩余 \(percent(limits.short))　 本周剩余 \(percent(limits.week))").monospacedDigit().foregroundStyle(.secondary)
                } else if item.hasLogin { Text("额度待刷新").foregroundStyle(.secondary) }
                Spacer(minLength: 0)
                if !busy, let recent, recent.intent != nil {
                    Button("放弃队列", role: .destructive) { confirmation = .discard(recent.id) }
                        .buttonStyle(.link).disabled(workspace.busy).help("放弃本批未发送的任务")
                }
                #if RECOVERY_TEST
                checkButton.buttonStyle(.link)
                #endif
                if rule != nil, !busy, recent?.intent == nil, item.hasLogin, item.pid != nil {
                    Button("按规则恢复") { workspace.scheduleRecovery(id) }
                        .buttonStyle(.link).disabled(unavailable).help("立即按已保存的规则检查，符合条件时会切号并发送指令")
                }
                Button("查看实例") { workspace.selection = id }.buttonStyle(.link)
            }.font(.callout)
            if let result {
                Divider()
                HStack {
                    Text(result.summary).foregroundStyle(result.problem == nil ? Color.secondary : Color.orange)
                    Spacer()
                    dismissCheck
                }
                if !result.rows.isEmpty {
                    RecoveryInspection(workspace: workspace, item: item, rows: result.rows, rule: rule)
                }
            }
            if let recent {
                Divider()
                RecoveryBatchDetail(workspace: workspace, item: item, batch: recent)
                if !busy, recent.intent != nil {
                    if recent.previous == item.accountId, recent.retryCount > 0,
                       item.pid != nil, rule != nil, !needsRestart {
                        Button("重新按规则检查") { workspace.scheduleRecovery(id) }
                            .disabled(unavailable).help("重新核验额度和原轮次，符合条件时会自动切号")
                    }
                } else if !busy, let test = workspace.recoveryLog[id]?.dropFirst().first(where: {
                    $0.canParkTest && $0.intent?.automaticBinding == false
                }) {
                    Button("取回暂停的测试队列") { workspace.restorePausedTest(id, batch: test.id) }
                        .disabled(rule == nil || workspace.busy).help("放回测试队列，确认前不会发送")
                }
            } else if result == nil && !checking && !busy {
                Text("暂无恢复记录").foregroundStyle(.secondary)
            }
            Divider()
            Text(ruleSummary).foregroundStyle(.secondary)
        }
        .font(.callout).padding(.horizontal, 13).padding(.vertical, 8)
        .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 9))
    }

    private var ruleSummary: String {
        let source = independent ? "独立设置" : "跟随全局"
        guard let rule else { return "\(source) · 自动恢复已关闭" }
        var text = "\(source) · \(rule.options.mode.rawValue) · 5 小时 ≤ \(rule.short)% 或本周 ≤ \(rule.week)%"
        if rule.options.mode.sends {
            let spare = workspace.choices(for: item, rule: rule.thresholds, now: Date()).filter {
                $0.fit == .ready && (rule.options.automaticPool || rule.backups.contains($0.id))
            }
            text += " · 可用备用 \(spare.count) 个"
            if rule.options.mode == .multi { text += " · 最多并行 \(rule.limit) 条" }
            if rule.options.serialDirectory { text += " · 同目录串行" }
            if rule.options.switchWhileRunning == true { text += " · 允许运行中切号" }
        }
        return text
    }

    private func perform(_ action: Confirmation) {
        confirmation = nil
        guard !busy, !unavailable else { return }
        switch action {
        case .restart(let displayed):
            guard item.pid == displayed.pid, item.started == displayed.started, item.binding == displayed.binding else { return }
            workspace.openDesktop(displayed, action: .restart)
        case .discard(let batch): workspace.discardRecovery(id, batch: batch)
        case .handoff(let displayed, let batch): workspace.confirmRecovery(displayed, batch: batch)
        #if RECOVERY_TEST
        case .test(let displayed): workspace.testRecovery(displayed)
        #endif
        }
    }
}
