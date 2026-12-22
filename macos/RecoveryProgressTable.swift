import SwiftUI

extension RecoveryMode {
    var badgeTitle: String {
        switch self {
        case .multi: return "多会话"
        case .single: return "单会话"
        case .notify: return "仅提醒"
        case .off: return "已关闭"
        }
    }
}

struct RecoveryBadge: View {
    let title: String
    let active: Bool
    let secondary: Bool
    init(_ title: String, active: Bool, secondary: Bool = false) {
        self.title = title
        self.active = active
        self.secondary = secondary
    }
    var body: some View {
        let reminder = !secondary && title == RecoveryMode.notify.badgeTitle
        Text(title).font(.system(size: 12, weight: .medium))
            .foregroundStyle(active ? DockInk.palette[0] : (reminder ? DockInk.blue : DockInk.muted))
            .padding(.horizontal, 8).frame(height: 22)
            .background(active ? DockInk.green.opacity(0.1) : (reminder ? DockInk.tint : DockInk.rail), in: RoundedRectangle(cornerRadius: 5))
            .fixedSize()
    }
}

struct RecoveryProgressTable: View {
    @ObservedObject var workspace: Workspace
    let item: Instance
    let batch: RecoveryBatch
    let scoped: Bool
    let serial: Bool
    @State private var reading: RecoveryTarget?
    @State private var width: CGFloat = 0

    private var margin: CGFloat { scoped ? 20 : 22 }
    private var rowHeight: CGFloat { scoped ? 59 : 44 }
    private var columns: [CGFloat] {
        let w = max(760, width) - margin * 2
        let ratios: [CGFloat] = scoped ? [0.196, 0.264, 0.15, 0.275, 0.115] : [0.215, 0.275, 0.146, 0.266, 0.098]
        return ratios.map { w * $0 }
    }

    var body: some View {
        Group {
            if width < 760 {
                ScrollView(.horizontal) { table }
            } else { table }
        }
        .frame(minWidth: 0, maxWidth: .infinity)
        .frame(height: 44 + CGFloat(batch.entries.count) * rowHeight + (width < 760 ? 14 : 0))
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .sheet(item: $reading) { target in TranscriptView(item: item, session: target.session) }
        #if LAYOUT_TEST
        .background(LayoutProbe(name: scoped ? "batch-scoped" : "batch-global-" + item.id))
        #endif
    }

    private var table: some View {
        let cols = columns
        let failed = workspace.dispatchFailed(batch)
        return VStack(spacing: 0) {
            HStack(spacing: 0) {
                ForEach(Array(["项目", "原会话", "当前状态", "原因与下一步", "操作"].enumerated()), id: \.offset) { index, title in
                    Text(title).frame(width: cols[index], alignment: .leading)
                }
            }.frame(height: 44).padding(.horizontal, margin)
                .font(.system(size: 12, weight: .medium)).foregroundStyle(DockInk.muted)
                .background(scoped ? DockInk.rail.opacity(0.74) : Color.clear)
                .overlay(alignment: .top) { if !scoped { DockInk.line.frame(height: 1).padding(.horizontal, 14) } }
            ForEach(Array(batch.entries.enumerated()), id: \.element.id) { index, entry in
                row(index, entry: entry, cols: cols, failed: failed)
            }
        }.frame(width: max(760, width), alignment: .topLeading).lineLimit(1)
    }

