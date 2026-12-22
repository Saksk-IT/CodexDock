import SwiftUI

func tokenText(_ number: Int?) -> String {
    guard let number else { return "—" }
    let style = FloatingPointFormatStyle<Double>.number.precision(.fractionLength(0...1))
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
    var body: some View {
        if let values {
            let peak = Double(values.compactMap { $0 }.max() ?? 0)
            let cap = max(1, summary ? peak : ceil(peak / 2000) * 2000)
            HStack(alignment: .top, spacing: 12) {
                if !summary {
                    VStack {
                        Text(tokenText(Int(clamping: UInt64(cap))))
                        Spacer()
                        Text(tokenText(Int(cap / 2)))
                        Spacer()
                        Text("0")
                    }.padding(.bottom, 28)
                }
                ZStack {
                    if !summary {
                        VStack {
                            Divider()
                            Spacer()
                            Divider()
                            Spacer()
                            Divider()
                        }.padding(.bottom, 34)
                    }
                    HStack(spacing: 0) {
                        ForEach(values.indices, id: \.self) { i in
                            let date = Calendar.current.date(byAdding: .day, value: i - 6, to: Date()) ?? Date()
                            VStack(spacing: 8) {
                                GeometryReader { g in
                                    let height =
                                        max(0, g.size.height - (summary ? 23 : 0)) * CGFloat(values[i] ?? 0)
                                        / CGFloat(cap)
                                    VStack(spacing: 6) {
                                        if summary {
                                            Text(tokenText(values[i])).bold().foregroundStyle(
                                                i == 6 ? DockInk.blue : DockInk.muted)
                                        }
                                        UnevenRoundedRectangle(topLeadingRadius: 5, topTrailingRadius: 5)
                                            .fill(i == 6 ? DockInk.fill : DockInk.blue.opacity(0.24))
                                            .frame(width: min(summary ? 51 : 32, g.size.width * 0.52), height: height)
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
    var item: Instance?
    @State private var period = 0
    @State private var scope = 0
    @State private var wide = false
    @Environment(\.dismiss) private var dismiss
    private var rows: [Instance] {
        if let item { return workspace.active.filter { $0.id == item.id } }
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
                if let item { Text(item.name).foregroundStyle(DockInk.muted).lineLimit(1) }
                Spacer()
                Button("刷新额度", systemImage: "arrow.clockwise") { workspace.enqueue(accounts.filter(\.hasLogin)) }
                    .disabled(workspace.state?.cli == nil || workspace.busy || !accounts.contains(where: \.hasLogin))
                    .buttonStyle(DockButton())
                if item != nil {
                    Button("完成") { dismiss() }.buttonStyle(DockButton(kind: .main)).keyboardShortcut(.cancelAction)
                }
            }
            HStack {
                DockTabs(names: ["今天", "近 7 天"], index: $period)
                Spacer()
                if item == nil {
                    Menu {
                        Picker("统计范围", selection: $scope) {
                            ForEach(0..<3, id: \.self) { i in Text(SharedCore.workbenchLabel(4, i)).tag(i) }
                        }.pickerStyle(.inline)
                    } label: {
                        HStack {
                            Text(SharedCore.workbenchLabel(4, scope))
                            Spacer()
                            Image(systemName: "chevron.down")
                        }
                    }
                    .menuStyle(.button).menuIndicator(.hidden).buttonStyle(DockButton(width: 166))
                }
            }.background(alignment: .bottom) { DockInk.line.frame(height: 1) }
            overview(report)
            ScrollView {
                VStack(spacing: 0) {
                    HStack(spacing: 14) {
                        Text("账号").frame(maxWidth: .infinity, alignment: .leading)
                        Text("当前实例").frame(width: wide ? 166 : 108, alignment: .leading)
                        Text("近 7 天趋势").frame(width: wide ? 145 : 98, alignment: .leading)
                        Text(period == 0 ? "今日用量 ↓" : "近 7 天用量 ↓").frame(width: 100, alignment: .leading)
                        if wide { Text("占比").frame(width: 132, alignment: .leading) }
                    }.lineLimit(1).font(.system(size: 12, weight: .semibold)).foregroundStyle(DockInk.muted)
                        .padding(.horizontal, 20).frame(height: 42).background(DockInk.rail)
                    if report.rows.isEmpty { Text("当前范围内没有账号").foregroundStyle(DockInk.muted).frame(height: 60) }
                    ForEach(report.rows, id: \.index) { entry in
                        Divider().padding(.horizontal, 16)
                        row(accounts[entry.index], trend: weeks[entry.index], amount: entry.amount, total: report.total)
                    }
                }.clipShape(RoundedRectangle(cornerRadius: 12)).dockPanel()
            }
            Text("用量归属账号。切换实例不会转移历史用量，未返回的数据不计入合计。").font(.callout).foregroundStyle(DockInk.muted)
        }.pageInset()
            .onGeometryChange(for: Bool.self) {
                $0.size.width >= 858
            } action: {
                wide = $0
            }
            .onAppear { if item != nil { period = 1 } }
    }

    private func overview(_ report: SharedCore.UsageReport) -> some View {
        let returned = report.rows.compactMap(\.amount).count
        return HStack(spacing: 25) {
            VStack(alignment: .leading, spacing: 9) {
                Text("已返回合计").foregroundStyle(DockInk.muted)
                Text(tokenText(report.total)).font(.system(size: 34, weight: .bold)).lineLimit(1)
                Text("Tokens")
                Spacer()
                Text("\(returned) 个有数据  ·  \(report.rows.count-returned) 个未返回").font(.callout).foregroundStyle(
                    DockInk.muted)
            }.frame(width: wide ? 210 : 155, alignment: .leading)
            Divider()
            VStack(spacing: 8) {
                HStack {
                    Text("近 7 天用量").bold()
                    Spacer()
                    Text("单位  Tokens").font(.callout).foregroundStyle(DockInk.muted)
                }
                WeekBars(values: report.trend, summary: true)
            }
        }.padding(22).frame(height: 196).dockPanel()
    }

    private func row(_ item: Instance, trend: [Int?]?, amount: Int?, total: Int?) -> some View {
        let index = workspace.active.firstIndex { $0.id == item.id }
        let tint = index.map { DockInk.palette[$0 % 3] } ?? DockInk.blue
        let email = workspace.quotaInfo(item)?.email ?? workspace.related(item)?.email ?? item.email ?? item.name
        return HStack(spacing: 14) {
            Text(email).lineLimit(1).truncationMode(.middle).frame(maxWidth: .infinity, alignment: .leading).help(email)
            HStack(spacing: 7) {
                if let index { UnitNumber(number: index + 1, size: 20) }
                Text(index == nil ? (item.hasLogin ? "备用" : "待授权") : item.name).lineLimit(1)
            }.frame(width: wide ? 166 : 108, alignment: .leading)
            Group {
                if let trend {
                    Sparkline(values: trend, tone: tint).frame(width: wide ? 110 : 82, height: 19)
                } else {
                    Text("—")
                }
            }.frame(width: wide ? 145 : 98, alignment: .leading)
            Text(tokenText(amount)).bold().frame(width: 100, alignment: .leading)
            if wide {
                HStack {
                    if let share = SharedCore.usageShare(amount, total: total ?? 0) {
                        MeterLine(value: share, tone: DockInk.blue).frame(width: 62, height: 4)
                        Spacer()
                        Text(String(format: "%.1f%%", share)).foregroundStyle(DockInk.muted)
                    } else {
                        Text("—")
                    }
                }.frame(width: 132, alignment: .leading)
            }
        }.font(.system(size: 13)).padding(.horizontal, 20).frame(height: 39)
    }
}
