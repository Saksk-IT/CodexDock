import SwiftUI

// Keep standard keyboard, focus, destructive and disabled behaviour in macOS.
extension View {
    func dockControls() -> some View {
        controlSize(.regular).buttonBorderShape(.roundedRectangle(radius: 6))
    }
}

struct MoreActions<Content: View>: View {
    let title: String
    @ViewBuilder let content: () -> Content

    var body: some View {
        Menu(content: content) {
            Text("•••").fontWeight(.medium)
        }
        .menuIndicator(.hidden).fixedSize().help(title).accessibilityLabel(title)
    }
}

// Show exact counts next to a common baseline. The bar is decorative, so
// every category is also available without colour and to VoiceOver.
struct Distribution: View {
    struct Part {
        let name: String
        let count: Int
        let color: Color
        init(_ name: String, _ count: Int, _ color: Color) {
            self.name = name
            self.count = count
            self.color = color
        }
    }

    let parts: [Part]

    var body: some View {
        let total = parts.reduce(0) { $0 + $1.count }
        if total > 0 {
            VStack(alignment: .leading, spacing: 7) {
                GeometryReader { rect in
                    HStack(spacing: 0) {
                        ForEach(parts.indices, id: \.self) { i in
                            let part = parts[i]
                            part.color.frame(width: rect.size.width * CGFloat(part.count) / CGFloat(total))
                        }
                    }
                }.frame(height: 6).clipShape(Capsule()).accessibilityHidden(true)
                HStack(spacing: 14) {
                    ForEach(parts.indices, id: \.self) { i in
                        let part = parts[i]
                        if part.count > 0 {
                            HStack(spacing: 5) {
                                Circle().fill(part.color).frame(width: 7, height: 7).accessibilityHidden(true)
                                Text("\(part.name) \(part.count)").monospacedDigit()
                            }
                        }
                    }
                }.font(.callout)
            }.accessibilityElement(children: .combine)
        }
    }
}

struct OverviewMetric: View {
    let title: String
    let icon: String
    let value: Int
    let total: Int
    let color: Color

    var body: some View {
        HStack(spacing: 10) {
            ZStack {
                Circle().stroke(color.opacity(0.16), lineWidth: 3)
                Circle().trim(from: 0, to: CGFloat(value) / CGFloat(max(total, 1)))
                    .stroke(color, style: StrokeStyle(lineWidth: 3, lineCap: .round)).rotationEffect(.degrees(-90))
                Image(systemName: icon).font(.system(size: 13, weight: .medium)).foregroundStyle(color)
            }.frame(width: 34, height: 34).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.callout).foregroundStyle(.secondary).lineLimit(1)
                Text("\(value)").font(.title2.weight(.semibold)).monospacedDigit()
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .ignore).accessibilityLabel("\(title) \(value) / \(total)")
    }
}

struct BatchProgress: View {
    let batch: RecoveryBatch
    var body: some View {
        let entries = batch.entries
        Distribution(parts: [
            .init("完成", batch.completed, .green),
            .init("处理中", entries.filter { $0.phase.active && $0.phase != .waiting }.count, .accentColor),
            .init("等待交互", entries.filter { $0.phase == .waiting }.count, .purple),
            .init("失败或中断", entries.filter { $0.phase == .failed || $0.phase == .interrupted }.count, .red),
            .init("待核对", entries.filter { $0.phase == .uncertain }.count, .orange),
            .init("排队", entries.filter { $0.phase == .queued }.count, .secondary.opacity(0.4)),
            .init("取消", entries.filter { $0.phase == .cancelled }.count, .secondary)
        ]).help(batch.summary)
    }
}
