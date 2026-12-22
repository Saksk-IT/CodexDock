import SwiftUI

extension Workspace {
    // A replay, including the very first two screens, must not display any live data.
    static func tourExample(step: Int) -> Workspace {
        let demo = Workspace(awaitingPermissions: true, tutorial: true)
        var items: [Instance] = []
        let now = Date().timeIntervalSince1970
        if step >= 2 {
            let examples: [(String, String, Int, Int, Int, Int, Int, [Int])] = [
                ("前端开发", "lin", 76, 64, 82, 136, 78, [10000, 16000, 21000, 12000, 17000, 25400, 18600]),
                ("接口服务", "remy", 8, 48, 55, 48, 33, [18000, 24000, 17000, 29000, 16000, 26000, 32400]),
                ("自动化测试", "mika", 100, 86, 74, 0, 122, [6200, 6700, 10000, 14600, 7500, 9800, 7200])
            ]
            for (i, row) in examples.enumerated() {
                let (name, mail, short, week, sky, minutes, hours, trend) = row
                let id = "tour-\(i)", email = mail + ".studio@example.com"
                let sample = Instance(id: id, name: name, project: "web-client", home: "", workdir: "web-client",
                                      pid: i == 2 ? nil : Int32(100 + i), options: Options(), hasLogin: true,
                                      accountId: step == 4 ? "tour-account-\(i)" : nil, email: email)
                items.append(sample)
                let quota = Limits(short: Double(short), week: Double(week),
                                   shortReset: minutes == 0 ? nil : now + Double(minutes * 60),
                                   weekReset: now + Double(hours * 3600), allowed: true, credits: nil, expiry: nil)
                let trial = SkydiveQuota.Trial(remaining: Double(sky), exhausted: false, minutes: Int((Double(sky) * 0.6).rounded()),
                                               resetAt: nil, willReset: true)
                let daily = trend.enumerated().map { slot, tokens in
                    let day = Calendar.current.date(byAdding: .day, value: slot - 6, to: Date()) ?? Date()
                    return UsageDay(date: day.formatted(Date.ISO8601FormatStyle(timeZone: .current).year().month().day()), tokens: tokens)
                }
                demo.accounts[id] = Account(email: email, plan: "Plus", workspace: nil, updated: now, limits: quota,
                                            warning: nil, message: nil, reply: nil, daily: daily,
                                            skydive: .init(endsAt: now + 900000, trial: trial))
            }
        }
        demo.state = Snapshot(instances: items, desktop: nil, desktopError: nil, cli: nil, cliError: nil, models: [], efforts: [])
        if step == 4 {
            // Build an in-memory batch only. The tutorial never enqueues work.
            let run = UUID()
            demo.activities = [
                Activity(name: "lin.studio@example.com", title: "账号测智", message: "已生成 SVG", reply: "示例回复",
                         runID: run, ordinal: 0, total: 3, accountID: items[0].accountId),
                Activity(name: "remy.studio@example.com", title: "账号测智", message: "已生成 SVG", reply: "示例回复",
                         runID: run, ordinal: 1, total: 3, accountID: items[1].accountId),
                Activity(name: "evan.studio@example.com", title: "刷新额度", message: "登录已失效", failed: true),
                Activity(name: "前端开发 · 3 个项目", title: "会话恢复", message: "3 个项目"),
                Activity(name: "noah.studio@example.com", title: "账号授权", message: "身份已核对"),
                Activity(name: "jo.studio@example.com", title: "提前唤醒", message: "已收到回复", reply: "示例回复"),
                Activity(name: "接口服务", title: "启动实例", message: "已打开桌面版"),
                Activity(name: "前端开发", title: "账号测智", message: "发送前已取消", details: "鹈鹕测试", wasCancelled: true)
            ]
            let task = QueuedTask(id: items[2].id, action: "test", parameters: ["prompt": "示例任务"],
                                  runID: run, ordinal: 2, total: 3, label: "mika.studio@example.com", accountID: items[2].accountId)
            demo.executing = [task.id: task]
            demo.jobs = [task.id: "账号测智"]
            demo.batch = [QueuedTask(id: "tour-queued", action: "wake", parameters: [:], label: "alex.studio@example.com")]
            for i in demo.activities.indices { demo.activities[i].date = Date(timeIntervalSince1970: now - Double(i * 83)) }
            demo.selection = "activities"
        } else if step == 3 { demo.selection = items.first?.id }
        return demo
    }
}

