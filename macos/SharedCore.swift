import Foundation
import CodexDockCore

// Keep the existing Swift Codable schemas intact. Convert only the fields
// needed for a decision, never login data or session content.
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

    static func retryDelay(_ failures: Int) -> TimeInterval {
        Double(cd_retry_seconds(UInt32(clamping: failures)))
    }
}
