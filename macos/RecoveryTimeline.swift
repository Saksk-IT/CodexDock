import SwiftUI

struct RecoveryLogFilter: Identifiable {
    let id = UUID()
    let item: Instance
    var directory: String?
    var thread: String?

    func entries(in batch: RecoveryBatch) -> [RecoveryBatch.Entry] {
        batch.entries.filter { row in
            (directory == nil || row.target.cwd == directory) && (thread == nil || row.id == thread)
        }
    }

    var title: String {
        if directory != nil { return "项目日志" }
        return thread != nil ? "会话日志" : "本机恢复日志"
    }
}

struct RecoveryTimeline: View {
    @ObservedObject var workspace: Workspace
    let scope: RecoveryLogFilter
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let logs = workspace.recoveryLog[scope.item.id] ?? []
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text(scope.title).font(.title2.bold())
                Text(scope.item.name).foregroundStyle(.secondary).lineLimit(1)
                Spacer()
                Button("完成") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            if let path = scope.directory {
                Label((path as NSString).abbreviatingWithTildeInPath, systemImage: "folder")
                    .lineLimit(1).truncationMode(.middle).help(path)
            }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 12) {
                    ForEach(logs) { batch in
                        let entries = scope.entries(in: batch)
                        if !entries.isEmpty {
                            Text(batch.started.formatted(date: .abbreviated, time: .standard))
                                .font(.headline).monospacedDigit()
                            if let result = batch.result { Text(result).foregroundStyle(.secondary) }
                            ForEach(entries) { entry in
                                GroupBox {
                                    VStack(alignment: .leading, spacing: 7) {
                                        HStack {
                                            Text(entry.target.session.title).font(.headline).lineLimit(1)
                                            Spacer()
                                            Text(entry.phase.rawValue).font(.callout).foregroundStyle(.secondary)
                                        }
                                        if scope.directory == nil {
                                            Text((entry.target.cwd as NSString).abbreviatingWithTildeInPath)
                                                .lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary)
                                        }
                                        ForEach(entry.steps ?? [], id: \.date) { step in
                                            HStack(spacing: 10) {
                                                Text(step.date.formatted(date: .omitted, time: .standard))
                                                    .monospacedDigit().foregroundStyle(.secondary)
                                                Text(step.phase.rawValue)
                                            }.font(.callout)
                                        }
                                        if !entry.detail.isEmpty {
                                            Text(entry.detail).textSelection(.enabled).font(.callout)
                                        }
                                    }.padding(6)
                                }
                            }
                        }
                    }
                }
            }
            Text("仅保留最近 8 批的恢复状态，不记录指令和对话正文。")
                .font(.callout).foregroundStyle(.secondary)
        }.padding(20).frame(width: 570, height: 460)
    }
}