struct MeterLine: View {
    let value: Double?
    let tone: Color
    var height: CGFloat = 6
    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Capsule().fill(DockInk.line)
                Capsule().fill(tone).frame(width: g.size.width * min(100, max(0, value ?? 0)) / 100)
            }
        }.frame(height: height)
    }
}

func resetCaption(_ timestamp: Double?) -> String {
    guard let timestamp, timestamp > 0 else { return "" }
    let caption = SharedCore.accountCardHint(0, reset: timestamp, now: Date())
    return caption == "待刷新" ? caption : caption + "重置"
}

struct BalanceLine: View {
    let title: String
    let value: Double?
    let caption: String
    let tone: Color
    var text: String?
    var body: some View {
        let low = (value ?? 100) <= 10
        VStack(spacing: 6) {
            HStack(spacing: 8) {
                Text(title).font(.system(size: 13, weight: .semibold)).foregroundStyle(DockInk.text).frame(
                    width: 75, alignment: .leading)
                Text(caption).font(.system(size: 12)).foregroundStyle(DockInk.muted).truncationMode(.tail)
                Spacer(minLength: 0)
                Text(text ?? percent(value)).font(.system(size: 18, weight: .bold)).foregroundStyle(
                    low ? DockInk.orange : DockInk.ink)
            }.lineLimit(1).minimumScaleFactor(0.77)
            MeterLine(value: value, tone: low ? DockInk.orange : tone)
        }.frame(height: 63)
    }
}

struct InstanceOverview: View {
    @ObservedObject var workspace: Workspace
    let create: () -> Void
    let edit: (Draft) -> Void
    @State private var search = ""
    @State private var filter = 0
    @State private var importing = false
    @State private var binding: Instance?
    @State private var rule: Instance?
    @AppStorage("overviewList") private var savedList = false
    var touring = false
    private var list: Bool { savedList && !touring }

    private func matches(_ item: Instance, _ scope: Int, _ term: String = "") -> Bool {
        let label = [
            item.name, workspace.related(item)?.name ?? "",
            workspace.quotaInfo(item)?.email ?? workspace.related(item)?.email ?? "",
        ]
        return SharedCore.matches(
            scope, item.pid != nil, workspace.quotaInfo(item)?.limits?.low == true, label.joined(separator: "\n"), term)
    }

