import Foundation
import CodexDockCore

// Keep the existing Swift Codable schemas intact. Convert only the fields
// needed for a decision. Text buffers are borrowed only during synchronous calls.
enum SharedCore {
    static let defaults = cd_thresholds()
    static var short: Int { Int(defaults.hourly) }
    static var week: Int { Int(defaults.weekly) }

    private static func observation(_ q: Limits?) -> CDLimits {
        CDLimits(short_left: q?.short ?? .nan, week_left: q?.week ?? .nan,
                 short_reset: q?.shortReset ?? .nan, week_reset: q?.weekReset ?? .nan,
                 blocked: q?.allowed == false)
    }

    private static func thresholds(_ rule: SwitchRule) -> CDThresholds {
        CDThresholds(hourly: Double(rule.short), weekly: Double(rule.week))
    }

    static func classify(_ info: Account?, rule: SwitchRule, now: Double, flagged: Bool,
                         warning: Bool) -> (SwitchChoice.Fit, String) {
        let fit = cd_classify(observation(info?.limits), thresholds(rule), now, info?.updated ?? .nan, flagged, warning)
        switch fit {
        case CDReady: return (.ready, "符合规则")
        case CDUnknown: return (.manual, "额度未知")
        case CDStale: return (.manual, "需刷新")
        case CDBelow: return (.manual, "低于阈值")
        case CDFlagged: return (.flagged, "降智")
        case CDVerify: return (.verify, "需核验")
        case CDExhausted: return (.spent, "已用尽")
        case CDBlocked: return (.spent, "请求受限")
        default: return (.unavailable, "请刷新后核对")
        }
    }

    static func accountSortKey(_ value: Double?, reset: Bool = false, descending: Bool = true, now: Double = 0) -> Double {
        cd_account_sort_key(value ?? .nan, reset, descending, now)
    }

    static func precedes(_ lhs: Limits?, _ rhs: Limits?) -> Bool {
        cd_precedes(observation(lhs), observation(rhs))
    }

    static func fresh(_ updated: Double, now: Double, skew: Double = 0) -> Bool {
        cd_fresh(now, updated, skew)
    }

    static func current(_ limits: Limits?, now: Double) -> Bool {
        cd_current(observation(limits), now)
    }

    static func depleted(_ limits: Limits, rule: SwitchRule) -> Bool {
        cd_depleted(observation(limits), thresholds(rule))
    }

    static func lowAlert(_ limits: Limits, threshold: Int) -> Bool {
        cd_low_alert(observation(limits), Double(threshold))
    }

    static func score(_ limits: Limits, rule: SwitchRule, now: Double) -> Double? {
        let score = cd_score(observation(limits), thresholds(rule), now)
        return score.isFinite ? score : nil
    }

    static func canWake(_ limits: Limits, flagged: Bool, now: Double) -> Bool {
        cd_can_wake(observation(limits), flagged, now)
    }

    static func drawing(_ reply: String) -> (html: Bool, source: String)? {
        var value = reply
        return value.withUTF8 { bytes in
            let count = UInt(bytes.count)
            let match = cd_drawing(bytes.baseAddress, count)
            guard match.found, match.offset <= count, match.length <= count - match.offset else { return nil }
            let range = Int(match.offset)..<Int(match.offset + match.length)
            return (match.html, String(decoding: bytes[range], as: UTF8.self))
        }
    }

    static func recordMark(previous: Bool?, flagged: Bool) -> Bool {
        cd_record_mark(previous ?? flagged, flagged, previous == nil)
    }

    private static func label(_ text: CDStaticText) -> String {
        String(decoding: UnsafeBufferPointer(start: text.bytes, count: Int(text.length)), as: UTF8.self)
    }

    static func accountCardHint(_ value: Double?, reset: Double?, now: Date, wakeable: Bool = false) -> String {
        var hint = cd_account_card_hint(value ?? .nan, reset ?? .nan, now.timeIntervalSince1970, wakeable)
        return withUnsafeBytes(of: &hint.bytes) { String(decoding: $0.prefix(Int(hint.length)), as: UTF8.self) }
    }

    static func skydiveHints(_ trial: SkydiveQuota.Trial) -> (percent: String, estimate: String, reset: String) {
        let hints = cd_skydive_hints(trial.remaining, trial.exhausted, trial.willReset.map { $0 ? 1 : 0 } ?? -1)
        return (label(hints.percent), label(hints.estimate), label(hints.reset))
    }

    static func skydiveStatus(_ quota: SkydiveQuota, now: Date) -> String? {
        let text = label(cd_skydive_status(quota.trial != nil, Int64(quota.trial?.resetAt ?? 0),
                                            Int64(quota.endsAt), Int64(now.timeIntervalSince1970)))
        return text.isEmpty ? nil : text
    }

    static func journalCategory(_ text: String) -> String {
        var value = text.folding(options: .caseInsensitive, locale: .current)
        return value.withUTF8 { label(cd_journal_category($0.baseAddress, UInt($0.count))) }
    }

    static func knownJournalReason(_ reason: String) -> Bool {
        var value = reason
        return value.withUTF8 { cd_known_reason($0.baseAddress, UInt($0.count)) }
    }

    static let defaultPrompt = label(cd_default_prompt())
    static let promptLimit = Int(cd_prompt_limit())

    static func validModel(_ model: String) -> Bool {
        var value = model
        return value.withUTF8 { cd_model_allowed($0.baseAddress, UInt($0.count)) }
    }

    static var defaultParallel: Int { Int(cd_default_parallel()) }

    static func parallel(_ requested: Int) -> Int {
        Int(cd_parallel(UInt8(clamping: requested)))
    }