    private func row(_ index: Int, entry: RecoveryBatch.Entry, cols: [CGFloat], failed: Bool) -> some View {
        let target = entry.target
        let same = index > 0 && target.project == batch.entries[index - 1].target.project
        let status = presentation(index, entry, failed)
        let title = target.session.title
        return HStack(spacing: 0) {
            Group {
                if same {
                    Path { path in
                        let end = rowHeight / 2
                        path.move(to: CGPoint(x: 7, y: 0))
                        path.addLine(to: CGPoint(x: 7, y: end - 6))
                        path.addQuadCurve(to: CGPoint(x: 13, y: end), control: CGPoint(x: 7, y: end))
                        path.addLine(to: CGPoint(x: 23, y: end))
                    }
                    .stroke(DockInk.line, style: StrokeStyle(lineWidth: 1.5, lineCap: .round))
                    .frame(width: 25, height: rowHeight)
                    .accessibilityLabel("同一项目")
                } else {
                    HStack(spacing: 10) {
                        Image(systemName: "folder").foregroundStyle(DockInk.muted)
                        Text(URL(fileURLWithPath: target.cwd).lastPathComponent).truncationMode(.middle)
                    }.foregroundStyle(DockInk.text).help(target.cwd)
                }
            }.padding(.trailing, 8).frame(width: cols[0], alignment: .leading)
            HStack(spacing: 0) {
                Text("#\(index + 1)").font(.system(size: 12)).foregroundStyle(DockInk.muted).frame(width: 32, alignment: .leading)
                Text(title).fontWeight(.medium).help(title)
            }.padding(.trailing, 9).frame(width: cols[1], alignment: .leading)
            HStack(spacing: 6) {
                Image(systemName: status.0).frame(width: 14)
                Text(status.1).fontWeight(.medium)
            }.foregroundStyle(status.2).frame(width: cols[2], alignment: .leading)
            Text(status.3).foregroundStyle(status.1 == "待核对" ? DockInk.orange : DockInk.muted)
                .help(entry.detail.isEmpty ? status.3 : entry.detail).padding(.trailing, 6)
                .frame(width: cols[3], alignment: .leading)
            Group {
                if entry.phase == .waiting && entry.progressed != true && item.pid != nil {
                    Button("定位窗口") { workspace.openDesktop(item) }
                } else {
                    Button(status.1 == "待核对" ? "核对原会话" : "查看") { reading = target }
                }
            }.buttonStyle(.plain).foregroundStyle(DockInk.blue).frame(width: cols[4], alignment: .leading)
        }.font(.system(size: 13)).frame(height: rowHeight).padding(.horizontal, margin)
            .overlay(alignment: .top) {
                DockInk.line.frame(height: 1).padding(.leading, same ? margin + cols[0] : (index == 0 && scoped ? 0 : 18))
                    .padding(.trailing, index == 0 && scoped ? 0 : 18)
            }
            #if LAYOUT_TEST
            .background(LayoutProbe(name: (scoped ? "batch-local-row-" : "batch-row-") + entry.id))
            #endif
    }

    private func presentation(_ index: Int, _ entry: RecoveryBatch.Entry, _ failed: Bool) -> (String, String, Color, String) {
        let original = RecoveryDisplay.entry(entry, dispatchFailed: failed)
        let fallback = (original.tone.icon, original.title, original.tone.color, original.detail)
        if entry.progressed == true { return fallback }
        switch entry.phase {
        case .running: return ("arrow.triangle.2.circlepath", "执行中", DockInk.blue, "原会话已接收")
        case .waiting:
            return ("exclamationmark.circle", "等待交互", DockInk.orange, scoped ? "在原窗口完成审批或输入" : "回原窗口确认审批或输入")
        case .done: return ("checkmark.circle", "本轮完成", DockInk.green, "请核对任务结果")
        case .uncertain: return ("exclamationmark.circle", "待核对", DockInk.orange, "未收到回执，不自动重发")
        case .queued where original.tone == .neutral:
            var message = workspace.pausedDispatch.contains(batch.id) ? "已暂停派发" : original.detail
            if serial, let previous = batch.entries[..<index].lastIndex(where: {
                $0.target.project == entry.target.project && $0.progressed != true &&
                [.running, .accepted, .checking, .sent, .waiting].contains($0.phase)
            }) { message = "同目录，等待 #\(previous + 1) 完成" }
            return ("clock", "排队中", DockInk.muted, message)
        default: return fallback
        }
    }
}
