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
