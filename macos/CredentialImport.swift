import Foundation

struct ImportedCredential: Decodable {
    let email: String
    let password: String?
    let seed: String?

    // Only the normalized email column crosses the helper boundary.
    static func parseList(_ text: String) throws -> [Self] {
        guard text.utf8.count <= 4 * 1024 * 1024 else { throw LaunchError(message: "请分批导入，每批最多 4 MB。") }
        var rows = [Self]()
        var seen = [String: Int]()
        let lines = text.drop(while: { $0 == "\u{feff}" }).split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
        for (n, line) in lines.enumerated() where !line.trimmingCharacters(in: .whitespaces).isEmpty {
            guard rows.count < 500 else { throw LaunchError(message: "请分批导入，每批最多 500 行。") }
            let parts = line.components(separatedBy: "----")
            let issue = LaunchError(message: "第 \(n + 1) 行无效，请检查邮箱、密码和 Base32 密钥，用四个半角连字符分隔。")
            guard parts.count == 3, !line.contains("\0"), !parts[1].isEmpty, parts[1].count <= 4096 else { throw issue }
            let email = parts[0].trimmingCharacters(in: .whitespaces).lowercased()
            let seed = parts[2].trimmingCharacters(in: .whitespaces)
            guard email.contains("@"), email.count <= 64, seed.count <= 1024,
                  (try? LoginFields(seed: seed).code()) != nil else { throw issue }
            if let first = seen[email] {
                guard rows[first].password == parts[1], rows[first].seed == seed else {
                    throw LaunchError(message: "第 \(n + 1) 行与同一邮箱的其他记录冲突，未导入。")
                }
            } else { seen[email] = rows.count }
            rows.append(Self(email: email, password: parts[1], seed: seed))
        }
        guard !rows.isEmpty else { throw LaunchError(message: "请粘贴账号清单。") }
        return rows.enumerated().compactMap { seen[$0.element.email] == $0.offset ? $0.element : nil }
    }

    enum CodingKeys: String, CodingKey {
        case email
        case password = "account_password"
        case seed = "two_factor_secret"
    }
}

struct CredentialRestoreResult {
    var accounts = 0
    var passwords = 0
    var seeds = 0
}

struct CredentialImport {
    private var changes = [(email: String, old: LoginFields?, new: LoginFields, password: Bool, seed: Bool)]()

    init(_ rows: [ImportedCredential], load: (String) throws -> LoginFields? = LoginFields.load) throws {
        for row in rows {
            guard row.email.contains("@"), row.email.count <= 320 else {
                throw LaunchError(message: "导入文件中的账号邮箱无效。")
            }
            guard (row.password?.count ?? 0) <= 4096,
                  (row.seed?.count ?? 0) <= 1024,
                  !(row.password ?? "").contains("\0"),
                  !(row.seed ?? "").contains("\0") else {
                throw LaunchError(message: "导入文件中的密码或 2FA 密钥过长。")
            }
            guard row.password?.isEmpty == false || row.seed?.isEmpty == false else { continue }
            let old = try load(row.email)
            var fields = old ?? LoginFields()
            var passwordChanged = false
            var seedChanged = false
            if let password = row.password, !password.isEmpty {
                if !fields.password.isEmpty && fields.password != password {
                    throw LaunchError(message: "导入的密码与本机钥匙串不一致，已保留本机资料，请先处理冲突后重试。")
                }
                if fields.password.isEmpty { fields.password = password; passwordChanged = true }
            }
            if let seed = row.seed, !seed.isEmpty {
                if !fields.seed.isEmpty && fields.seed != seed {
                    throw LaunchError(message: "导入的 2FA 密钥与本机钥匙串不一致，已保留本机资料，请先处理冲突后重试。")
                }
                if fields.seed.isEmpty { fields.seed = seed; seedChanged = true }
            }
            if passwordChanged || seedChanged {
                changes.append((row.email, old: old, new: fields, password: passwordChanged, seed: seedChanged))
            }
        }
    }

    func save(write: (LoginFields, String) throws -> Void = { try $0.saveImported($1) }) throws -> CredentialRestoreResult {
        var saved = [(String, LoginFields?)]()
        do {
            for change in changes {
                try write(change.new, change.email)
                saved.append((change.email, change.old))
            }
        } catch {
            for (email, old) in saved.reversed() { try? write(old ?? LoginFields(), email) }
            throw LaunchError(message: "账号列表已导入，但密码或 2FA 未能完整保存。请解锁钥匙串后重新导入补全。")
        }
        return changes.reduce(into: CredentialRestoreResult()) { result, change in
            result.accounts += 1
            if change.password { result.passwords += 1 }
            if change.seed { result.seeds += 1 }
        }
    }
}
