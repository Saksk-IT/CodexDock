import CodexDockCore

extension SharedCore {
    static func bindingIssue(_ item: Instance, busy: Bool) -> String? {
        let status = CDAvailability(archived: item.options.archived, assigned: item.ownerId != nil, busy: busy,
                                    authorized: item.isAccount == true && item.hasLogin && item.binding != nil,
                                    flagged: item.options.flagged)
        switch cd_access(status, false) {
        case CDAvailable: return nil
        case CDArchived: return "已归档"
        case CDAssigned: return "已绑定"
        case CDBusy: return "任务中"
        default: return "待授权"
        }
    }

    static func recoveryAvailable(_ item: Instance, relatedFlag: Bool, busy: Bool) -> Bool {
        let status = CDAvailability(archived: item.options.archived, assigned: item.ownerId != nil,
                                    busy: busy, authorized: item.hasLogin, flagged: item.options.flagged || relatedFlag)
        return cd_access(status, true) == CDAvailable
    }

    static func matches(_ item: Instance, info: Account?, failed: Bool, scope: LibraryScope) -> Bool {
        let row = CDCatalogRow(archived: item.options.archived, running: item.pid != nil,
                               bound: item.ownerId != nil, ready: info?.limits != nil, low: info?.limits?.low == true,
                               pending: !item.hasLogin && info == nil, failed: failed,
                               favorite: item.options.favorite, expiring: false)
        return cd_matches(row, UInt8(clamping: scope.status), UInt8(clamping: scope.quality), item.options.flagged)
    }
}

extension SharedCore {
    static let switchCountdown = Int(cd_switch_countdown())
    enum RecoveryDecision { case skip, resume, pause, needsAttention, running }

    static func review(_ row: RecoveryTarget, selected: Bool, excluded: Bool,
                       cancelled: Bool, canPause: Bool = false) -> RecoveryDecision {
        let review = CDReview(active: row.state == "running", excluded: excluded, claimed: row.sent,
                              selected: selected && row.desktop == true, cancelled: cancelled, can_pause: canPause)
        var state = row.state
        switch state.withUTF8({ cd_review(review, $0.baseAddress, UInt($0.count)) }) {
        case CDResume: return .resume
        case CDPause: return .pause
        case CDRunning, CDActiveClaimed, CDActiveExcluded: return .running
        case CDSkip, CDExcluded, CDClaimed: return .skip
        default: return .needsAttention
        }
    }
}

extension SharedCore {
    static let manualLimit = Int(cd_manual_limit())
    static let pageSize = Int(cd_page_size())
}

extension Session {
    private var observation: CDSession {
        var raw = status ?? ""
        return raw.withUTF8 { cd_session($0.baseAddress, UInt($0.count), waiting == true) }
    }
    var isActive: Bool { observation.active }
    var isWaiting: Bool { observation.state == CDSessionWaiting }
    func matchesStatus(_ filter: Int) -> Bool {
        filter == 0 || Int(observation.state.rawValue) == filter
    }
    var stateLabel: String {
        switch observation.state {
        case CDSessionWaiting: return "待处理"
        case CDSessionRunning: return "进行中"
        case CDSessionIdle: return "空闲"
        case CDSessionError: return "异常"
        case CDSessionUnloaded: return "未加载"
        case CDSessionCompleted: return "已完成"
        default: return "状态未知"
        }
    }
}

extension RecoveryBatch.Phase {
    fileprivate var delivery: CDDelivery {
        switch self {
        case .queued: return CDQueuedStep
        case .checking: return CDSendingStep
        case .sent, .accepted: return CDSubmittedStep
        case .running: return CDRunningStep
        case .waiting: return CDWaitingStep
        case .done: return CDDoneStep
        case .failed, .interrupted: return CDFailedStep
        case .uncertain: return CDUnknownStep
        case .cancelled: return CDStoppedStep
        }
    }

    var active: Bool { cd_close_step(delivery, false).active }

    func onClose(interruptedAfterSwitch: Bool) -> Self {
        let result = cd_close_step(delivery, interruptedAfterSwitch)
        if result.recheck { return .uncertain }
        if result.cancel { return .cancelled }
        return self
    }
}

extension RecoveryBatch {
    var totals: CDBatchProgress {
        entries.reduce(CDBatchProgress()) { cd_count_step($0, $1.phase.delivery) }
    }
}

extension SharedCore {
    static func testSummary(_ events: [Activity], pending: Int) -> CDTestSummary {
        var totals = CDTestSummary()
        totals.pending = UInt(pending)
        for event in events {
            totals = cd_record_result(totals, event.reply != nil, event.failed, event.wasCancelled == true)
        }
        return totals
    }
}
