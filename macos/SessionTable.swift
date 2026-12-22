import SwiftUI

// Both routes share the same column model. Only the global route needs an
// instance column and row selection. The instance route keeps its own actions.
struct SessionTable<Actions: View>: View {
    let entries: [IndexedSession]
    var local = false
    var hidden = false
    @Binding var newest: Bool
    @Binding var marked: Set<String>
    var loading = false
    @ViewBuilder let actions: (IndexedSession) -> Actions

    private var rowHeight: CGFloat { local ? 67 : 61 }
    private var margin: CGFloat { local ? 23 : 18 }
    private var selectable: [IndexedSession] {
        let eligible = entries.filter { !$0.session.isActive }
        let owner = eligible.first(where: { marked.contains($0.id) })?.instance.id ?? eligible.first?.instance.id
        return eligible.filter { $0.instance.id == owner }
    }

    var body: some View {
        let choices = selectable
        let owner = marked.isEmpty ? nil : choices.first?.instance.id
        let limit = min(SharedCore.manualLimit, choices.count)
        let minimum: CGFloat = local ? 650 : 765
        // Read the proposed width directly. A fixed table based on the previous
        // frame would keep the expanded width when the sidebar reappears.
        return GeometryReader { geometry in
            let width = geometry.size.width
            let tableWidth = max(minimum, width)
            if width < minimum {
                ScrollView(.horizontal) { table(tableWidth, choices, owner, limit) }
            } else {
                table(tableWidth, choices, owner, limit)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: 45 + rowHeight * CGFloat(entries.count))
        .clipShape(RoundedRectangle(cornerRadius: 12)).dockPanel()
        #if LAYOUT_TEST
        .background(LayoutProbe(name: local ? "recent-table" : "sessions-table"))
        #endif
    }

    private func table(_ content: CGFloat, _ choices: [IndexedSession], _ owner: String?, _ limit: Int) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                if !local {
                    Toggle("选择同一实例的会话", isOn: Binding(
                        get: { limit > 0 && marked.count == entries.count },
                        set: { _ in marked = marked.isEmpty ? Set(choices.prefix(limit).map(\.id)) : [] }
                    )).labelsHidden().toggleStyle(DockCheckStyle(partial: !marked.isEmpty && marked.count < entries.count))
                        .disabled(hidden || loading || choices.isEmpty)
                        .frame(width: 36, alignment: .leading)
                        .help("选择同一实例的前 \(SharedCore.manualLimit) 条非活动会话")
                }
                Text("会话标题").frame(maxWidth: .infinity, alignment: .leading)
                Text("项目").frame(width: content * 0.21, alignment: .leading)
                if !local { Text("所属实例").frame(width: content * 0.166, alignment: .leading) }
                Text("状态").frame(width: content * (local ? 0.154 : 0.127), alignment: .leading)
                Button(newest ? "最近更新  ↓" : "最近更新  ↑") { newest.toggle() }.buttonStyle(.plain)
                    .frame(width: content * (local ? 0.183 : 0.107), alignment: .leading)
                Text("操作").frame(width: local ? 75 : 48, alignment: .leading)
            }.font(.system(size: 12, weight: .medium)).foregroundStyle(DockInk.muted)
                .padding(.horizontal, margin).frame(height: 44).background(DockInk.rail)
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(entries) { entry in
                        row(entry, content: content, owner: owner)
                    }
                }
            }
        }.lineLimit(1).frame(width: content)
    }

    private func row(_ entry: IndexedSession, content: CGFloat, owner: String?) -> some View {
        let session = entry.session
        let selected = marked.contains(entry.id)
        return HStack(spacing: 0) {
            if !local {
                Toggle(hidden ? "选择会话" : session.title, isOn: Binding(get: { marked.contains(entry.id) }, set: { on in
                    if on { marked.insert(entry.id) } else { marked.remove(entry.id) }
                })).labelsHidden().toggleStyle(DockCheckStyle())
                    .disabled(hidden || loading || session.isActive ||
                        (!selected && (marked.count >= SharedCore.manualLimit || (owner != nil && entry.instance.id != owner))))
                    .frame(width: 36, alignment: .leading)
                    .help(session.isActive ? "请在原窗口查看活动会话" : "每次仅恢复一个实例的会话")

            }
            HStack(spacing: 11) {
                Image(systemName: "text.bubble").foregroundStyle(DockInk.muted)
                Text(hidden ? "标题已隐藏" : session.title).fontWeight(.semibold)
                    .help(hidden ? "标题已隐藏" : session.title)
            }.padding(.trailing, 10).frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 9) {
                Image(systemName: "folder").foregroundStyle(DockInk.muted)
                Text(hidden ? "已隐藏" : session.cwd.map { URL(fileURLWithPath: $0).lastPathComponent } ?? "—")
                    .truncationMode(.middle).help(hidden ? "项目已隐藏" : session.cwd ?? "")
            }.padding(.trailing, 8).foregroundStyle(DockInk.text).frame(width: content * 0.21, alignment: .leading)
            if !local {
                HStack(spacing: 7) {
                    UnitNumber(number: entry.number)
                    Text(entry.instance.name).truncationMode(.middle).help(entry.instance.name)
                }.foregroundStyle(DockInk.text).padding(.trailing, 8).frame(width: content * 0.166, alignment: .leading)
            }
            HStack(spacing: 7) {
                Circle().frame(width: 7, height: 7)
                Text(entry.display.label).fontWeight(.medium)
            }.foregroundStyle(entry.display.color).frame(width: content * (local ? 0.154 : 0.127), alignment: .leading)
            Text(entry.time).foregroundStyle(DockInk.muted)
                .help("读取于 " + entry.readAt.formatted(date: .abbreviated, time: .standard))
                .frame(width: content * (local ? 0.183 : 0.107), alignment: .leading)
            actions(entry).frame(width: local ? 75 : 48, alignment: .leading)
        }.font(.system(size: 13)).frame(height: rowHeight)
            #if LAYOUT_TEST
            .background { if selected { LayoutProbe(name: "session-selected-" + session.id) } }
            #endif
            .overlay(alignment: .top) { DockInk.line.frame(height: 1) }
            .padding(.horizontal, margin).background(selected ? DockInk.tint.opacity(0.6) : .clear)
            #if LAYOUT_TEST
            .background(LayoutProbe(name: (local ? "recent-row-" : "sessions-row-") + session.id))
            #endif
    }
}

extension IndexedSession {
    var display: (label: String, color: Color) {
        if session.isWaiting { return ("等待交互", DockInk.orange) }
        if session.isActive { return ("执行中", DockInk.blue) }
        if delivery == .uncertain { return ("待核对", DockInk.orange) }
        if delivery == .queued { return ("排队中", DockInk.muted) }
        if delivery == .done { return ("本轮完成", DockInk.palette[0]) }
        if session.matchesStatus(6) { return ("已完成", DockInk.palette[0]) }
        if session.matchesStatus(3) { return ("异常", DockInk.orange) }
        return (session.stateLabel, DockInk.muted)
    }

    var time: String {
        guard let value = session.updated else { return "—" }
        let date = Date(timeIntervalSince1970: value)
        let time = date.formatted(.dateTime.hour(.twoDigits(amPM: .omitted)).minute(.twoDigits))
        if Calendar.current.isDateInToday(date) { return time }
        if Calendar.current.isDateInYesterday(date) { return "昨天 " + time }
        return date.formatted(.dateTime.month(.twoDigits).day(.twoDigits)) + " " + time
    }
}
