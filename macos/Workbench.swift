import SwiftUI

enum DockInk {
    private static func pair(_ light: Int, _ dark: Int) -> Color {
        Color(
            nsColor: NSColor(name: nil) { appearance in
                let rgb = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? dark : light
                return NSColor(
                    srgbRed: CGFloat(rgb >> 16) / 255, green: CGFloat((rgb >> 8) & 255) / 255,
                    blue: CGFloat(rgb & 255) / 255, alpha: 1)
            })
    }
    static let paper = pair(0xfafbfd, 0x101721)
    static let rail = pair(0xf3f6fa, 0x141d2b)
    static let panel = pair(0xffffff, 0x1c2636)
    static let line = pair(0xdde4ef, 0x344155)
    static let ink = pair(0x192337, 0xeff3fb)
    static let text = pair(0x35435d, 0xd2dced)
    static let muted = pair(0x60718c, 0xa6b6cf)
    static let blue = pair(0x2854db, 0x85aaff)
    static let fill = pair(0x2e53d6, 0x3964e2)
    static let tint = pair(0xe7efff, 0x253959)
    static let green = pair(0x079d83, 0x40ccb2)
    static let orange = pair(0xb45609, 0xffac6a)
    static let palette = [pair(0x087f78, 0x40ccb2), pair(0x6952c4, 0xad99ff), pair(0xb56233, 0xffac6a)]
    // This atlas also contains the legacy badges and three muted variants.
    static let landscapes: [NSImage] = {
        guard let url = Bundle.main.url(forResource: "landscapes", withExtension: "png"),
            let source = CGImageSourceCreateWithURL(url as CFURL, nil),
            let atlas = CGImageSourceCreateImageAtIndex(source, 0, nil)
        else { return [] }
        return (0..<3).compactMap { row in
            guard let scene = atlas.cropping(to: CGRect(x: 0, y: row * 231, width: 1026, height: 231)) else {
                return nil
            }
            return NSImage(cgImage: scene, size: NSSize(width: 342, height: 91))
        }
    }()
    static let logo =
        NSImage(named: "logo") ?? NSImage(named: NSImage.applicationIconName)
        ?? NSImage(size: NSSize(width: 32, height: 32))
}

extension Notification.Name { static let replayDockTour = Notification.Name("replayDockTour") }

struct DockLogo: View {
    var size: CGFloat = 30
    var body: some View {
        Image(nsImage: DockInk.logo).resizable().frame(width: size, height: size).accessibilityHidden(true)
    }
}

extension View {
    func dockPanel(_ radius: CGFloat = 12) -> some View {
        background(DockInk.panel, in: RoundedRectangle(cornerRadius: radius))
            .overlay(RoundedRectangle(cornerRadius: radius).strokeBorder(DockInk.line))
    }
    func pageInset() -> some View {
        padding(.horizontal, 32).padding(.top, 13).padding(.bottom, 18)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

// The tutorial consumes all actions, but the controls being explained should
// still look like their enabled counterparts.
private struct DockTourPreviewKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var dockTourPreview: Bool {
        get { self[DockTourPreviewKey.self] }
        set { self[DockTourPreviewKey.self] = newValue }
    }
}

struct DockPlain: ButtonStyle {
    @Environment(\.isEnabled) private var enabled
    @Environment(\.dockTourPreview) private var preview
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.opacity(!enabled && !preview ? 0.52 : (configuration.isPressed ? 0.7 : 1))
    }
}

struct DockButton: ButtonStyle {
    enum Kind { case plain, main, accent }
    var kind: Kind = .plain
    var width: CGFloat?
    @Environment(\.isEnabled) private var enabled
    @Environment(\.dockTourPreview) private var preview
    @State private var hover = false
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(.system(size: 13, weight: .semibold)).lineLimit(1)
            .foregroundStyle(kind == .main ? Color.white : (kind == .accent ? DockInk.blue : DockInk.text))
            .padding(.horizontal, 12).frame(width: width, height: 35)
            .background(
                kind == .main ? DockInk.fill : (kind == .accent || hover ? DockInk.tint : DockInk.panel),
                in: RoundedRectangle(cornerRadius: 8)
            )
            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(kind == .plain ? DockInk.line : Color.clear))
            .contentShape(Rectangle()).opacity(!enabled && !preview ? 0.52 : (configuration.isPressed ? 0.7 : 1))
            .onHover { hover = $0 }
    }
}

