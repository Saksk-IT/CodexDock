import SwiftUI

func tokenText(_ number: Int?) -> String {
    guard let number else { return "—" }
    let style = FloatingPointFormatStyle<Double>.number.precision(.fractionLength(1))
    if number >= 1_000_000 { return (Double(number) / 1_000_000).formatted(style) + "M" }
    return number >= 1000 ? (Double(number) / 1000).formatted(style) + "K" : number.formatted()
}

struct Sparkline: View {
    let values: [Int?]
    let tone: Color
    var body: some View {
        Canvas { context, size in
            let peak = CGFloat(max(1, values.compactMap { $0 }.max() ?? 0))
            var segment = Path()
            var first: CGPoint?
            var last: CGPoint?
            func drawSegment() {
                guard let a = first, let b = last else { return }
                context.stroke(segment, with: .color(tone), lineWidth: 1.5)
                context.fill(
                    Path(ellipseIn: CGRect(x: b.x - 2.5, y: b.y - 2.5, width: 5, height: 5)), with: .color(tone))
                segment.addLine(to: CGPoint(x: b.x, y: size.height))
                segment.addLine(to: CGPoint(x: a.x, y: size.height))
                context.fill(segment, with: .color(tone.opacity(0.10)))
                segment = Path()
                first = nil
                last = nil
            }
            for (i, value) in values.enumerated() {
                guard let value else {
                    drawSegment()
                    continue
                }
                let pt = CGPoint(x: size.width * CGFloat(i) / 6, y: size.height * (1 - CGFloat(value) / peak))
                if first == nil {
                    first = pt
                    segment.move(to: pt)
                } else {
                    segment.addLine(to: pt)
                }
                last = pt
            }
            drawSegment()
        }.accessibilityLabel("七天用量").accessibilityValue(values.map(tokenText).joined(separator: "，"))
    }
}

struct WeekBars: View {
    let values: [Int?]?
    var summary = false
    var detail = false

    private func label(_ tokens: Int?) -> String {
        guard let tokens else { return "—" }
        return (Double(tokens) / 1000).formatted(.number.precision(.fractionLength(0...3)))
    }

