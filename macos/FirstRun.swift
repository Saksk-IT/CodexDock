import SwiftUI

// Use only the stable Mac release feed. Never follow enclosure URLs or launch
// an unisolated copy of the user's client to perform a version check.
enum DesktopUpdate {
    static let feed = URL(string: "https://persistent.oaistatic.com/codex-app-prod/appcast.xml")!

    static func latest(_ data: Data, system: OperatingSystemVersion) throws -> String? {
        guard data.count <= 4 * 1024 * 1024, !data.isEmpty,
              let text = String(data: data, encoding: .utf8),
              !text.contains("<!DOCTYPE"), !text.contains("<!ENTITY") else { throw URLError(.cannotParseResponse) }
        let xml = try XMLDocument(data: data, options: [.nodeLoadExternalEntitiesNever])
        let items = try xml.nodes(forXPath: "/rss/channel/item").compactMap { $0 as? XMLElement }
        let os = "\(system.majorVersion).\(system.minorVersion).\(system.patchVersion)"
        let candidates: [String] = items.compactMap { item in
            func field(_ name: String) -> String? {
                item.children?.first { $0.localName == name }?.stringValue?.trimmingCharacters(in: .whitespacesAndNewlines)
            }
            guard let version = field("shortVersionString"), Release.valid(version),
                  field("channel") == nil, (field("hardwareRequirements") ?? "arm64").contains("arm64"),
                  (field("minimumSystemVersion") ?? "0").compare(os, options: .numeric) != .orderedDescending
            else { return nil }
            return version
        }
        return candidates.max { $0.compare($1, options: .numeric) == .orderedAscending }
    }
}

struct ClientUpdateRow: View {
    let path: String
    let version: String
    @State private var message: String?
    @State private var checking = false
    var body: some View {
        HStack {
            Text("\(URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent)  \(version)")
                .textSelection(.enabled)
            Spacer()
            if checking { ProgressView().controlSize(.small) }
            Button("检查客户端更新") { check() }.disabled(checking)
        }
        if let message {
            HStack {
                Text(message).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                Spacer()
                Link("官方下载", destination: URL(string: "https://chatgpt.com/download/")!)
            }
        }
    }

    private func check() {
        checking = true
        message = nil
        Task {
            defer { checking = false }
            do {
                let request = URLRequest(url: DesktopUpdate.feed, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 12)
                let (data, response) = try await URLSession.shared.data(for: request)
                guard (response as? HTTPURLResponse)?.statusCode == 200, response.url == DesktopUpdate.feed,
                      let latest = try DesktopUpdate.latest(data, system: ProcessInfo.processInfo.operatingSystemVersion)
                else { throw URLError(.badServerResponse) }
                message = latest.compare(version, options: .numeric) == .orderedDescending
                    ? "发现 \(latest)，请在客户端内更新或前往官方下载。" : "当前已是最新兼容版本。"
                Journal.shared.add("client-update")
            } catch {
                message = "暂时无法获取版本，可在客户端内检查。"
                Journal.shared.add("client-update", "failed", error: error.localizedDescription)
            }
        }
    }
}