struct DockTabs: View {
    let names: [String]
    @Binding var index: Int
    var body: some View {
        HStack(spacing: 28) {
            ForEach(names.indices, id: \.self) { i in
                Button {
                    index = i
                } label: {
                    Text(names[i]).font(.system(size: 14, weight: index == i ? .semibold : .regular))
                        .foregroundStyle(index == i ? DockInk.blue : DockInk.muted)
                        .lineLimit(1).frame(height: 46).contentShape(Rectangle())
                        .overlay(alignment: .bottom) {
                            if index == i { Capsule().fill(DockInk.blue).frame(height: 2.5) }
                        }
                }.buttonStyle(DockPlain()).accessibilityAddTraits(index == i ? .isSelected : [])
            }
        }.fixedSize()
    }
}

struct UnitNumber: View {
    let number: Int
    var size: CGFloat = 22
    var strong = false
    var body: some View {
        let tone = DockInk.palette[(number - 1) % 3]
        let solid = [
            Color(red: 0.03, green: 0.5, blue: 0.47), Color(red: 0.41, green: 0.32, blue: 0.77),
            Color(red: 0.67, green: 0.36, blue: 0.18),
        ]
        Text(String(format: "%02d", number)).font(.system(size: size >= 40 ? 18 : 11, weight: .bold))
            .lineLimit(1).minimumScaleFactor(0.65).foregroundStyle(strong ? Color.white : tone)
            .frame(width: size, height: size)
            .background(
                strong ? solid[(number - 1) % 3] : tone.opacity(0.11), in: RoundedRectangle(cornerRadius: size * 0.25))
    }
}

struct DockRow: View {
    let label: String
    let icon: String
    let expanded: Bool
    var selected = false
    var badge = 0
    var number: Int?
    var running = false
    let action: () -> Void
    @State private var hover = false
    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                if let number {
                    UnitNumber(number: number)
                } else {
                    Image(systemName: icon).font(.system(size: 15)).frame(width: 22)
                        .foregroundStyle(selected ? DockInk.blue : DockInk.muted)
                }
                if expanded {
                    Text(label).font(.system(size: 14, weight: .semibold)).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 0)
                    marker
                }
            }
            .foregroundStyle(selected ? DockInk.blue : DockInk.text)
            .padding(.horizontal, expanded ? 12 : 3).frame(maxWidth: .infinity).frame(height: 36)
            .background(
                selected ? DockInk.tint : (hover ? DockInk.line.opacity(0.6) : Color.clear),
                in: RoundedRectangle(cornerRadius: 8)
            )
            .overlay(alignment: .topTrailing) { if !expanded { marker.scaleEffect(0.83) } }
            .contentShape(Rectangle())
        }.buttonStyle(DockPlain()).help(label).accessibilityLabel(label)
            .accessibilityAddTraits(selected ? .isSelected : []).onHover { hover = $0 }
    }
    @ViewBuilder var marker: some View {
        if number != nil {
            Circle().fill(running ? DockInk.green : DockInk.muted.opacity(0.4)).frame(width: 7, height: 7)
        }
        if badge > 0 {
            Text("\(badge)").font(.system(size: 12, weight: .semibold))
                .foregroundStyle(selected ? Color.white : DockInk.blue)
                .padding(.horizontal, 6).frame(minWidth: 24, minHeight: 20)
                .background(selected ? DockInk.fill : DockInk.blue.opacity(0.16), in: RoundedRectangle(cornerRadius: 7))
        }
    }
}

struct SpotlightAnchors: PreferenceKey {
    static let defaultValue: [Int: Anchor<CGRect>] = [:]
    static func reduce(value: inout [Int: Anchor<CGRect>], nextValue: () -> [Int: Anchor<CGRect>]) {
        value.merge(nextValue()) { _, new in new }
    }
}
extension View {
    func spotlight(_ step: Int?, enabled: Bool = true) -> some View {
        anchorPreference(key: SpotlightAnchors.self, value: .bounds) { anchor in
            if let step, enabled { return [step: anchor] }
            return [:]
        }
    }
}

