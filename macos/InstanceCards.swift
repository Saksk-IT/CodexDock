import SwiftUI

struct TourExample: View {
    let tabs: Bool
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                UnitNumber(number: 1, size: 40, strong: true)
                Text("前端开发").bold()
                Spacer()
                Text("示例数据").foregroundStyle(DockInk.muted)
            }
            if tabs {
                VStack(alignment: .leading, spacing: 16) {
                    ForEach(["账号与额度", "最近会话", "会话恢复", "网络代理"], id: \.self) { name in Text(name) }
                }.foregroundStyle(DockInk.blue)
            } else {
                BalanceLine(title: "5 小时剩余", value: 76, caption: "", tone: DockInk.green)
                BalanceLine(title: "本周剩余", value: 64, caption: "", tone: DockInk.green)
                BalanceLine(title: "Skydive", value: 82, caption: "约 49 分钟", tone: DockInk.green)
            }
        }.padding(22).frame(maxWidth: .infinity, maxHeight: .infinity).dockPanel()
    }
}

struct MeterLine: View {
    let value: Double?
    let tone: Color
    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Capsule().fill(DockInk.line)
                Capsule().fill(tone).frame(width: g.size.width * min(100, max(0, value ?? 0)) / 100)
            }
        }.frame(height: 6)
    }
}

func resetCaption(_ timestamp: Double?) -> String {
    let text = countdown(timestamp, now: Date())
    return text.isEmpty || text == "待刷新" ? text : text + "后重置"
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
                    .spotlight(1)
            }
            if all.isEmpty {
                empty.padding(.top, 38)
            } else {
                toolbar(all).padding(.top, 21)
                ScrollView {
                    if rows.isEmpty {
                        ContentUnavailableView("没有匹配的实例", systemImage: "magnifyingglass")
                    } else {
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: list ? 800 : 292), spacing: 16)], spacing: 16) {
                            ForEach(rows, id: \.element.id) { index, item in
                                UnitCard(
                                    workspace: workspace, item: item, number: index + 1, list: list,
                                    edit: { edit(Draft(item)) }, bind: { binding = item }
                                ).spotlight(2, enabled: index == 0)
                            }
                        }
                        if let low = rows.first(where: { matches($0.element, 3) })?.element {
                            alert(low).padding(.top, 16)
                        }
                    }
                }.padding(.top, 23)
            }
            RefreshFooter(workspace: workspace).padding(.top, 14)
        }.pageInset().disabled(workspace.busy)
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
                    Button("导入账号", systemImage: "square.and.arrow.down") { workspace.chooseAccountFiles() }.buttonStyle(
                        DockButton(width: 134))
                    Button("添加账号", systemImage: "plus") { edit(.account()) }.buttonStyle(
                        DockButton(kind: .main, width: 134))
                } else {
                    Button("新建实例", systemImage: "plus", action: create).buttonStyle(DockButton(kind: .main, width: 134))
                }
            }.spotlight(0, enabled: workspace.library.isEmpty).padding(.vertical, 10)
            Divider().frame(maxWidth: 460)
            Text("①  添加账号       〉       ②  绑定实例       〉       ③  启动项目").foregroundStyle(DockInk.muted)
        }.frame(maxWidth: .infinity, maxHeight: .infinity).dockPanel()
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
                Text(resetCaption(hourly ? q?.shortReset : q?.weekReset) + "  可手动切换到备用账号。").foregroundStyle(
                    DockInk.muted)
            }.lineLimit(1)
            Spacer(minLength: 0)
            Button("恢复规则") { rule = item }.buttonStyle(.link).foregroundStyle(DockInk.blue)
            Button("切换账号", systemImage: "arrow.left.arrow.right") { binding = item }
                .buttonStyle(DockButton()).disabled(!workspace.readyForSwitch(item))
        }.padding(.horizontal, 18).frame(height: 76).dockPanel()
    }
}

private struct UnitCard: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    let number: Int
    let list: Bool
    let edit: () -> Void
    let bind: () -> Void
    private var tone: Color { DockInk.palette[(number - 1) % 3] }
    private var info: Account? { workspace.quotaInfo(item) }
    private var mail: String { info?.email ?? workspace.related(item)?.email ?? workspace.quotaStatus(item) }

    var body: some View {
        if list {
            HStack(spacing: 14) {
                UnitNumber(number: number, size: 40, strong: true)
                Button {
                    workspace.selection = item.id
                } label: {
                    VStack(alignment: .leading, spacing: 5) {
                        Text(item.name).bold()
                        Text(mail).foregroundStyle(DockInk.muted)
                    }
                }.buttonStyle(.plain)
                Spacer()
                Text("5h  \(percent(info?.limits?.short))   本周  \(percent(info?.limits?.week))")
                actions.frame(maxWidth: 283)
            }.lineLimit(1).padding(18).dockPanel()
        } else {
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
                                Text(status.isEmpty ? info?.plan ?? "已验证" : status).font(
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
                }.buttonStyle(.plain)
                actions.padding(.horizontal, 18)
            }.frame(height: 436, alignment: .top).clipShape(RoundedRectangle(cornerRadius: 12))
                .dockPanel().shadow(color: .black.opacity(0.04), radius: 2, y: 2)
        }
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
            BalanceLine(title: "5 小时剩余", value: q?.short, caption: resetCaption(q?.shortReset), tone: tone)
            BalanceLine(title: "本周剩余", value: q?.week, caption: resetCaption(q?.weekReset), tone: tone)
            BalanceLine(
                title: "Skydive", value: trial?.remaining, caption: trial?.estimate ?? "", tone: tone,
                text: trial?.percentage)
        }
    }

    private var actions: some View {
        HStack(spacing: 8) {
            Button(item.pid == nil ? "启动实例" : "定位窗口", systemImage: item.pid == nil ? "play" : "macwindow") {
                workspace.openDesktop(item)
            }
            .buttonStyle(DockButton(kind: .accent, width: 112)).disabled(
                workspace.state?.desktop == nil || workspace.launching.contains(item.id))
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