    var body: some View {
        let all = workspace.active
        let rows = Array(all.enumerated()).filter { touring || matches($0.element, filter, search) }
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Text("实例总览").font(.system(size: 26, weight: .bold)).frame(height: 35).lineLimit(1)
                    #if LAYOUT_TEST
                        .background(LayoutProbe(name: "overview-title"))
                    #endif
                Spacer()
                if !workspace.tutorial || !all.isEmpty {
                    Button("刷新额度", systemImage: "arrow.clockwise") { workspace.enqueue(all.filter(\.hasLogin)) }
                        .buttonStyle(DockButton(width: 116)).disabled(
                            workspace.state?.cli == nil || !all.contains(where: \.hasLogin)
                        )
                        #if LAYOUT_TEST
                            .background(LayoutProbe(name: "overview-refresh"))
                        #endif
                    Button("新建实例", systemImage: "plus", action: create).buttonStyle(DockButton(kind: .main, width: 116))
                        #if LAYOUT_TEST
                            .background(LayoutProbe(name: "overview-create"))
                        #endif
                }
            }
            if all.isEmpty {
                VStack(spacing: 0) {
                    empty
                    if workspace.tutorial { Spacer(minLength: 0).frame(maxHeight: 68) }
                }.dockPanel().padding(.top, 38)
            } else {
                toolbar(all).padding(.top, 21)
                ScrollView {
                    if rows.isEmpty {
                        ContentUnavailableView("没有匹配的实例", systemImage: "magnifyingglass")
                    } else {
                        if list {
                            InstanceList(workspace: workspace, rows: rows, edit: { edit(Draft($0)) }, bind: { binding = $0 })
                        } else {
                            LazyVGrid(columns: [GridItem(.adaptive(minimum: 292), spacing: 16)], spacing: 16) {
                                ForEach(rows, id: \.element.id) { index, item in
                                    UnitCard(
                                        workspace: workspace, item: item, number: index + 1,
                                        edit: { edit(Draft(item)) }, bind: { binding = item }
                                    ).spotlight(2, enabled: index == 0)
                                }
                            }
                        }
                        if let low = rows.first(where: { matches($0.element, 3) })?.element {
                            alert(low).padding(.top, list ? 40 : 16)
                        }
                    }
                }.padding(.top, 23)
            }
            if workspace.tutorial && all.isEmpty {
                Color.clear.frame(height: 76)
            } else {
                RefreshFooter(workspace: workspace).padding(.top, 14)
            }
        }.pageInset().disabled(workspace.busy)
            .sheet(isPresented: $importing) { ImportAccounts(workspace: workspace) {} }
            .sheet(item: $binding) { BindingSheet(workspace: workspace, unit: $0) }
            .sheet(item: $rule) { RecoverySettings(workspace: workspace, item: $0, selected: []) }
    }

    private var empty: some View {
        VStack(spacing: 20) {
            DockLogo(size: 58)
            Text("创建第一个工作实例").font(.system(size: 23, weight: .bold))
            Text(workspace.library.isEmpty ? "先添加并授权账号，再为项目创建实例。每个实例单独保留登录状态和会话。" : "为项目选择账号和工作目录，每个实例单独保留登录状态和会话。")
                .foregroundStyle(DockInk.muted)
            HStack(spacing: 12) {
                if workspace.library.isEmpty {
                    Button("导入账号", systemImage: "square.and.arrow.down") { importing = true }.buttonStyle(
                        DockButton(width: 134))
                    Button("添加账号", systemImage: "plus") { edit(.account()) }.buttonStyle(
                        DockButton(kind: .main, width: 134))
                } else {
                    Button("新建实例", systemImage: "plus", action: create).buttonStyle(DockButton(kind: .main, width: 134))
                }
            }.spotlight(0, enabled: workspace.library.isEmpty).padding(.vertical, 10)
            Divider().frame(maxWidth: 460)
            Text("①  添加账号       〉       ②  绑定实例       〉       ③  启动项目").foregroundStyle(DockInk.muted)
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func toolbar(_ all: [Instance]) -> some View {
        let names = (0..<4).map { i in
            SharedCore.workbenchLabel(0, i) + "  " + String(all.filter { matches($0, i) }.count)
        }
        return HStack(spacing: 12) {
            DockTabs(names: names, index: $filter)
            Spacer(minLength: 0)
            HStack {
                Image(systemName: "magnifyingglass")
                TextField("搜索实例或账号", text: $search).textFieldStyle(.plain)
            }.foregroundStyle(DockInk.muted).padding(.horizontal, 10).frame(maxWidth: 238).frame(height: 35).dockPanel(
                8)
            HStack(spacing: 0) {
                ForEach([false, true], id: \.self) { mode in
                    Button {
                        savedList = mode
                    } label: {
                        Image(systemName: mode ? "list.bullet" : "square.grid.2x2")
                            .frame(width: 34, height: 28).foregroundStyle(list == mode ? DockInk.blue : DockInk.muted)
                            .background(
                                list == mode ? DockInk.panel : Color.clear, in: RoundedRectangle(cornerRadius: 6))
                    }.buttonStyle(.plain).help(mode ? "列表视图" : "卡片视图")
                }
            }.padding(3).background(DockInk.line, in: RoundedRectangle(cornerRadius: 8))
        }.background(alignment: .bottom) { DockInk.line.frame(height: 1) }
    }

    private func alert(_ item: Instance) -> some View {
        let q = workspace.quotaInfo(item)?.limits
        let hourly = (q?.short ?? 100) <= 10
        return HStack(spacing: 14) {
            Image(systemName: "bell").font(.title3).foregroundStyle(DockInk.orange).frame(width: 40, height: 40)
                .background(DockInk.orange.opacity(0.09), in: RoundedRectangle(cornerRadius: 12))
            VStack(alignment: .leading, spacing: 6) {
                Text(item.name + (hourly ? "的 5 小时额度仅剩 " : "的本周额度仅剩 ") + percent(hourly ? q?.short : q?.week)).font(
                    .headline)
                let reset = resetCaption(hourly ? q?.shortReset : q?.weekReset)
                let prefix = reset.isEmpty ? "" : reset == "待刷新" ? "待刷新。" : "预计 " + reset + "。"
                Text(prefix + (workspace.tutorial ? "当前仅提醒，" : "") + "可手动切换到备用账号。")
                    .foregroundStyle(DockInk.muted)
            }.lineLimit(1)
            Spacer(minLength: 0)
            Button("恢复规则") { rule = item }.buttonStyle(.link).foregroundStyle(DockInk.blue)
            Button("切换账号", systemImage: "arrow.left.arrow.right") { binding = item }
                .buttonStyle(DockButton()).disabled(!workspace.readyForSwitch(item))
        }.padding(.horizontal, 18).frame(height: 76).dockPanel()
    }
}

// Share column boundaries between the heading and every row. At small
// window sizes the user can scroll to the remaining columns without wrapping.
private struct InstanceList: View {
    @ObservedObject var workspace: Workspace
    let rows: [(offset: Int, element: Instance)]
    let edit: (Instance) -> Void
    let bind: (Instance) -> Void

    var body: some View {
        GeometryReader { area in
            let width = max(900, area.size.width)
            ScrollView(.horizontal) {
                VStack(spacing: 0) {
                    HStack(spacing: 0) {
                        Text("实例与账号").frame(width: width * 0.262, alignment: .leading)
                        Text("5 小时剩余").frame(width: width * 0.162, alignment: .leading)
                        Text("本周剩余").frame(width: width * 0.158, alignment: .leading)
                        Text("Skydive").frame(width: width * 0.146, alignment: .leading)
                        Text("今日用量").frame(width: width * 0.126, alignment: .leading)
                        Text("操作")
                    }.font(.system(size: 12, weight: .medium)).foregroundStyle(DockInk.muted)
                        .padding(.horizontal, 20).frame(width: width, height: 42, alignment: .leading)
                        .background(DockInk.rail.opacity(0.7)).overlay(alignment: .bottom) { DockInk.line.frame(height: 1) }
                    ForEach(rows, id: \.element.id) { index, item in
                        row(item, number: index + 1, width: width)
                            .overlay(alignment: .bottom) {
                                if item.id != rows.last?.element.id { DockInk.line.frame(height: 1).padding(.horizontal, 20) }
                            }
                    }
                }.frame(width: width).clipShape(RoundedRectangle(cornerRadius: 12)).dockPanel()
            }
        }.frame(height: 42 + 123 * CGFloat(rows.count))
        #if LAYOUT_TEST
        .background(LayoutProbe(name: "instance-list"))
        #endif
    }

    private func metric(_ amount: Double?, _ hint: String, _ tone: Color, label: String? = nil) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 0) {
                Text(label ?? percent(amount)).font(.system(size: 15, weight: .semibold))
                    .minimumScaleFactor(0.8).frame(width: 48, alignment: .leading)
                MeterLine(value: amount, tone: (amount ?? 100) <= 10 ? DockInk.orange : tone)
                    .frame(maxWidth: 70)
            }
            Text(hint).font(.system(size: 12)).foregroundStyle(DockInk.muted).minimumScaleFactor(0.8)
        }.accessibilityElement(children: .combine)
    }

    private func row(_ item: Instance, number: Int, width: CGFloat) -> some View {
        let info = workspace.quotaInfo(item)
        let q = info?.limits
        let now = Date()
        let status = info?.skydive.flatMap { SharedCore.skydiveStatus($0, now: now) }
        let trial = status == nil ? info?.skydive?.trial : nil
        let tone = DockInk.palette[(number - 1) % 3]
        let email = info?.email ?? workspace.related(item)?.email ?? workspace.quotaStatus(item)
        let running = item.pid != nil
        let trend = SharedCore.week(info?.daily)
        return HStack(spacing: 0) {
            Button { workspace.selection = item.id } label: {
                HStack(spacing: 0) {
                    HStack(spacing: 13) {
                        UnitNumber(number: number, size: 34)
                        VStack(alignment: .leading, spacing: 10) {
                            HStack(spacing: 8) {
                                Text(item.name).font(.system(size: 15, weight: .semibold)).truncationMode(.middle)
                                    .frame(minWidth: min(88, width * 0.088), alignment: .leading).help(item.name)
                                Circle().fill(running ? DockInk.green : DockInk.muted).frame(width: 7, height: 7)
                                Text(workspace.desktopProgress[item.id]?.rawValue ?? workspace.desktopStatus(item))
                                    .font(.system(size: 12, weight: .medium)).foregroundStyle(running ? DockInk.green : DockInk.muted)
                                    .fixedSize()
                            }
                            Text(email).truncationMode(.middle).foregroundStyle(DockInk.muted).help(email)
                        }.font(.system(size: 13))
                    }.padding(.trailing, 12).frame(width: width * 0.262, alignment: .leading)
                    metric(q?.short, SharedCore.accountCardHint(q?.short, reset: q?.shortReset, now: now), tone)
                        .frame(width: width * 0.162, alignment: .leading)
                    metric(q?.week, SharedCore.accountCardHint(q?.week, reset: q?.weekReset, now: now), tone)
                        .frame(width: width * 0.158, alignment: .leading)
                    metric(trial?.remaining, trial?.estimate ?? status ?? "", tone, label: trial?.percentage)
                        .frame(width: width * 0.146, alignment: .leading)
                    VStack(alignment: .leading, spacing: 10) {
                        Text(tokenText(trend?[6])).font(.system(size: 15, weight: .semibold))
                        if let trend { Sparkline(values: trend, tone: tone).frame(width: 72, height: 20) }
                    }.frame(width: width * 0.126 - 11, alignment: .leading)
                }.contentShape(Rectangle())
            }.buttonStyle(DockPlain())
            Button(running ? "定位窗口" : "启动实例") { workspace.openInstance(item) }
                .buttonStyle(DockButton(width: width < 1050 ? 82 : 92)).disabled(!workspace.canOpenInstance(item))
            Spacer(minLength: 4)
            DesktopControls(workspace: workspace, item: item, edit: { edit(item) }, bind: { bind(item) })
        }.lineLimit(1).padding(.horizontal, 20).frame(width: width, height: 123)
        #if LAYOUT_TEST
        .background(LayoutProbe(name: "instance-list-row-" + item.id))
        #endif
    }
}

