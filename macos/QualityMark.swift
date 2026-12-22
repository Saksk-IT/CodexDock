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
    var comparison = false
    private enum Mark: String, CaseIterable {
        case unrated = "未标记", normal = "没降智", flagged = "降智"
    }
    private struct Confirmation {
        let id: String
        let mark: Mark
    }
    @State private var confirm: Confirmation?
    @State private var failure: String?

    private func mark(_ item: Instance, _ value: Mark) {
        guard !workspace.busy, !item.options.archived,
              QualityMark.resolve(event, in: workspace.library)?.id == item.id else { return }
        workspace.change([item], action: value == .flagged ? "flag" : "unflag") { error in
            if let error { failure = error; return }
            if value == .unrated,
               let current = workspace.library.first(where: { $0.id == item.id }), !current.options.flagged {
                UserDefaults.standard.removeObject(forKey: QualityMark.key(item.id))
            }
            workspace.objectWillChange.send()
        }
    }

    private func select(_ item: Instance, _ value: Mark) {
        if event.accountID == nil { confirm = Confirmation(id: item.id, mark: value) } else { mark(item, value) }
    }

    var body: some View {
        if let item = QualityMark.resolve(event, in: workspace.library) {
            let date = QualityMark.date(item)
            let status: Mark = item.options.flagged ? .flagged : (date == nil ? .unrated : .normal)
            Group {
                if comparison {
                    VStack(alignment: .leading, spacing: 5) {
                        HStack(spacing: 6) {
                            Text("账号标记").font(.system(size: 13, weight: .medium))
                            Spacer(minLength: 0)
                            HStack(spacing: 0) {
                                ForEach(Mark.allCases, id: \.self) { value in
                                    Button {
                                        if value != status { select(item, value) }
                                    } label: {
                                        Text(value.rawValue)
                                            .font(.system(size: 12, weight: status == value ? .semibold : .regular))
                                            .foregroundStyle(status == value ? DockInk.blue : DockInk.muted)
                                            .frame(maxWidth: .infinity).frame(height: 26)
                                            .background(status == value ? DockInk.panel : .clear, in: RoundedRectangle(cornerRadius: 6))
                                            .contentShape(Rectangle())
                                    }.buttonStyle(.plain).accessibilityAddTraits(status == value ? .isSelected : [])
                                }
                            }.padding(3).frame(maxWidth: 254).background(DockInk.line, in: RoundedRectangle(cornerRadius: 8))
                        }
                        Text(date.map { "上次标记  " + QualityMark.label($0) } ?? (item.options.flagged ? "上次标记时间未知" : "尚无标记记录"))
                            .font(.system(size: 12)).foregroundStyle(DockInk.muted)
                    }
                } else {
                    HStack(spacing: 8) {
                        Menu {
                            Button("降智") { select(item, .flagged) }
                            Button("没降智") { select(item, .normal) }
                        } label: {
                            Label(status.rawValue, systemImage: item.options.flagged ? "flag.fill" : (date == nil ? "flag" : "checkmark.circle.fill"))
                                .foregroundStyle(item.options.flagged ? Color.orange : (date == nil ? Color.secondary : .green))
                        }.fixedSize()
                        if let date {
                            TimelineView(.periodic(from: .now, by: 60)) { tick in
                                Text(QualityMark.label(date, now: tick.date)).font(.callout).monospacedDigit().foregroundStyle(.secondary)
                                    .fixedSize()
                            }.help("最近标记于 " + date.formatted(date: .long, time: .standard))
                        } else if item.options.flagged { Text("时间未知").font(.caption).foregroundStyle(.secondary) }
                    }
                }
            }
            .disabled(workspace.busy || item.options.archived)
            .help(item.options.archived ? "请先恢复已归档的账号" : "标记「\(item.name)」的测智结果")
            .confirmationDialog("旧记录没有账号编号，确认标记「\(item.email ?? item.name)」？", isPresented: Binding(
                get: { confirm != nil }, set: { if !$0 { confirm = nil } }
            ), titleVisibility: .visible, presenting: confirm) { request in
                Button(request.mark == .unrated ? "清除标记" : "标为" + request.mark.rawValue) {
                    guard request.id == item.id else { failure = "账号已变更，请重新核对。"; return }
                    mark(item, request.mark)
                }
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
