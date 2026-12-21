//! Only fixed reason codes may leave the diagnostic classifier.
//! Preserve each log format's priority and previously stored codes.
type Rules = &'static [(&'static str, &'static [&'static str])];
const WINDOWS: Rules = &[
    (
        "timeout",
        &["超时", "timed out", "timeout", "deadline exceeded"],
    ),
    (
        "dns",
        &[
            "no such host",
            "lookup ",
            "resolve host",
            "dns lookup",
            "name resolution",
        ],
    ),
    ("refused", &["refused", "拒绝连接"]),
    (
        "reset",
        &["reset by peer", "forcibly closed", "eof", "broken pipe"],
    ),
    ("tls", &["tls", "certificate", "handshake", "x509", "证书"]),
    ("unreachable", &["unreachable", "no route", "无法连接"]),
    (
        "access_denied",
        &["permission denied", "access is denied", "拒绝访问"],
    ),
    (
        "auth",
        &[
            "http 401",
            "unauthorized",
            "需要重新授权",
            "登录已失效",
            "尚未登录",
        ],
    ),
    ("forbidden", &["http 403", "forbidden"]),
    (
        "rate_limited",
        &[
            "http 429",
            "too many requests",
            "usage limit",
            "usage_limit_exceeded",
            "rate_limit_exceeded",
        ],
    ),
    (
        "profile_busy",
        &["独立桌面已打开", "目录被占用", "后台进程仍在运行"],
    ),
    ("working_dir", &["项目目录不存在"]),
    (
        "process_unconfirmed",
        &[
            "未确认独立桌面",
            "未找到独立桌面",
            "未确认窗口归属",
            "未能核对实例目录",
        ],
    ),
    ("proxy_mismatch", &["代理设置与所选节点不一致"]),
    ("process_exit", &["进程已退出", "提前退出"]),
    ("package", &["商店包", "商店激活"]),
    ("core", &["mihomo", "代理启动"]),
    ("proxy", &["代理", "proxy"]),
    ("mismatch", &["不匹配", "不一致"]),
];
pub const RECOVERY_CODES: &[&str] = &[
    "bridge_incompatible",
    "bridge_disconnected",
    "quota_read_timeout",
    "quota_unavailable",
    "turn_running",
    "turn_waiting",
    "quota_error_verified",
    "other_thread_error",
    "turn_changed",
    "quit_rejected",
    "quit_timeout",
    "binding_changed",
    "desktop_not_ready",
    "dispatch_unconfirmed",
    "dispatch_deferred",
    "already_progressed",
    "confirmation_required",
    "no_spare",
    "storage_failed",
    "policy_changed",
];

/// A typed helper failure always wins over a localized legacy message.
fn recovery_reason(text: &str) -> Option<&'static str> {
    let (code, _) = text.strip_prefix('[')?.split_once(']')?;
    RECOVERY_CODES.iter().copied().find(|r| *r == code)
}

const MAC_JOURNAL: Rules = &[
    ("terminal_busy", &["终端或后台客户端", "终端客户端"]),
    ("desktop_pid_alive", &["pid "]),
    ("foreign_or_invalid_lock", &["其他主机", "占用标记格式"]),
    ("socket_without_owner", &["缺少对应进程"]),
    (
        "socket_unverified",
        &["通信路径", "通信端点", "通信仍有监听"],
    ),
    ("permission", &["权限", "无权", "不允许", "permission"]),
    (
        "recovery_active",
        &[
            "其他任务仍在运行",
            "其他桌面任务仍在运行",
            "正在运行或等待交互",
            "有会话正在执行或等待交互",
        ],
    ),
    (
        "recovery_changed",
        &["退出前会话或轮次已变化", "倒计时期间任务已变化"],
    ),
    ("recovery_unverified", &["无法确认所有会话已空闲"]),
    ("operation_busy", &["后台操作", "正在执行", "排队中"]),
    ("http_502", &["502"]),
    ("http_429", &["429"]),
    ("http_403", &["403"]),
    ("clipboard", &["剪贴板", "粘贴板", "复制"]),
    ("keychain", &["钥匙串"]),
    ("callback", &["回调"]),
    ("desktop_busy", &["桌面", "skydive"]),
    ("timeout", &["超时", "timed out"]),
    ("signature", &["签名", "摘要", "校验"]),
    ("offline", &["网络", "离线", "offline"]),
    ("proxy", &["代理", "节点"]),
    ("quota", &["额度"]),
    ("identity", &["身份", "登录已变化", "不匹配"]),
    ("login", &["授权", "登录"]),
    ("project", &["项目"]),
    ("session", &["会话"]),
    ("client", &["cli", "客户端"]),
    ("storage", &["目录", "文件"]),
    ("cancelled", &["取消"]),
    ("decode", &["解码", "格式"]),
];

fn classify(text: &str, rules: Rules, fallback: &'static str) -> &'static str {
    let text = text.to_ascii_lowercase();
    for &(name, patterns) in rules {
        if patterns.iter().any(|p| text.contains(p)) {
            return name;
        }
    }
    fallback
}

pub fn category(text: &str) -> &'static str {
    classify(text, WINDOWS, "other")
}

pub fn journal_category(text: &str) -> &'static str {
    recovery_reason(text).unwrap_or_else(|| classify(text, MAC_JOURNAL, "unknown"))
}

pub fn known_journal_reason(code: &str) -> bool {
    code == "unknown"
        || RECOVERY_CODES.contains(&code)
        || MAC_JOURNAL.iter().any(|&(name, _)| code == name)
}

#[test]
fn diagnostic_codes_are_fixed_and_keep_legacy_priorities() {
    for sensitive in [
        "private@example.invalid",
        "https://example.invalid/key?secret=redacted",
    ] {
        assert_eq!(category(sensitive), "other");
        assert_eq!(journal_category(sensitive), "unknown");
        assert!(!known_journal_reason(sensitive));
    }
    assert_eq!(category("TLS handshake error"), "tls");
    assert_eq!(category("代理设置与所选节点不一致"), "proxy_mismatch");
    assert_eq!(
        journal_category("桌面锁 PID 100 /private/path"),
        "desktop_pid_alive"
    );
    assert_eq!(journal_category("HTTP 429 授权"), "http_429");
    assert_eq!(
        journal_category("其他任务仍在运行，结束后再检查。"),
        "recovery_active"
    );
    assert_eq!(
        journal_category("原桌面仍有任务或状态不明，已暂缓换号"),
        "desktop_busy"
    );
    for &(code, _) in MAC_JOURNAL {
        assert!(known_journal_reason(code));
    }
    assert!(!known_journal_reason("pid 100"));
}