    static func canStart(busy: Int, limit: Int, directoryBusy: Bool) -> Bool {
        cd_can_start(UInt(busy), UInt(limit), directoryBusy)
    }

    static func recoveryOrder(_ projects: [String]) -> [Int] {
        var numbers = [String: UInt]()
        var rows = projects.map { project -> UInt in
            if let id = numbers[project] { return id }
            let id = UInt(numbers.count)
            numbers[project] = id
            return id
        }
        rows.withUnsafeMutableBufferPointer { buffer in
            cd_recovery_order(buffer.baseAddress, UInt(buffer.count))
        }
        return rows.map { Int($0) }
    }

    static func retryDelay(_ failures: Int) -> TimeInterval {
        Double(cd_retry_seconds(UInt32(clamping: failures)))
    }
}

extension SharedCore {
    private static func jobKind(_ action: String) -> UInt8 {
        switch action {
        case "account": return UInt8(CDRefresh)
        case "test": return UInt8(CDTest)
        case "wake": return UInt8(CDWake)
        case "redeem": return UInt8(CDRedeem)
        case "authorize": return UInt8(CDLogin)
        default: return UInt8(CDOther)
        }
    }

    static func acceptTask(_ action: String, duplicate: Bool, reserved: Bool, archived: Bool,
                           authorized: Bool, observed: Bool) -> Bool {
        cd_accept_task(CDOffer(kind: jobKind(action), duplicate: duplicate, reserved: reserved, archived: archived,
                               authorized: authorized, observed: observed))
    }

    static func nextTask(_ batch: [QueuedTask], running: [String: QueuedTask]) -> Int? {
        guard !batch.isEmpty else { return nil }
        let counts = running.values.reduce(into: [String: UInt]()) { $0[$1.action, default: 0] += 1 }
        let slots = batch.map { CDSlot(kind: jobKind($0.action), active: counts[$0.action, default: 0]) }
        let index = slots.withUnsafeBufferPointer { cd_next_task($0.baseAddress, UInt($0.count)) }
        return index < UInt(batch.count) ? Int(index) : nil
    }

    static func refreshDue(interval: TimeInterval, completed: Date?, postponed: Date?, failure: RefreshPlan.Failure?,
                           automaticRetry: Bool, now: Date) -> Bool {
        let state = CDRefreshSchedule(interval: interval, completed: completed?.timeIntervalSinceReferenceDate ?? .nan,
            postponed: postponed?.timeIntervalSinceReferenceDate ?? .nan,
            retry: failure?.retry?.timeIntervalSinceReferenceDate ?? .nan, failed: failure != nil, automatic_retry: automaticRetry)
        return cd_refresh_due(state, now.timeIntervalSinceReferenceDate)
    }

    static func nextFailure(_ previous: Int) -> Int {
        Int(cd_next_failure(UInt32(clamping: previous)))
    }
}

extension SharedCore {
    static func workbenchLabel(_ group: UInt8, _ index: Int) -> String {
        label(cd_workbench_label(group, UInt(index)))
    }

    static func matches(_ filter: Int, _ running: Bool, _ low: Bool, _ fields: String, _ query: String) -> Bool {
        var value = fields
        var term = query
        return value.withUTF8 { a in
            term.withUTF8 { b in
                cd_instance_matches(
                    UInt(filter), running, low, a.baseAddress, UInt(a.count), b.baseAddress, UInt(b.count))
            }
        }
    }

    static func taskMatches(_ filter: Int, active: Bool, failed: Bool, replied: Bool) -> Bool {
        cd_task_matches(UInt(clamping: filter), active, failed, replied)
    }
    static func usageShare(_ tokens: Int?, total: Int) -> Double? {
        guard let tokens, tokens >= 0, total > 0 else { return nil }
        let value = cd_usage_share(UInt64(tokens), UInt64(total))
        return value < 0 ? nil : Double(value) / 10
    }
    static func usageVisible(_ scope: Int, bound: Bool) -> Bool {
        cd_usage_visible(UInt(clamping: scope), bound)
    }

    static func week(_ days: [UsageDay]?) -> [Int?]? {
        guard let days, !days.isEmpty else { return nil }
        var result = [Int?](repeating: nil, count: 7)
        for day in days where day.tokens >= 0 {
            var date = day.date
            let slot = date.withUTF8 { Int(cd_week_slot($0.baseAddress, UInt($0.count))) }
            if result.indices.contains(slot) { result[slot] = day.tokens }
        }
        return result.contains { $0 != nil } ? result : nil
    }

    static func dailyAverage(_ week: [Int?]?) -> Int? {
        guard let week, week.count == 7 else { return nil }
        let average = cd_daily_average(week.map { Int64($0 ?? -1) })
        return average < 0 ? nil : Int(average)
    }

    struct UsageReport {
        var total: Int?
        var trend: [Int?]?
        var rows: [(index: Int, amount: Int?)] = []
    }

    static func usageReport(_ weeks: [[Int?]?], fullWeek: Bool) -> UsageReport {
        guard !weeks.isEmpty else { return UsageReport() }
        let data = weeks.flatMap { week in (0..<7).map { Int64(week?[$0] ?? -1) } }
        var out = [Int64](repeating: -1, count: 8 + 2 * weeks.count)
        guard cd_usage_report(data, UInt(weeks.count), fullWeek, &out) else { return UsageReport() }
        func amount(_ v: Int64) -> Int? { v < 0 ? nil : Int(v) }
        let chart = out[1...7].map(amount)
        return UsageReport(
            total: amount(out[0]), trend: chart.contains { $0 != nil } ? chart : nil,
            rows: weeks.indices.map {
                (Int(out[8 + 2 * $0]), amount(out[9 + 2 * $0]))
            })
    }
}
