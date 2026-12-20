import Foundation

struct SwitchRule {
    var short = 5
    var week = 10
}

// Mirror the Windows switcher. Keep availability separate from recommendation:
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
        let fresh = info.map { (0...600).contains(now - $0.updated) } == true
        let q = info?.limits
        let reset = [q?.shortReset, q?.weekReset].compactMap { $0 }.contains { $0 <= now }
        if fresh && !reset {
            if (q?.short ?? 1) <= 0 || (q?.week ?? 1) <= 0 { return (.spent, "已用尽") }
            if q?.allowed == false { return (.spent, "请求受限") }
        }
        if item.options.flagged { return (.flagged, "降智") }
        if issue || info?.warning != nil { return (.verify, "需核验") }
        guard let h = q?.short, let w = q?.week else { return (.manual, "额度未知") }
        guard fresh, !reset else { return (.manual, "需刷新") }
        guard h > Double(rule.short), w > Double(rule.week) else { return (.manual, "低于阈值") }
        return (.ready, "符合规则")
    }

    static func precedes(_ lhs: Self, _ rhs: Self) -> Bool {
        if lhs.fit != rhs.fit { return lhs.fit.rawValue < rhs.fit.rawValue }
        let l = lhs.info?.limits, r = rhs.info?.limits
        let h = l?.short ?? -1, w = l?.week ?? -1
        let h2 = r?.short ?? -1, w2 = r?.week ?? -1
        return (min(h,w), h, w) > (min(h2,w2), h2, w2)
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