private struct UnitCard: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    let number: Int
    let edit: () -> Void
    let bind: () -> Void
    private var tone: Color { DockInk.palette[(number - 1) % 3] }
    private var info: Account? { workspace.quotaInfo(item) }
    private var mail: String { info?.email ?? workspace.related(item)?.email ?? workspace.quotaStatus(item) }

    var body: some View {
        VStack(spacing: 0) {
            Button {
                workspace.selection = item.id
            } label: {
                VStack(spacing: 0) {
                    hero
                    VStack(spacing: 0) {
                        HStack {
                            Image(systemName: "person.crop.circle").foregroundStyle(DockInk.muted)
                            Text(mail).lineLimit(1).truncationMode(.middle).help(mail)
                            Spacer(minLength: 0)
                            let status = workspace.quotaStatus(item)
                            Text(status.isEmpty ? (info?.plan?.lowercased() == "plus" ? "Plus" : info?.plan ?? "已验证") : status).font(
                                .system(size: 12, weight: .semibold)
                            )
                            .lineLimit(1).padding(.horizontal, 8).padding(.vertical, 4)
                            .foregroundStyle(DockInk.blue).background(
                                DockInk.tint, in: RoundedRectangle(cornerRadius: 6))
                        }.frame(height: 52)
                        Divider()
                        balances
                        Divider()
                        HStack {
                            let week = SharedCore.week(info?.daily)
                            Text("今日用量").font(.system(size: 12)).foregroundStyle(DockInk.muted)
                            Text(tokenText(week?[6])).bold()
                            Spacer()
                            if let week { Sparkline(values: week, tone: tone).frame(width: 94, height: 25) }
                        }.frame(height: 46)
                    }.padding(.horizontal, 20)
                }.contentShape(Rectangle())
            }.buttonStyle(DockPlain())
            actions.padding(.horizontal, 18)
        }.frame(height: 436, alignment: .top).clipShape(RoundedRectangle(cornerRadius: 12))
            .dockPanel().shadow(color: .black.opacity(0.04), radius: 2, y: 2)
    }

    private var hero: some View {
        HStack(spacing: 12) {
            UnitNumber(number: number, size: 40, strong: true)
            VStack(alignment: .leading, spacing: 6) {
                Text(item.name).font(.system(size: 17, weight: .bold)).lineLimit(1).help(item.name)
                HStack(spacing: 6) {
                    Circle().fill(item.pid == nil ? DockInk.muted : DockInk.green).frame(width: 7, height: 7)
                    Text(workspace.desktopProgress[item.id]?.rawValue ?? workspace.desktopStatus(item)).font(
                        .system(size: 12, weight: .medium))
                }
            }
            Spacer(minLength: 0)
        }.padding(.horizontal, 18).frame(height: 91).foregroundStyle(Color(red: 0.10, green: 0.16, blue: 0.24))
            .background {
                if DockInk.landscapes.count == 3 {
                    Image(nsImage: DockInk.landscapes[(number - 1) % 3]).resizable().accessibilityHidden(true)
                } else {
                    tone.opacity(0.15)
                }
            }
    }

    private var balances: some View {
        let q = info?.limits
        let trial = info?.skydive?.trial
        return VStack(spacing: 0) {
            BalanceLine(title: "5 小时剩余", value: q?.short, caption: q?.short == 100 && q?.shortReset == nil ? "可用" : resetCaption(q?.shortReset), tone: tone)
            BalanceLine(title: "本周剩余", value: q?.week, caption: resetCaption(q?.weekReset), tone: tone)
            BalanceLine(
                title: "Skydive", value: trial?.remaining, caption: trial?.estimate ?? "", tone: tone,
                text: trial?.percentage)
        }
    }

    private var actions: some View {
        HStack(spacing: 8) {
            Button(item.pid == nil ? "启动实例" : "定位窗口", systemImage: item.pid == nil ? "play" : "macwindow") {
                workspace.openInstance(item)
            }
            .buttonStyle(DockButton(kind: .accent, width: 112)).disabled(
                !workspace.canOpenInstance(item))
            Button(item.accountId == nil ? "选择账号" : "切换账号", systemImage: "arrow.left.arrow.right", action: bind)
                .buttonStyle(DockButton(width: 110)).disabled(!workspace.readyForSwitch(item))
            Spacer(minLength: 0)
            DesktopControls(workspace: workspace, item: item, edit: edit)
        }.frame(height: 35)
    }
}

struct RefreshFooter: View {
    @ObservedObject var workspace: Workspace
    var item: Instance?
    @AppStorage("liveSeconds") private var live = 0
    @AppStorage("poolSeconds") private var pool = 0
    private func interval(_ n: Int) -> String { n <= 0 ? "手动刷新" : (n < 60 ? "每 \(n) 秒" : "每 \(n/60) 分钟") }
    var body: some View {
        let latest = (item.map { [$0] } ?? workspace.active).compactMap { workspace.quotaInfo($0)?.updated }.max()
        HStack {
            Image(systemName: "clock")
            Text(
                latest.map { "上次刷新  " + Date(timeIntervalSince1970: $0).formatted(date: .omitted, time: .standard) }
                    ?? "尚未刷新")
            Spacer()
            Text(
                item == nil
                    ? "运行中\(interval(live))   ·   其他账号\(interval(pool))"
                    : "当前账号" + interval(item?.pid == nil ? pool : live))
        }.font(.system(size: 12)).foregroundStyle(DockInk.muted).frame(height: 32)
    }
}
