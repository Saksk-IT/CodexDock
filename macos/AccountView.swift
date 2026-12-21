import Charts
import SwiftUI

func percent(_ value: Double?) -> String {
    guard let value else { return "—" }
    return value.formatted(.number.precision(.fractionLength(0...2))) + "%"
}

func countdown(_ timestamp: Double?, now: Date) -> String {
    guard let timestamp, timestamp > 0 else { return "" }
    let seconds = timestamp - now.timeIntervalSince1970
    if seconds <= 0 { return "待刷新" }
    let minutes = Int(min(seconds / 60, 525600).rounded(.up))
    if minutes >= 1440 { return "\(minutes / 1440) 天 \(minutes / 60 % 24) 小时" }
    return "\(minutes / 60) 小时 \(minutes % 60) 分"
}

struct QuotaMeter: View {
    let label: String
    let value: Double?
    let reset: Double?

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Text(label)
                Spacer()
                Text(percent(value)).font(.title2.weight(.semibold)).monospacedDigit()
            }
            ProgressView(value: value ?? 0, total: 100)
                .tint((value ?? 100) <= 10 ? Color.orange : Color.accentColor)
                .accessibilityLabel(label + "剩余 " + percent(value))
            TimelineView(.periodic(from: .now, by: 60)) { tick in
                let text = countdown(reset, now: tick.date)
                Text(text.isEmpty ? "未提供重置时间" : (text == "待刷新" ? "已到重置时间，请刷新" : "\(text)后重置"))
                    .font(.callout).foregroundStyle(.secondary)
                    .help(reset.map { Date(timeIntervalSince1970: $0).formatted() } ?? "")
            }
        }.frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct AccountView: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    @State private var composing = false
    @State private var action = ""
    @State private var confirming = false
    @State private var swapping = false
    @State private var binding = false
    @State private var identity: [String: String] = [:]

    private var account: Account? { workspace.accounts[item.id] }
    private var empty: Bool { !item.hasLogin && account == nil }
    private var job: String? { workspace.jobs[item.id] ?? (workspace.batch.contains(where: { $0.id == item.id }) ? "排队中" : nil) }
    private var offline: Bool { workspace.state?.cli == nil }
    private var commands: [String: String] {
        ["redeem": "使用一张重置卡", "logout": "退出登录"]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            if empty { emptyCard }
            else {
            GroupBox {
                VStack(alignment: .leading, spacing: 14) {
                    HStack {
                        VStack(alignment: .leading, spacing: 5) {
                            Text(account?.email ?? item.email ?? workspace.related(item)?.email ?? "已检测到登录文件")
                                .font(.headline).textSelection(.enabled).lineLimit(1)
                            Text(subtitle).font(.callout).foregroundStyle(.secondary).lineLimit(2)
                        }
                        Spacer()
                        if let job {
                            ProgressView().controlSize(.small)
                            Text(job)
                            if let panel = workspace.loginWindows[item.id] {
                                Button("返回授权") { panel.show() }
                            } else if job != "使用重置卡" { Button("取消") { workspace.cancel(item.id) } }
                        } else {
                            Button("刷新额度") { workspace.enqueue([item]) }.disabled(offline)
                            Menu("授权") {
                                Button(item.hasLogin ? "重新授权…" : "打开授权窗口…") { workspace.openLogin(item) }
                                    .disabled(offline || item.pid != nil)
                                if item.isAccount != true {
                                    Button("在终端登录…") { workspace.run(["terminal-login", item.id]) }.disabled(offline)
                                    Button("与其他实例互换账号…") { swapping = true }.disabled(offline)
                                    if item.accountId != nil {
                                        Button("解除绑定…") { workspace.requestUnbind(item) }
                                            .disabled(item.pid != nil || workspace.occupied(item))
                                    }
                                    Divider()
                                    Button("退出登录…") { request("logout") }.disabled(offline)
                                }
                            }.fixedSize().disabled(offline && item.accountId == nil)
                        }
                    }
                    if item.isAccount != true {
                        HStack {
                            let linked = workspace.related(item)
                            Label(linked.map { $0.name == $0.email ? "已绑定账号库" : "已绑定 · " + $0.name } ?? "未关联账号库", systemImage: "link")
                                .lineLimit(1).foregroundStyle(.secondary)
                            Spacer()
                        }
                    }
                    if let warning = workspace.issues[item.id] ?? workspace.state?.cliError {
                        Label(warning, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let failure = workspace.refresh.failures[item.id] {
                        HStack {
                            if let retry = failure.retry {
                                if workspace.refresh.interval(item) > 0 && UserDefaults.standard.bool(forKey: "retryQuota") {
                                    Text("下次重试 \(retry.formatted(date: .omitted, time: .standard))")
                                } else { Text("等待下次刷新") }
                            } else { Text("请重新登录后再刷新") }
                            Spacer()
                            Button("立即重试") { workspace.enqueue([item]) }.disabled(offline || job != nil)
                        }.font(.callout)
                    }
                    Divider()
                    HStack(spacing: 18) {
                        QuotaMeter(label: "5 小时剩余", value: account?.limits?.short, reset: account?.limits?.shortReset)
                        Divider()
                        QuotaMeter(label: "本周剩余", value: account?.limits?.week, reset: account?.limits?.weekReset)
                    }
                    if let info = account {
                        if let skydive = info.skydive {
                            Divider()
                            SkydiveMeter(quota: skydive)
                                #if LAYOUT_TEST
                                .background(SidebarProbe(key: "account-skydive"))
                                #endif
                        }
                        HStack {
                            Text("更新于 \(Date(timeIntervalSince1970: info.updated).formatted())")
                            Spacer()
                            if let count = info.limits?.credits {
                                Text("重置卡 \(count) 张").help(info.limits?.expiry.map {
                                    "最近到期 " + Date(timeIntervalSince1970: $0).formatted()
                                } ?? "")
                                if count > 0 { Button("使用…") { request("redeem") }.disabled(job != nil) }
                            }
                        }.font(.callout).foregroundStyle(.secondary)
                        if info.limits?.allowed == false { Text("当前普通请求不可用").foregroundStyle(.orange) }
                    } else if !offline {
                        Text("在“授权”中选择浏览器或终端登录。已有登录时，点击“刷新额度”核对账号。")
                            .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                }.padding(10)
            }
            }
            if let days = account?.daily, !days.isEmpty { usage(days) }
            if account != nil { tasks.disabled(job != nil || offline) }
            if item.isAccount != true {
            HStack {
                Label(item.options.route, systemImage: "network").lineLimit(1)
                if !item.options.group.isEmpty { Label(item.options.group, systemImage: "folder") }
                if item.options.flagged { Label("降智", systemImage: "flag.fill").foregroundStyle(.orange) }
                Spacer()
                Button("目录与会话文件") {
                    NSWorkspace.shared.open(URL(fileURLWithPath: item.home, isDirectory: true))
                }.disabled(!FileManager.default.fileExists(atPath: item.home))
            }.foregroundStyle(.secondary)
            }
            if !item.options.tags.isEmpty {
                Label(item.options.tags.joined(separator: " · "), systemImage: "tag")
                    .foregroundStyle(.secondary).textSelection(.enabled)
            }
            if !item.options.note.isEmpty {
                Text(item.options.note).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
            }
        }
        .sheet(isPresented: $composing) { TaskComposer(workspace: workspace, items: [item]) }
        .sheet(isPresented: $binding) { BindingSheet(workspace: workspace, unit: item) }
        .sheet(isPresented: $swapping) { SwitchView(workspace: workspace, item: item) }
        .confirmationDialog(commands[action] ?? "确认操作", isPresented: $confirming, titleVisibility: .visible) {
            Button(commands[action] ?? "继续") {
                if action == "logout" { workspace.run(["terminal-logout", item.id]) }
                else {
                    let verb = action, parameters = identity
                    Task { await workspace.execute(verb, item: item, parameters: parameters) }
                }
            }
        } message: {
            let name = identity["email"] ?? item.name
            if action == "logout" { Text("将在终端退出 \(name)。该实例可能需要重新登录。") }
            else { Text("确认给 \(name) 使用一张重置卡？使用后无法撤销。") }
        }
    }

    private var emptyCard: some View {
        GroupBox {
            VStack(spacing: 12) {
                Image(systemName: "person.crop.circle.badge.plus").font(.system(size: 30)).foregroundStyle(.secondary)
                Text(item.isAccount == true ? "等待授权" : "尚未绑定账号").font(.headline)
                if item.pid != nil {
                    Text("可在桌面版登录后刷新，或从账号库选择账号并重启此实例。")
                        .foregroundStyle(.secondary)
                    HStack {
                        Button("选择账号…") { binding = true }.disabled(!workspace.readyForSwitch(item))
                        Button("刷新登录状态") { workspace.run() }
                    }
                } else {
                    Text(item.isAccount == true ? "登录后可查看额度并绑定实例。" : "从账号库选择已授权的账号，也可以直接登录。").foregroundStyle(.secondary)
                    HStack {
                        if item.isAccount != true {
                            Button("绑定账号…") { binding = true }.buttonStyle(.borderedProminent)
                        }
                        Button("打开授权窗口…") { workspace.openLogin(item) }.disabled(offline)
                        if item.isAccount != true {
                            Button("在终端登录…") { workspace.run(["terminal-login", item.id]) }.disabled(offline)
                        }
                    }
                }
            }.frame(maxWidth: .infinity).padding(.vertical, 20)
        }
    }

    private var subtitle: String {
        if let account {
            return [account.plan, account.workspace].compactMap { $0 }.joined(separator: " · ")
        }
        return item.hasLogin ? "刷新后查看套餐和用量" : "可在桌面版或终端中登录"
    }

    private func request(_ verb: String) {
        action = verb
        identity = account?.identity ?? [:]
        identity["key"] = UUID().uuidString
        confirming = true
    }

    private var tasks: some View {
        GroupBox {
            HStack(spacing: 12) {
                Image(systemName: "bolt.circle").font(.title2).foregroundStyle(Color.accentColor)
                VStack(alignment: .leading, spacing: 4) {
                    Text("账号任务").font(.headline)
                    Text("发送自定义测试、鹈鹕绘图题或提前唤醒账号。").font(.callout).foregroundStyle(.secondary)
                }
                Spacer()
                Button("测智与唤醒…") { composing = true }.disabled(account?.limits == nil)
            }.padding(10)
        }
    }

    private func usage(_ days: [UsageDay]) -> some View {
        let recent = Array(days.sorted { $0.date < $1.date }.suffix(14))
        return GroupBox {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text("近期用量").font(.headline)
                    Spacer()
                    let total = recent.reduce(0.0) { $0 + Double($1.tokens) }
                    Text("\(total.formatted(.number.notation(.compactName).precision(.fractionLength(0...2)))) tokens")
                        .monospacedDigit().help("\(total.formatted()) tokens")
                }
                Chart(recent, id: \.date) { row in
                    BarMark(x: .value("日期", String(row.date.suffix(5))), y: .value("用量", row.tokens))
                        .cornerRadius(3)
                        .accessibilityLabel(row.date)
                        .accessibilityValue("\(row.tokens.formatted()) tokens")
                }
                .chartXAxis {
                    AxisMarks(values: recent.enumerated().compactMap { index, day in
                        index.isMultiple(of: max(1, (recent.count + 5) / 6)) ? String(day.date.suffix(5)) : nil
                    }) { value in
                        AxisValueLabel {
                            if let label = value.as(String.self) { Text(label).monospacedDigit().fixedSize() }
                        }
                    }
                }
                .chartYAxis {
                    AxisMarks(position: .leading, values: .automatic(desiredCount: 4)) { value in
                        AxisGridLine()
                        AxisValueLabel {
                            if let n = value.as(Double.self) {
                                Text(n.formatted(.number.notation(.compactName).precision(.fractionLength(0...1))))
                            }
                        }
                    }
                }
                .frame(height: 130)
            }.padding(10)
        }
    }
}

