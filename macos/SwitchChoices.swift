import Foundation

struct SwitchRule {
    var short = SharedCore.short
    var week = SharedCore.week
}

// Platform availability is separate from the common recommendation:
// a flagged or stale account can be explicitly chosen, never preselected.
struct SwitchChoice: Identifiable {
    enum Fit: Int { case ready, verify, manual, flagged, spent, unavailable }
    let item: Instance
    let info: Account?
    let fit: Fit
    let reason: String
    var id: String { item.id }
    var selectable: Bool { fit != .spent && fit != .unavailable }

    init(_ item: Instance, info: Account?, busy: Bool, issue: Bool, rule: SwitchRule, now: Double) {
        self.item = item
        self.info = item.binding != nil && item.binding == info?.binding ? info : nil
        (fit, reason) = Self.classify(item, self.info, busy, issue, rule, now)
    }

    private static func classify(_ item: Instance, _ info: Account?, _ busy: Bool, _ issue: Bool,
                                 _ rule: SwitchRule, _ now: Double) -> (Fit, String) {
        if item.options.archived { return (.unavailable, "已归档") }
        if item.ownerId != nil { return (.unavailable, "已绑定") }
        if busy { return (.unavailable, "任务中") }
        guard item.isAccount == true, item.hasLogin, item.binding != nil else { return (.unavailable, "待授权") }
        return SharedCore.classify(info, rule: rule, now: now, flagged: item.options.flagged,
                                   warning: issue || info?.warning != nil)
    }

    static func precedes(_ lhs: Self, _ rhs: Self) -> Bool {
        if lhs.fit != rhs.fit { return lhs.fit.rawValue < rhs.fit.rawValue }
        return SharedCore.precedes(lhs.info?.limits, rhs.info?.limits)
    }

    func matches(_ search: String) -> Bool {
        let terms = [item.name, item.email ?? "", info?.email ?? "", item.options.group, info?.workspace ?? ""]
        return search.isEmpty || (terms + item.options.tags).contains { $0.localizedCaseInsensitiveContains(search) }
    }
}

@MainActor
extension Workspace {
    func choices(for unit: Instance, rule: SwitchRule, now: Date) -> [SwitchChoice] {
        library.filter { !$0.options.archived && $0.id != unit.accountId && $0.ownerId != unit.id }
            .map { SwitchChoice($0, info: accounts[$0.id], busy: occupied($0), issue: issues[$0.id] != nil,
                                rule: rule, now: now.timeIntervalSince1970) }
            .sorted(by: SwitchChoice.precedes)
    }
}
