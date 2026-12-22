import Foundation

// Never retain session names, IDs or project paths for the menu.
struct SessionCounts {
    let pid: Int32
    let date: Date
    let waiting: Int
    let running: Int

    init(pid: Int32, page: History, date: Date = Date()) {
        self.pid = pid
        self.date = date
        var ids = Set<String>()
        let live = page.threads.filter { $0.isActive && ids.insert($0.id).inserted }
        waiting = live.filter { $0.isWaiting }.count
        running = live.count - waiting
    }

    func applies(to item: Instance, now: Date = Date()) -> Bool {
        item.pid == pid && !item.options.archived && now.timeIntervalSince(date) < 105
    }
}

extension Workspace {
    var menuTracking: Bool {
        let preferences = UserDefaults.standard
        return preferences.bool(forKey: "menuSessions") && preferences.object(forKey: "showMenuBar") as? Bool != false
    }

    func counts(for item: Instance) -> SessionCounts? {
        guard menuTracking, let counts = menuCounts[item.id], counts.applies(to: item) else { return nil }
        return counts
    }

    var menuCountsExpired: Bool {
        guard menuTracking else { return false }
        return active.contains { item in
            guard let pid = item.pid, let cached = menuCounts[item.id], cached.pid == pid else { return false }
            return !cached.applies(to: item)
        }
    }

    var menuSessionTotals: (waiting: Int, running: Int) {
        let snapshots = active.compactMap { counts(for: $0) }
        return (snapshots.reduce(0) { $0 + $1.waiting }, snapshots.reduce(0) { $0 + $1.running })
    }

    var sessionBadge: String {
        let (waiting, running) = menuSessionTotals
        var labels = [String]()
        if waiting > 0 { labels.append("待处理 \(waiting)") }
        if running > 0 { labels.append("进行中 \(running)") }
        return labels.joined(separator: " · ")
    }

    func refreshMenuSessions(force: Bool = false) {
        guard menuTracking, state?.cli != nil else {
            menuReader?.cancel()
            menuReader = nil
            if !menuCounts.isEmpty { menuCounts.removeAll() }
            return
        }
        guard menuReader == nil, force || Date() >= nextMenuRead else { return }
        let items = active.filter { $0.pid != nil && !$0.options.archived }
        if items.isEmpty {
            menuCounts.removeAll()
            return
        }
        nextMenuRead = Date().addingTimeInterval(60)
        Task {
            for item in items {
                guard menuTracking, menuReader == nil else { return }
                guard let pid = item.pid,
                      active.contains(where: { $0.id == item.id && $0.pid == pid }) else { continue }
                let reader = JobControl()
                menuReader = reader
                let id = item.id
                let counts = try? await Task.detached(priority: .utility) {
                    let data = try Runtime.call(["threads", id], input: Data("{}".utf8), control: reader)
                    return try SessionCounts(pid: pid, page: JSONDecoder().decode(History.self, from: data))
                }.value
                guard menuReader === reader else { return }
                menuReader = nil
                menuCounts[id] = counts
            }
        }
    }
}
