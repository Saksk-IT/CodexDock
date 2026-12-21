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
