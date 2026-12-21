import Foundation

// Only instance UUIDs, retry times and counters are persisted. The queue is in memory.
struct RefreshPlan {
    struct Failure: Codable {
        let count: Int
        let retry: Date?
    }

    private var completed = [String: Date]()
    private var postponed = [String: Date]()
    private(set) var failures: [String: Failure] = [:]
    private let preferences: UserDefaults

    init(preferences: UserDefaults = .standard) {
        self.preferences = preferences
        let minutes = preferences.integer(forKey: "refreshMinutes")
        for key in ["liveSeconds", "poolSeconds"] where preferences.object(forKey: key) == nil {
            preferences.set((1...1440).contains(minutes) ? minutes * 60 : 0, forKey: key)
        }
        if let saved = preferences.data(forKey: "quotaRetries"),
           let decoded = try? JSONDecoder().decode([String: Failure].self, from: saved) {
            failures = decoded
        }
    }

    var enabled: Bool {
        preferences.integer(forKey: "liveSeconds") > 0 || preferences.integer(forKey: "poolSeconds") > 0
    }

    func interval(_ item: Instance) -> TimeInterval {
        let seconds = preferences.integer(forKey: item.pid == nil ? "poolSeconds" : "liveSeconds")
        return (30...86400).contains(seconds) ? Double(seconds) : 0
    }

    func due(_ item: Instance, now: Date = Date()) -> Bool {
        !item.options.archived && SharedCore.refreshDue(interval: interval(item), completed: completed[item.id],
            postponed: postponed[item.id], failure: failures[item.id],
            automaticRetry: preferences.bool(forKey: "retryQuota"), now: now)
    }

    mutating func postpone(_ id: String, now: Date = Date()) {
        postponed[id] = now
    }

    mutating func finish(_ id: String, failed: Bool = false, loginRequired: Bool = false, now: Date = Date()) {
        postponed[id] = nil
        completed[id] = now
        if failed {
            let count = SharedCore.nextFailure(failures[id]?.count ?? 0)
            let retry = loginRequired ? nil : now.addingTimeInterval(SharedCore.retryDelay(count))
            failures[id] = Failure(count: count, retry: retry)
        } else {
            guard failures.removeValue(forKey: id) != nil else { return }
        }
        preferences.set(try? JSONEncoder().encode(failures), forKey: "quotaRetries")
    }
}