struct SwitchView: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    var resume: Session?
    @Environment(\.dismiss) private var dismiss
    @State private var choice: String?
    @State private var accepted = false

    private var available: [Instance] {
        workspace.active.filter { other in
            guard other.id != item.id, workspace.canSwap(other) else { return false }
            if resume == nil { return true }
            guard let limits = workspace.accounts[other.id]?.limits else { return false }
            return limits.allowed != false && limits.short != 0 && limits.week != 0
        }.sorted {
            let a = workspace.accounts[$0.id]?.limits
            let b = workspace.accounts[$1.id]?.limits
            return min(a?.short ?? 100, a?.week ?? 100) > min(b?.short ?? 100, b?.week ?? 100)
        }
    }

    var body: some View {
        let selected = available.first { $0.id == choice }
        VStack(alignment: .leading, spacing: 16) {
            Text("互换本机登录").font(.title2.bold())
            if let resume {
                Text("核对新身份后，将在终端恢复“\(resume.title)”。不会自动发送提示词。")
                    .lineLimit(3).fixedSize(horizontal: false, vertical: true)
            }
            Text("\(item.name)  ·  \(workspace.accounts[item.id]?.email ?? "请先刷新")").lineLimit(1)
            Text("请先退出两边的桌面版、Skydive 和终端。只显示 10 分钟内已验证、使用文件登录且未标记降智的空闲实例。")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            HStack {
                Button("刷新可用账号") { workspace.enqueue(workspace.active.filter { $0.hasLogin && $0.pid == nil }) }
                if !workspace.jobs.isEmpty || !workspace.batch.isEmpty { ProgressView().controlSize(.small) }
                Spacer()
                if !workspace.canSwap(item) { Text("当前实例尚未就绪").foregroundStyle(.orange) }
            }
            List(available, selection: $choice) { other in
                let info = workspace.accounts[other.id]
                HStack {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(other.name).font(.headline)
                        Text([info?.email, info?.workspace].compactMap { $0 }.joined(separator: " · ")).lineLimit(1)
                    }
                    Spacer()
                    Text("5h \(percent(info?.limits?.short))  周 \(percent(info?.limits?.week))")
                }.tag(other.id).padding(.vertical, 5)
            }.frame(height: 150)
            Text("两个账号将可以访问彼此的本地会话。仅交换登录文件，名称、分组、备注、代理、项目和历史仍留在原实例。")
                .fixedSize(horizontal: false, vertical: true)
            Toggle("两个账号均获准访问对方的项目和历史", isOn: $accepted)
            HStack {
                Spacer()
                Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
                Button(resume == nil ? "确认互换" : "确认互换并恢复") {
                    guard let selected else { return }
                    dismiss()
                    workspace.swap(item, selected, resume: resume)
                }.disabled(!accepted || selected == nil || !workspace.canSwap(item) || workspace.busy)
            }
        }.padding(24).frame(width: 550)
        .onChange(of: choice) { accepted = false }
        .onChange(of: workspace.accounts[item.id]?.binding) { accepted = false }
        .onChange(of: workspace.accounts[choice ?? ""]?.binding) { accepted = false }
    }
}