struct TourOverlay: View {
    let step: Int
    let area: CGRect
    @Binding var collapsed: Bool
    @FocusState private var active: Bool
    let move: (Int) -> Void
    var body: some View {
        GeometryReader { proxy in
            let box = CGRect(origin: .zero, size: proxy.size)
            let focus = area.insetBy(dx: step == 0 ? -14 : -7, dy: step == 0 ? -16 : -7).intersection(box.insetBy(dx: 5, dy: 5))
            let right = focus.maxX + 435 < box.width && [1, 2, 4, 5].contains(step)
            let x = right ? focus.maxX + 228 : focus.midX
            let below = focus.maxY + 236 < box.height
            let y = right ? (step == 2 ? focus.midY - 26 : focus.midY) : (below ? focus.maxY + 124 : focus.minY - 124)
            let cardX = max(214, min(box.width - 214, x))
            let cardY = max(114, min(box.height - 114, y))
            Path { path in
                path.addRect(box)
                path.addRoundedRect(in: focus, cornerSize: CGSize(width: 14, height: 14))
            }.fill(Color(red: 0.07, green: 0.12, blue: 0.22).opacity(0.62), style: FillStyle(eoFill: true))
            Button {
                if step == 5 { collapsed.toggle() } else { move(step + 1) }
            } label: {
                RoundedRectangle(cornerRadius: 14).stroke(Color(red: 0.65, green: 0.75, blue: 1), lineWidth: 2.5)
                    .frame(width: focus.width, height: focus.height).contentShape(Rectangle())
            }.buttonStyle(.plain)
                .accessibilityLabel(step == 5 ? (collapsed ? "展开侧栏" : "收起侧栏") : "查看下一步")
                #if LAYOUT_TEST
                .background(SidebarProbe(key: "tour-focus-\(step)").allowsHitTesting(false))
                #endif
                .position(x: focus.midX, y: focus.midY)
            VStack(alignment: .leading, spacing: 14) {
                HStack {
                    Text("新手教程").foregroundStyle(DockInk.blue).bold()
                    Text("\(step + 1) / 6")
                    if step >= 2 {
                        Text("示例数据").font(.system(size: 11)).padding(.horizontal, 7).padding(.vertical, 3)
                            .background(DockInk.rail, in: RoundedRectangle(cornerRadius: 5))
                    }
                    Spacer()
                    Button("跳过教程") { move(6) }.buttonStyle(.plain).keyboardShortcut(.cancelAction)
                }.font(.system(size: 12)).foregroundStyle(DockInk.muted)
                Text(SharedCore.workbenchLabel(1, collapsed ? 6 : step)).font(.system(size: 20, weight: .bold))
                Text(SharedCore.workbenchLabel(2, collapsed ? 6 : step)).font(.system(size: 13)).lineSpacing(5)
                    .foregroundStyle(DockInk.text).fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
                HStack {
                    ForEach(0..<6) { i in
                        Capsule().fill(i == step ? DockInk.blue : DockInk.line).frame(
                            width: i == step ? 17 : 6, height: 6)
                    }
                    Spacer()
                    if step > 0 { Button("上一步") { move(step - 1) }.buttonStyle(DockButton()) }
                    Button(step == 5 ? "完成" : "下一步") { move(step + 1) }
                        .buttonStyle(DockButton(kind: .main, width: 96)).keyboardShortcut(.defaultAction)
                        .accessibilityIdentifier("tour-next")
                        #if LAYOUT_TEST
                            .background(SidebarProbe(key: "tour-next-\(step)"))
                        #endif
                }
            }.padding(22).frame(width: 404, height: 205).dockPanel(16)
                .overlay {
                    Path { p in
                        if right {
                            let d = max(19, min(186, focus.midY - cardY + 102.5))
                            p.move(to: CGPoint(x: 2, y: d - 10))
                            p.addLine(to: CGPoint(x: -10, y: d))
                            p.addLine(to: CGPoint(x: 2, y: d + 10))
                        } else {
                            let d = max(20, min(384, focus.midX - cardX + 202))
                            p.move(to: CGPoint(x: d - 10, y: below ? 2 : 203))
                            p.addLine(to: CGPoint(x: d, y: below ? -10 : 215))
                            p.addLine(to: CGPoint(x: d + 10, y: below ? 2 : 203))
                        }
                        p.closeSubpath()
                    }.fill(DockInk.panel)
                }.shadow(color: .black.opacity(0.2), radius: 15, y: 6)
                .position(x: cardX, y: cardY)
        }.contentShape(Rectangle()).accessibilityElement(children: .contain)
            .focusable().focusEffectDisabled().focused($active)
            .onAppear { active = true }
            .onKeyPress(.rightArrow) { move(step + 1); return .handled }
            .onKeyPress(.leftArrow) { if step > 0 { move(step - 1) }; return .handled }
            .onKeyPress("[") { if step == 5 { collapsed.toggle() }; return .handled }
    }
}

struct DockCheckStyle: ToggleStyle {
    var partial = false
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            RoundedRectangle(cornerRadius: 4)
                .fill(configuration.isOn || partial ? DockInk.fill : DockInk.panel)
                .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(configuration.isOn || partial ? DockInk.fill : DockInk.muted.opacity(0.38)))
                .overlay {
                    if configuration.isOn || partial {
                        Image(systemName: partial ? "minus" : "checkmark")
                            .font(.system(size: 10, weight: .semibold)).foregroundStyle(.white)
                    }
                }.frame(width: 16, height: 16)
        }.buttonStyle(.plain).accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label } }
            .accessibilityValue(partial ? "部分选中" : configuration.isOn ? "已选中" : "未选中")
    }
}
