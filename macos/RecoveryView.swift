import SwiftUI

extension Runtime {
    static func inspectOne(instance: String, session: String, input: Data) throws -> String {
        let data = try call(["inspect", instance], input: input)
        let rows = try JSONDecoder().decode([RecoveryReview.Row].self, from: data)
        guard rows.count == 1, let row = rows.first, row.id == session, row.reason == nil, let cwd = row.cwd else {
            throw LaunchError(message: rows.first?.reason ?? "未能核对会话。")
        }
        return cwd
    }
}

struct RecoveryReview: View {
    struct Row: Identifiable, Decodable, Equatable {
        let id: String
        let cwd: String?
        let reason: String?
    }

    @ObservedObject var workspace: Workspace
    let item: Instance
    let sessions: [Session]
    @Environment(\.dismiss) private var dismiss
    @State private var checking = false
    @State private var rows: [Row] = []
    @State private var results: [String: String] = [:]
    @State private var problem: String?
    @State private var control = JobControl()
    @State private var launching = false

    var body: some View {
        let ready = rows.filter { $0.reason == nil && results[$0.id] == nil }
        VStack(alignment: .leading, spacing: 14) {
            Text("跨项目恢复").font(.title2.bold())
            Text("将使用“\(item.name)”的登录在终端打开原会话。每个项目目录一次只恢复一条。不会自动发送消息。")
                .fixedSize(horizontal: false, vertical: true).foregroundStyle(.secondary)
            List(rows) { row in
                HStack {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(sessions.first(where: { $0.id == row.id })?.title ?? "会话").lineLimit(1)
                        if let cwd = row.cwd {
                            Text((cwd as NSString).abbreviatingWithTildeInPath).foregroundStyle(.secondary)
                                .lineLimit(1).truncationMode(.middle).help(cwd)
                        }
                    }
                    Spacer()
                    Text(results[row.id] ?? row.reason ?? "可恢复")
                        .foregroundStyle(row.reason == nil ? Color.primary : Color.orange)
                        .fixedSize(horizontal: false, vertical: true)
                }.padding(.vertical, 5)
            }.frame(height: 230)
            if let problem { Text(problem).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true) }
            HStack {
                if checking || launching { ProgressView().controlSize(.small) }
                if !launching && results.isEmpty {
                    Button("重新检查") { Task { await inspect(open: false) } }.disabled(checking)
                }
                Spacer()
                Button(results.isEmpty ? "取消" : "完成") { control.cancel(); dismiss() }
                    .keyboardShortcut(.cancelAction).disabled(launching)
                if results.isEmpty {
                    Button("恢复 \(ready.count) 条会话") { Task { await inspect(open: true) } }
                        .disabled(ready.isEmpty || checking || launching || workspace.busy)
                }
            }
        }.padding(24).frame(width: 590).interactiveDismissDisabled(launching)
        .task { await inspect(open: false) }
        .onDisappear { control.cancel() }
    }

    private func inspect(open: Bool) async {
        guard !checking && !launching else { return }
        guard workspace.jobs[item.id] == nil else { problem = "此实例正在运行任务，请稍后重新检查。"; return }
        checking = true
        defer { checking = false; launching = false }
        problem = nil
        let instance = item.id
        let job = JobControl()
        control = job
        do {
            let targets: [[String: String]] = sessions.map { session in
                var target = ["id": session.id]
                target["cwd"] = session.cwd
                return target
            }
            let payload = try JSONEncoder().encode(["items": targets])
            let fresh = try await Task.detached {
                let result = try Runtime.call(["inspect", instance], input: payload, control: job)
                return try JSONDecoder().decode([Row].self, from: result)
            }.value
            guard fresh.map(\.id) == sessions.map(\.id) else {
                throw LaunchError(message: "会话列表发生变化，请重新选择。")
            }
            let changed = rows != fresh
            rows = fresh
            guard open && !Task.isCancelled else { return }
            if changed { problem = "会话状态或项目发生变化，请核对后再恢复。"; return }
            launching = true
            for row in fresh where row.reason == nil {
                let id = row.id
                do {
                    _ = try await Task.detached {
                        try Runtime.call(["terminal-resume", instance, id])
                    }.value
                    results[id] = "已交给终端"
                    workspace.record(Activity(name: item.name, title: "跨项目恢复", message: "已请求在原项目恢复会话"))
                } catch {
                    results[id] = "启动失败"
                    problem = error.localizedDescription
                    workspace.record(Activity(name: item.name, title: "跨项目恢复", message: error.localizedDescription, failed: true))
                }
            }
        } catch {
            rows = []
            problem = error.localizedDescription
        }
    }
}
