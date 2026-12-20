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
        let seconds = interval(item)
        guard seconds > 0, !item.options.archived else { return false }
        if let skipped = postponed[item.id], now.timeIntervalSince(skipped) < seconds { return false }
        if let failure = failures[item.id] {
            guard let retry = failure.retry else { return false }
            if preferences.bool(forKey: "retryQuota") { return retry <= now }
        }
        return now.timeIntervalSince(completed[item.id] ?? .distantPast) >= seconds
    }

    mutating func postpone(_ id: String, now: Date = Date()) {
        postponed[id] = now
    }

    mutating func finish(_ id: String, failed: Bool = false, loginRequired: Bool = false, now: Date = Date()) {
        postponed[id] = nil
        completed[id] = now
        if failed {
            let delays = [60.0, 300, 900, 1800]
            let previous = max(0, min(failures[id]?.count ?? 0, delays.count - 1))
            let retry = loginRequired ? nil : now.addingTimeInterval(delays[previous])
            failures[id] = Failure(count: previous + 1, retry: retry)
        } else {
            guard failures.removeValue(forKey: id) != nil else { return }
        }
        preferences.set(try? JSONEncoder().encode(failures), forKey: "quotaRetries")
    }
}