    private func axis(_ value: Double) -> String {
        value >= 1000 ? label(Int(clamping: UInt64(value))) + "K" : String(Int(value))
    }
    var body: some View {
        if let values {
            let peak = Double(values.compactMap { $0 }.max() ?? 0)
            let interval: Double = peak > 10000 ? 20000 : (peak > 1000 ? 2000 : 200)
            let cap = max(1, summary ? peak : ceil(peak / interval) * interval)
            HStack(alignment: .top, spacing: 12) {
                if !summary {
                    VStack {
                        Text(axis(cap))
                        Spacer()
                        Text(axis(cap / 2))
                        Spacer()
                        Text("0")
                    }.padding(.top, detail ? 16 : 0).padding(.bottom, 28)
                }
                ZStack {
                    if !summary {
                        VStack {
                            Divider()
                            Spacer()
                            Divider()
                            Spacer()
                            Divider()
                        }.padding(.top, detail ? 24 : 0).padding(.bottom, 30)
                    }
                    HStack(spacing: 0) {
                        ForEach(values.indices, id: \.self) { i in
                            let date = Calendar.current.date(byAdding: .day, value: i - 6, to: Date()) ?? Date()
                            VStack(spacing: 8) {
                                GeometryReader { g in
                                    let height =
                                        max(0, g.size.height - (summary || detail ? 24 : 0)) * CGFloat(values[i] ?? 0)
                                        / CGFloat(cap)
                                    VStack(spacing: 6) {
                                        if summary || detail {
                                            Text(label(values[i])).lineLimit(1).minimumScaleFactor(0.7).bold().foregroundStyle(
                                                i == 6 ? DockInk.blue : DockInk.muted)
                                        }
                                        UnevenRoundedRectangle(topLeadingRadius: 5, bottomLeadingRadius: summary ? 5 : 0,
                                                                   bottomTrailingRadius: summary ? 5 : 0, topTrailingRadius: 5)
                                            .fill(i == 6 ? DockInk.fill : DockInk.blue.opacity(0.24))
                                            .frame(width: min(summary ? 51 : (detail ? 43 : 32), g.size.width * 0.52), height: height)
                                    }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                                }
                                Text(
                                    i == 6
                                        ? "今天" : date.formatted(.dateTime.locale(Locale(identifier: "zh_CN")).weekday())
                                ).frame(height: 22)
                            }.help(values[i].map { "\($0.formatted()) Tokens" } ?? "未返回")
                        }
                    }
                }
            }.font(.system(size: 12)).foregroundStyle(DockInk.muted)
        } else {
            Text("暂未返回用量数据").foregroundStyle(DockInk.muted).frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

struct UsagePage: View {
    @ObservedObject var workspace: Workspace
    @State private var period = 0
    @State private var scope = 0
    @State private var wide = false
    private var rows: [Instance] {
        return (workspace.active.filter { $0.hasLogin || $0.accountId != nil } + workspace.pool)
            .filter { SharedCore.usageVisible(scope, bound: $0.isAccount != true) }
    }

    var body: some View {
        let accounts = rows
        let weeks = accounts.map { SharedCore.week(workspace.quotaInfo($0)?.daily) }
        let report = SharedCore.usageReport(weeks, fullWeek: period == 1)
        VStack(alignment: .leading, spacing: 20) {
            HStack {
                Text("用量统计").font(.system(size: 26, weight: .bold)).frame(height: 35)
                    #if LAYOUT_TEST
                        .background(LayoutProbe(name: "usage-title"))
                    #endif
                Spacer()
                Button("刷新额度", systemImage: "arrow.clockwise") { workspace.enqueue(accounts.filter(\.hasLogin)) }
                    .disabled(workspace.state?.cli == nil || workspace.busy || !accounts.contains(where: \.hasLogin))
                    .buttonStyle(DockButton(width: 116))
            }
            HStack {
                DockTabs(names: ["今天", "近 7 天"], index: $period)
                Spacer()
                DockMenuField(title: SharedCore.workbenchLabel(4, scope), width: 164) {
                    Picker("统计范围", selection: $scope) {
                        ForEach(0..<3, id: \.self) { i in Text(SharedCore.workbenchLabel(4, i)).tag(i) }
                    }.pickerStyle(.inline)
                }
            }.background(alignment: .bottom) { DockInk.line.frame(height: 1) }
            overview(report)
            ScrollView {
                VStack(spacing: 0) {
                    HStack(spacing: 14) {
                        Text("账号").frame(maxWidth: .infinity, alignment: .leading)
                        Text("当前实例").frame(width: wide ? 186 : 108, alignment: .leading)
                        Text("近 7 天趋势").frame(width: wide ? 206 : 98, alignment: .leading)
                        Text(period == 0 ? "今日用量 ↓" : "近 7 天用量 ↓").frame(width: wide ? 152 : 100, alignment: .leading)
                        if wide { Text("占比").frame(width: 123, alignment: .leading) }
                    }.lineLimit(1).font(.system(size: 12, weight: .semibold)).foregroundStyle(DockInk.muted)
                        .padding(.horizontal, 20).frame(height: 42).background(DockInk.rail)
                    if report.rows.isEmpty { Text("当前范围内没有账号").foregroundStyle(DockInk.muted).frame(height: 60) }
                    ForEach(report.rows, id: \.index) { entry in
                        DockInk.line.frame(height: 1).padding(.horizontal, 18)
                        row(accounts[entry.index], trend: weeks[entry.index], amount: entry.amount, total: report.total)
                    }
                }.clipShape(RoundedRectangle(cornerRadius: 12)).dockPanel()
            }
            HStack {
                Text("用量归属账号。切换实例不会转移历史用量，未返回的数据不计入合计。")
                    .font(.system(size: 12)).foregroundStyle(DockInk.muted)
                Spacer(minLength: 6)
                Button("账号库  ›") { workspace.selection = "library" }
                    .buttonStyle(.plain).font(.system(size: 13, weight: .semibold)).foregroundStyle(DockInk.blue)
            }.padding(.bottom, 8)
        }.pageInset()
            .onGeometryChange(for: Bool.self) {
                $0.size.width >= 858
            } action: {
                wide = $0
            }
    }

    private func overview(_ report: SharedCore.UsageReport) -> some View {
        let returned = report.rows.compactMap(\.amount).count
        return HStack(spacing: 25) {
            VStack(alignment: .leading, spacing: 9) {
                Text("已返回合计").fontWeight(.semibold).foregroundStyle(DockInk.muted)
                Text(tokenText(report.total)).font(.system(size: 34, weight: .bold)).lineLimit(1)
                Text("Tokens").foregroundStyle(DockInk.muted)
                Spacer()
                Text("\(returned) 个账号有数据  ·  \(report.rows.count-returned) 个未返回").font(.callout).foregroundStyle(
                    DockInk.muted)
            }.frame(width: wide ? 213 : 155, alignment: .leading)
            Divider()
            VStack(spacing: 8) {
                HStack {
                    Text("近 7 天用量").bold()
                    Spacer()
                    Text("单位  K Tokens").font(.callout).foregroundStyle(DockInk.muted)
                }
                WeekBars(values: report.trend, summary: true)
            }
        }.padding(22).frame(height: 196).dockPanel()
    }

    private func row(_ item: Instance, trend: [Int?]?, amount: Int?, total: Int?) -> some View {
        let index = workspace.active.firstIndex { $0.id == item.id }
        let spareInks = [DockInk.blue, DockInk.palette[0], DockInk.palette[1], DockInk.muted]
        let position = workspace.pool.firstIndex { $0.id == item.id } ?? 0
        let tint = index.map { DockInk.palette[$0 % 3] } ?? spareInks[position % spareInks.count]
        let email = workspace.quotaInfo(item)?.email ?? workspace.related(item)?.email ?? item.email ?? item.name
        return HStack(spacing: 14) {
            Text(email).lineLimit(1).truncationMode(.middle).frame(maxWidth: .infinity, alignment: .leading).help(email)
            HStack(spacing: 7) {
                if let index { UnitNumber(number: index + 1, size: 20) }
                Text(index == nil ? (item.hasLogin ? "备用" : "待授权") : item.name).lineLimit(1)
            }.frame(width: wide ? 186 : 108, alignment: .leading)
            Group {
                if let trend {
                    Sparkline(values: trend, tone: tint).frame(width: wide ? 110 : 82, height: 19)
                } else {
                    Text("—")
                }
            }.frame(width: wide ? 206 : 98, alignment: .leading)
            Text(tokenText(amount)).bold().frame(width: wide ? 152 : 100, alignment: .leading)
            if wide {
                HStack {
                    if let share = SharedCore.usageShare(amount, total: total ?? 0) {
                        MeterLine(value: share, tone: DockInk.blue, height: 4).frame(width: 58)
                        Spacer()
                        Text(String(format: "%.1f%%", share)).foregroundStyle(DockInk.muted)
                    } else {
                        Text("—")
                    }
                }.frame(width: 123, alignment: .leading)
            }
        }.font(.system(size: 13, weight: .medium)).padding(.horizontal, 20).frame(height: 36.5)
    }
}

struct InstanceUsagePanel: View {
    @ObservedObject var workspace: Workspace
    let item: Instance

    var body: some View {
        let info = workspace.quotaInfo(item)
        let week = SharedCore.week(info?.daily)
        let report = SharedCore.usageReport([week], fullWeek: true)
        InstancePanel(title: "用量统计  ·  " + item.name, width: 762, height: 536) {
            HStack(spacing: 12) {
                Image(systemName: "person.crop.circle").font(.system(size: 19)).foregroundStyle(DockInk.blue)
                Text(info?.email ?? workspace.related(item)?.email ?? "未绑定账号")
                    .font(.system(size: 16, weight: .semibold)).lineLimit(1).truncationMode(.middle)
                Spacer()
                if let plan = info?.plan {
                    Text(plan.lowercased() == "plus" ? "Plus" : plan)
                        .foregroundStyle(DockInk.blue).padding(.horizontal, 9).frame(height: 24)
                        .background(DockInk.tint, in: RoundedRectangle(cornerRadius: 6))
                }
            }.padding(.horizontal, 3).frame(height: 70)
            DockInk.line.frame(height: 1)
            HStack(spacing: 21) {
                amount("今日用量", week?[6])
                DockInk.line.frame(width: 1)
                amount("近 7 天用量", report.total)
                DockInk.line.frame(width: 1)
                amount("日均用量", SharedCore.dailyAverage(week)).help("按已返回数据的天数计算。")
            }.frame(height: 65).padding(.vertical, 17)
            WeekBars(values: week, detail: true).frame(height: 172)
            HStack(spacing: 10) {
                Image(systemName: "info.circle")
                Text("仅统计当前绑定账号的用量。切换账号后，历史用量仍归原账号。")
            }.frame(height: 57).foregroundStyle(DockInk.muted)
        }
    }

    private func amount(_ title: String, _ value: Int?) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title)
            HStack(alignment: .lastTextBaseline, spacing: 10) {
                Text(tokenText(value)).font(.system(size: 24, weight: .semibold)).foregroundStyle(DockInk.ink)
                Text("Tokens").font(.system(size: 12))
            }.lineLimit(1).minimumScaleFactor(0.72)
        }.foregroundStyle(DockInk.muted).frame(maxWidth: .infinity, alignment: .leading)
    }
}
