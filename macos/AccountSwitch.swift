import Foundation

struct SwitchRequest: Identifiable {
    let id = UUID()
    let target: Instance
    let account: Instance
    let clients: DesktopClients
    let bundle: String?
    let restart: Bool

    func resolve(in snapshot: Snapshot) throws -> (Instance, Instance) {
        guard snapshot.desktop == bundle,
              let unit = snapshot.instances.first(where: { $0.id == target.id }),
              unit.home == target.home, unit.project == target.project, !unit.options.archived,
              unit.accountId == target.accountId, unit.hasLogin == target.hasLogin,
              let incoming = snapshot.library.first(where: { $0.id == account.id }),
              !incoming.options.archived, incoming.ownerId == nil, incoming.binding != nil,
              incoming.options.flagged == account.options.flagged, incoming.email == account.email,
              incoming.home == account.home else {
            throw LaunchError(message: "原实例、项目或账号归属已改变，请刷新后重新确认。")
        }
        return (unit, incoming)
    }
}

@MainActor
extension Workspace {
    func readyForSwitch(_ item: Instance) -> Bool {
        item.isAccount != true && !item.options.archived && !occupied(item) &&
            (!item.hasLogin || (item.accountId != nil && item.binding != nil))
    }

    // Reserve both identities through verification, exit, commit and startup.
    // A fresh catalog protects against another workspace modifying the binding.
    func switchAccount(_ request: SwitchRequest) async throws {
        let target = request.target, account = request.account
        let id = target.id, aid = account.id
        guard !busy, readyForSwitch(target), !occupied(account), account.ownerId == nil,
              request.clients.matches(target), !account.options.archived,
              request.clients.idle || request.restart else {
            throw LaunchError(message: "客户端状态或账号任务已变化，请重新检查。")
        }
        busy = true
        notice = nil
        desktopProgress[id] = .verifying
        jobs[aid] = "切换账号"
        menuReader?.cancel()
        menuReader = nil
        var committed = false
        var closed = false
        var message = ""
        let keys = [id, aid] + (target.accountId.map { [$0] } ?? [])
        defer {
            desktopProgress[id] = nil
            jobs[aid] = nil
            finishOperation()
        }
        do {
            let before = try await Task.detached { try Runtime.read() }.value
            let (initial, candidate) = try request.resolve(in: before)
            guard request.clients.matches(initial), candidate.binding == account.binding else {
                throw LaunchError(message: "进程或所选登录已变化，请重新确认。")
            }
            if before.cli != nil {
                let checked = try await Task.detached(priority: .userInitiated) {
                    try JSONDecoder().decode(Account.self, from: Runtime.call(["account", aid]))
                }.value
                guard let stamp = checked.binding, checked.loginKey != nil,
                      candidate.email.map({ $0.caseInsensitiveCompare(checked.email) == .orderedSame }) ?? true else {
                    throw LaunchError(message: "无法核实所选账号身份，未关闭原窗口。请刷新或重新授权。")
                }
                setInfo(checked, for: candidate)
                guard checked.limits?.allowed != false, (checked.limits?.short ?? 1) > 0,
                      (checked.limits?.week ?? 1) > 0 else {
                    throw LaunchError(message: "新账号受限或额度已用完，请选择其他账号。")
                }
                let refreshed = try await Task.detached { try Runtime.read() }.value
                let (_, verified) = try request.resolve(in: refreshed)
                guard verified.binding == stamp else { throw LaunchError(message: "核验后登录已变化，请重试。") }
                state = refreshed
            } else {
                guard request.clients.idle && !request.restart else {
                    throw LaunchError(message: "请先在设置中选择 Codex CLI，用于在退出前核验新账号。")
                }
                state = before
            }
            guard let verified = state else { throw LaunchError(message: "无法读取实例。") }
            let (unit, incoming) = try request.resolve(in: verified)
            let proof = try bindingInput(unit, account: incoming)
            let plan = try await DesktopClients.inspect(id, binding: proof)
            guard request.clients == plan, plan.matches(unit) else {
                throw LaunchError(message: "运行中的进程已变化，未关闭任何窗口。请重新检查。")
            }
            if !plan.idle {
                guard let bundle = request.bundle else { throw LaunchError(message: "未找到原桌面客户端。") }
                desktopProgress[id] = .stopping
                await recordQuotaBeforeClose(unit, bundle: bundle)
                try await plan.close(id, bundle: bundle, force: true)
                closed = true
            }
            desktopProgress[id] = .switching
            let stopped = try await Task.detached { try Runtime.read() }.value
            let (idle, pending) = try request.resolve(in: stopped)
            guard idle.pid == nil, pending.binding == incoming.binding else {
                throw LaunchError(message: "桌面版仍在运行或候选登录已变更，未切换。")
            }
            // A clean desktop exit may rotate the original login. Re-read the
            // stamp only after matching the catalog identity to the original.
            let data = try bindingInput(idle, account: pending)
            _ = try await Task.detached { try Runtime.call(["bind", id], input: data) }.value
            committed = true
            resetLoginCache(keys)
            let changed = try await Task.detached { try Runtime.read() }.value
            state = changed
            guard let bound = changed.instances.first(where: { $0.id == id }),
                  bound.accountId == aid, bound.binding == pending.binding, bound.home == target.home,
                  changed.library.first(where: { $0.id == aid })?.ownerId == id else {
                throw LaunchError(message: "绑定已写入，无法确认新账号归属，请核对实例。")
            }
            // Binding is durable even if the next launch fails.
            noteManualSwitch(bound)
            if request.restart {
                desktopProgress[id] = .opening
                _ = try await Task.detached { try Runtime.call(["desktop-bound", id], input: data) }.value
                state = try await Task.detached { try Runtime.read() }.value
                guard state?.instances.contains(where: { $0.id == id && $0.pid != nil && $0.accountId == aid }) == true
                else { throw LaunchError(message: "未能确认新桌面进程，请检查原实例。") }
            }
            message = request.restart ? "已切换账号并启动原实例。" : "账号已绑定，项目和会话保留在原实例。"
            if let batch = recoveryLog[id]?.first, batch.intent != nil, batch.blockedBy == "confirmation_required" {
                message += " 会话恢复中还有 \(batch.pending.count) 条任务待确认。"
            }
            notice = target.name + " · " + message
            record(Activity(name: target.name, title: "切换账号", message: message))
            desktopProgress[id] = nil
            jobs[aid] = nil
            if changed.cli != nil { enqueue([bound]) }
        } catch {
            if let fresh = try? await Task.detached(operation: { try Runtime.read() }).value {
                state = fresh
            }
            if committed {
                message = "已写入新绑定，请核对账号后手动启动。"
            } else if closed {
                message = "已退出客户端，换号未完成。请核对原绑定后重试。"
            } else {
                message = "换号未完成。"
            }
            message += error.localizedDescription
            record(Activity(name: target.name, title: "切换账号", message: message, failed: true))
            throw LaunchError(message: message)
        }
    }
}
