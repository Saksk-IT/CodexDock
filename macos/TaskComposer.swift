import SwiftUI

struct TaskComposer: View {
    @ObservedObject var workspace: Workspace
    let items: [Instance]
    var chooseAccounts = false
    @State private var selection = Set<String>()
    @Environment(\.dismiss) private var dismiss
    @State private var mode = 0
    @State private var model = ""
    @State private var effort = "medium"
    @State private var prompt = SharedCore.defaultPrompt
    @State private var confirming = false

    private var ready: [Instance] { available.filter { !chooseAccounts || selection.contains($0.id) } }

    private var available: [Instance] {
        items.filter { item in
            guard !item.options.archived, workspace.jobs[item.id] == nil,
                  !workspace.batch.contains(where: { $0.id == item.id }),
                  let limits = workspace.accounts[item.id]?.limits else { return false }
            if mode != 2 { return true }
            return SharedCore.canWake(limits, flagged: item.options.flagged, now: Date().timeIntervalSince1970)
        }
    }

    private var valid: Bool {
        if ready.isEmpty { return false }
        if mode != 1 && (prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || prompt.unicodeScalars.count > SharedCore.promptLimit) { return false }
        return mode == 2 || SharedCore.validModel(model)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("账号任务").font(.title2.bold())
            Picker("任务类型", selection: $mode) {
                Text("自定义测智").tag(0)
                Text("鹈鹕测试").tag(1)
                Text("提前唤醒").tag(2)
            }.pickerStyle(.segmented).labelsHidden()
            if mode != 2 {
                HStack {
                    TextField("模型名称", text: $model)
                    Menu("预设") {
                        ForEach(workspace.state?.models ?? [], id: \.self) { preset in
                            Button(preset) { model = preset }
                        }
                    }.fixedSize()
                    Picker("推理强度", selection: $effort) {
                        ForEach(workspace.state?.efforts ?? [], id: \.self) { Text($0).tag($0) }
                    }.frame(width: 170)
                }
            } else {
                Text("仅唤醒未标记降智、5 小时额度已满且无未来重置时间的账号。实际发送前会再次核对。")
                    .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            if mode == 1 {
                Text("要求模型生成鹈鹕骑自行车的 SVG 动画。每个账号最多等待 15 分钟。")
                    .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            } else {
                TextField("提示词", text: $prompt, axis: .vertical).lineLimit(3...6)
            }
            Text("可发送 \(ready.count) 个，跳过 \(items.count - ready.count) 个").font(.headline)
            ScrollView {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(available) { item in
                        HStack {
                            if chooseAccounts {
                                Toggle(item.name,isOn:Binding(get:{selection.contains(item.id)},set:{ selected in
                                    if selected {selection.insert(item.id)} else {selection.remove(item.id)}
                                })).toggleStyle(.checkbox).labelsHidden()
                            }
                            Text(item.name).lineLimit(1)
                            Spacer()
                            Text(workspace.accounts[item.id]?.email ?? "").foregroundStyle(.secondary).lineLimit(1)
                        }
                    }
                }.frame(maxWidth: .infinity)
            }.frame(height: 96)
            Text("每个可用账号将发送一次真实请求，消耗账号额度。未验证或排队中的账号会跳过。")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            HStack {
                Spacer()
                Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("继续…") { confirming = true }.disabled(!valid).buttonStyle(.borderedProminent)
            }
        }.padding(24).frame(width: 540)
        .onAppear { model = workspace.state?.models.first ?? "" }
        .confirmationDialog("确认向 \(ready.count) 个账号各发送一条请求？", isPresented: $confirming, titleVisibility: .visible) {
            Button("确认发送") {
                var params = ["model": model, "effort": effort]
                if mode != 1 { params["prompt"] = prompt }
                let targets = ready
                dismiss()
                workspace.enqueue(targets, action: mode == 2 ? "wake" : "test", parameters: params)
                workspace.selection = "activities"
            }
        }
    }
}
