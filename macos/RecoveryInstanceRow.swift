import SwiftUI

struct RecoveryInstanceRow: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    let rule: RecoveryPlan?
    let independent, scoped: Bool
    let display: RecoveryDisplay
    @Binding var expanded: Bool
    let result: RecoveryCheck?
    let checking, scanBusy: Bool
    let check, clear, edit: () -> Void
    @State private var confirmation: Confirmation?
    @State private var binding = false
    @State private var log = false
    @State private var control: BatchControl?
    @State private var width: CGFloat = 0

    private struct BatchControl: Identifiable {
        let id: UUID
        let pause: Bool
    }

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
            if scoped {
                scopedHeading.padding(.bottom, 20)
            } else {
                heading
                    #if LAYOUT_TEST
                    .background(LayoutProbe(name: "recovery-row-" + id))
                    #endif
            }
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
            if let result {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Text(result.summary).foregroundStyle(result.problem == nil ? DockInk.muted : DockInk.orange)
                        Spacer()
                        dismissCheck
                    }
                    if expanded && !result.rows.isEmpty {
                        RecoveryInspection(workspace: workspace, item: item, rows: result.rows, rule: rule)
                    }
                }.font(.callout).padding(.horizontal, 18).padding(.bottom, 12)
            }
            if expanded {
                if let recent, !recent.entries.isEmpty {
                    let table = RecoveryProgressTable(workspace: workspace, item: item, batch: recent,
                                                      scoped: scoped, serial: rule?.options.serialDirectory == true)
                    if scoped { table.clipShape(RoundedRectangle(cornerRadius: 12)).dockPanel() }
                    else { table.padding(.bottom, 4) }
                } else if result == nil && idle {
                    idlePanel
                } else if result == nil {
                    HStack {
                        Text(busy || checking ? display.detail : "暂无恢复记录").foregroundStyle(DockInk.muted)
                        Spacer()
                        if !busy || scoped { actions }
                    }.padding(18).dockPanel()
                }
            }
        }.background {
            if !scoped {
                RoundedRectangle(cornerRadius: 12).fill(DockInk.panel)
                    .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(DockInk.line))
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .sheet(isPresented: $log) {
            if let recent {
                InstanceBatchLog(workspace: workspace, item: item, batch: recent) { details }.id(recent.id)
            } else {
                InstancePanel(title: "本批日志  ·  " + item.name, width: 695, height: 520) {
                    ScrollView { details.padding(.vertical, 14) }
                }
            }
        }
        .alert(control?.pause == true ? "暂停派发 · \(item.name)" : "停止本批恢复？",
               isPresented: Binding(get: { control != nil }, set: { if !$0 { control = nil } }), presenting: control) { action in
            Button("取消", role: .cancel) {}
            Button(action.pause ? "暂停派发" : "停止本批", role: action.pause ? nil : .destructive) {
                guard busy, recent?.id == action.id, recent?.result == nil else { return }
                if action.pause { workspace.pausedDispatch.insert(action.id) }
                else { workspace.cancelRecovery(id) }
            }
        } message: { action in
            if action.pause {
                Text("未发送的会话将留在本批队列中。已被原会话接收的任务将继续执行。")
            } else {
                Text("\(item.name)   ·   批次 \(action.id.uuidString.prefix(6))   ·   仅停止本批恢复及未发送的队列。\n新一轮对话不受影响。已完成的改动和外部操作无法撤销。")
            }
        }
        .sheet(isPresented: $binding) { BindingSheet(workspace: workspace, unit: item) }
        .onChange(of: item.binding) { clear(); confirmation = nil }
        .onChange(of: item.started) { clear(); confirmation = nil }
        .onChange(of: busy) { if busy { confirmation = nil } }
    }

    // Keep the original actions visible for binding, failed checks and pending handoffs.
    private var idle: Bool {
        scoped && recent == nil && !busy && !checking && !needsRestart &&
            item.accountId != nil && item.hasLogin && display.tone == .neutral
    }

    private var idleDetail: String {
        if item.pid == nil {
            return "启动\(item.name)后，可在这里查看该实例的恢复进度。"
        }
        if let rule, rule.options.mode == .notify,
           let account = workspace.quotaInfo(item), let limits = account.limits,
           rule.permits(account), !rule.depleted(account), let short = limits.short {
            return "5 小时剩余 \(percent(short))，尚未达到 \(rule.short)% 的提醒阈值。"
        }
        return display.detail
    }

    private var idlePanel: some View {
        let stopped = item.pid == nil
        return VStack(spacing: 0) {
            Image(systemName: stopped ? "pause" : "checkmark.shield")
                .font(.system(size: 24)).foregroundStyle(DockInk.muted)
                .frame(width: 58, height: 58).background(DockInk.rail, in: RoundedRectangle(cornerRadius: 15))
            Text(stopped ? "实例已停止" : "当前没有恢复任务")
                .font(.system(size: 18, weight: .bold)).frame(height: 26).padding(.top, 20)
            Text(idleDetail).font(.system(size: 14)).foregroundStyle(DockInk.muted)
                .multilineTextAlignment(.center).padding(.top, 12)
            Group {
                if stopped {
                    Button("启动实例", systemImage: "play") { workspace.openInstance(item) }
                        .disabled(unavailable || !workspace.canOpenInstance(item))
                } else {
                    Button("最近会话", systemImage: "text.bubble") { workspace.detailTab = 1 }
                }
            }.buttonStyle(DockButton(width: 132)).padding(.top, 26)
        }
        .padding(.horizontal, 22).frame(maxWidth: .infinity, minHeight: 303).dockPanel()
        .contextMenu { actions }
        #if LAYOUT_TEST
        .background(LayoutProbe(name: "recovery-empty-" + item.id))
        #endif
    }

    private var scopedHeading: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) { batchTitle.fixedSize(); Spacer(minLength: 0); batchTools }
            VStack(alignment: .leading, spacing: 10) { batchTitle; batchTools }
        }
    }

    private var batchTitle: some View {
        HStack(spacing: 12) {
            Text(recent == nil ? "恢复进度" : "本批进度").font(.system(size: 16, weight: .bold))
            if let recent {
                let projects = Set(recent.entries.map(\.target.project)).count
                Text("批次 \(recent.id.uuidString.prefix(6))   ·   \(projects) 个项目   ·   \(recent.entries.count) 条会话")
                    .font(.system(size: 12)).foregroundStyle(DockInk.muted)
            }
        }.frame(minHeight: 35)
    }

    private var status: RecoveryDisplay {
        guard recent == nil, display.tone == .neutral, display.title == RecoveryMode.notify.rawValue,
              let rule, rule.options.mode == .notify else { return display }
        if item.pid == nil { return .init(.neutral, "已停止", "等待实例启动") }
        guard let account = workspace.quotaInfo(item), rule.permits(account), !rule.depleted(account),
              account.limits?.short != nil, account.limits?.week != nil else { return display }
        return .init(.success, "监测中", "尚未达到提醒阈值")
    }

    private var heading: some View {
        let status = self.status
        return HStack(spacing: 12) {
            identity.frame(maxWidth: .infinity, alignment: .leading)
            if !expanded {
                HStack(spacing: 7) {
                    Circle().frame(width: 7, height: 7)
                    Text(status.title).fontWeight(.medium)
                }.foregroundStyle(status.tone == .success ? DockInk.green : status.tone.color).frame(width: width >= 700 ? width * 0.13 : 80, alignment: .leading)
                if width >= 700 {
                    Text(status.detail).foregroundStyle(DockInk.muted).help(status.detail)
                        .frame(width: width * 0.24, alignment: .leading)
                }
            }
            if expanded, recent != nil { batchTools }
            else if busy || needsRestart || (recent?.retryCount ?? 0) > 0 {
                actions.fixedSize()
            } else {
                #if RECOVERY_TEST
                testButton
                #endif
                Button("设置", action: edit).buttonStyle(.plain).foregroundStyle(DockInk.blue).frame(width: 64)
                Button { expanded.toggle() } label: {
                    Image(systemName: expanded ? "chevron.down" : "chevron.right").frame(width: 22)
                }.buttonStyle(.plain).foregroundStyle(DockInk.muted)
                    .accessibilityLabel(expanded ? "收起会话" : "展开会话")
            }
        }.font(.system(size: 13)).lineLimit(1).padding(.horizontal, 18).frame(minHeight: expanded ? 63 : 56)
            .contextMenu { actions }
    }

    private var identity: some View {
        Button { expanded.toggle() } label: {
            HStack(spacing: 10) {
                if let index = workspace.active.firstIndex(where: { $0.id == id }) {
                    UnitNumber(number: index + 1, size: expanded ? 28 : 26)
                }
                Text(item.name).font(.system(size: 14, weight: .semibold)).lineLimit(1).help(item.name)
                    .frame(minWidth: width > 850 ? (expanded ? 74 : 99) : 40, alignment: .leading)
                if width > 570 {
                    RecoveryBadge(rule?.options.mode.badgeTitle ?? "已关闭", active: rule?.options.mode.sends == true, secondary: true)
                        .padding(.trailing, expanded && width > 920 ? 42 : 0)
                }
                if width > 845 {
                    let source = independent ? "独立规则" : "跟随全局"
                    if expanded, let recent {
                        Text("\(source)   ·   本批开始于 \(recent.started.formatted(.dateTime.hour(.twoDigits(amPM: .omitted)).minute(.twoDigits)))")
                            .foregroundStyle(DockInk.muted)
                    } else { Text(source).foregroundStyle(DockInk.muted) }
                }
                Spacer(minLength: 0)
            }.contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityHint(expanded ? "收起会话" : "展开会话")
    }

    private var batchTools: some View {
        HStack(spacing: 10) {
            if let recent {
                Button { log = true } label: {
                    if scoped { Label("本批日志", systemImage: "clock.arrow.circlepath") } else { Text("本批日志") }
                }.buttonStyle(.plain).foregroundStyle(DockInk.blue).padding(.horizontal, 12)
                if busy && recent.result == nil && !workspace.activeCountdown.contains(id) {
                    let paused = workspace.pausedDispatch.contains(recent.id)
                    Button(paused ? "继续派发" : "暂停派发", systemImage: paused ? "play" : "pause") {
                        if paused { workspace.pausedDispatch.remove(recent.id) }
                        else { control = BatchControl(id: recent.id, pause: true) }
                    }.buttonStyle(DockButton(width: scoped ? 114 : 110))
                        .disabled(!paused && !recent.entries.contains { $0.phase == .queued && $0.progressed != true })
                    Button("停止本批") { control = BatchControl(id: recent.id, pause: false) }
                        .buttonStyle(.plain).foregroundStyle(Color.red).fontWeight(.medium)
                        .frame(width: scoped ? 102 : 96, height: 35)
                        .background(Color.red.opacity(0.09), in: RoundedRectangle(cornerRadius: 8))
                    if !scoped { editButton }
                } else { actions }
            }
        }.font(.system(size: 13)).fixedSize()
    }

    private var editButton: some View {
        Button(action: edit) {
            Image(systemName: "slider.horizontal.3").frame(width: 22, height: 22)
        }.buttonStyle(.plain).foregroundStyle(DockInk.muted).help("实例设置").accessibilityLabel("实例设置")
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
                Button("核对会话") { expanded = true; log = true }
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
            if !scoped { editButton }
        }.buttonStyle(.plain).foregroundStyle(DockInk.blue)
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
                    Button("放弃队列", role: .destructive) { log = false; confirmation = .discard(recent.id) }
                        .buttonStyle(.link).disabled(workspace.busy).help("放弃本批未发送的任务")
                }
                #if RECOVERY_TEST
                checkButton.buttonStyle(.link)
                #endif
                if rule != nil, !busy, recent?.intent == nil, item.hasLogin, item.pid != nil {
                    Button("按规则恢复") { workspace.scheduleRecovery(id) }
                        .buttonStyle(.link).disabled(unavailable).help("立即按已保存的规则检查，符合条件时会切号并发送指令")
                }
                Button("查看实例") { log = false; workspace.selection = id }.buttonStyle(.link)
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
        .dockPanel()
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
