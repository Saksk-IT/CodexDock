import SwiftUI

// A manual "没降智" is different from an account that has never been rated.
// Keep the timestamp separate from quota refreshes and the optional reply archive.
enum QualityMark {
    static func key(_ id: String) -> String { "quality.mark." + id }

    // A missing previous state means the user pressed a rating button explicitly.
    static func record(_ account: Instance, previous: Bool? = nil, now: Date = Date(), preferences: UserDefaults = .standard) {
        guard account.isAccount == true,
              SharedCore.recordMark(previous: previous, flagged: account.options.flagged) else { return }
        preferences.set(["flagged": account.options.flagged, "date": now], forKey: key(account.id))
    }

    static func date(_ account: Instance, preferences: UserDefaults = .standard) -> Date? {
        guard let mark = preferences.dictionary(forKey: key(account.id)),
              mark["flagged"] as? Bool == account.options.flagged else { return nil }
        return mark["date"] as? Date
    }

    static func label(_ date: Date, now: Date = Date()) -> String {
        let format = DateFormatter()
        format.locale = Locale(identifier: "zh_CN")
        format.dateFormat = Calendar.current.isDate(date, inSameDayAs: now) ? "'今天' HH:mm" : "yyyy-MM-dd HH:mm"
        return format.string(from: date)
    }

    static func resolve(_ event: Activity, in library: [Instance]) -> Instance? {
        if let id = event.accountID { return library.first { $0.id == id } }
        // Earlier archives contain a display label only. Never guess from the
        // instance's current binding, or choose between ambiguous aliases.
        let matches = library.filter { item in
            item.name.caseInsensitiveCompare(event.name) == .orderedSame ||
                item.email?.caseInsensitiveCompare(event.name) == .orderedSame
        }
        return matches.count == 1 ? matches.first : nil
    }
}

struct QualityControls: View {
    @ObservedObject var workspace: Workspace
    let event: Activity
    @State private var confirm: Bool?
    @State private var failure: String?

    private func mark(_ item: Instance, _ flagged: Bool) {
        workspace.change([item], action: flagged ? "flag" : "unflag") { failure = $0 }
    }

    var body: some View {
        if let item = QualityMark.resolve(event, in: workspace.library) {
            let date = QualityMark.date(item)
            let status = item.options.flagged ? "降智" : (date == nil ? "未标记" : "没降智")
            HStack(spacing: 8) {
                Menu {
                    Button("降智") { if event.accountID == nil { confirm = true } else { mark(item, true) } }
                    Button("没降智") { if event.accountID == nil { confirm = false } else { mark(item, false) } }
                } label: {
                    Label(status, systemImage: item.options.flagged ? "flag.fill" : (date == nil ? "flag" : "checkmark.circle.fill"))
                        .foregroundStyle(item.options.flagged ? Color.orange : (date == nil ? Color.secondary : .green))
                }
                .fixedSize().disabled(workspace.busy || item.options.archived)
                .help(item.options.archived ? "请先恢复已归档的账号" : "标记「\(item.name)」的测智结果")
                if let date {
                    TimelineView(.periodic(from: .now, by: 60)) { tick in
                        Text(QualityMark.label(date, now: tick.date)).font(.callout).monospacedDigit().foregroundStyle(.secondary)
                            .fixedSize()
                    }
                        .help("最近标记于 " + date.formatted(date: .long, time: .standard))
                } else if item.options.flagged { Text("时间未知").font(.caption).foregroundStyle(.secondary) }
            }
            .confirmationDialog("旧记录没有账号编号，确认标记「\(item.email ?? item.name)」？", isPresented: Binding(
                get: { confirm != nil }, set: { if !$0 { confirm = nil } }
            ), titleVisibility: .visible, presenting: confirm) { flagged in
                Button(flagged ? "标为降智" : "标为没降智") { mark(item, flagged) }
                Button("取消", role: .cancel) {}
            }
            .alert("标记失败", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("好") {}
            } message: { Text(failure ?? "") }
        } else {
            Text("无法确认原账号").font(.caption).foregroundStyle(.secondary)
        }
    }
}
