//! Keep the current session usable on cancellation, wrong-account sign-in
//! and partial OAuth callbacks. Each window owns a separate verifier and
//! temporary home. Only the loopback listener is shared by the native UI.
#[path = "../auth/callback.rs"]
mod callback;
#[path = "../auth/oauth.rs"]
mod oauth;
use super::{
    service,
    storage::{self, Options},
    transfer,
};
use anyhow::{ensure, Context, Result};
use callback::Entry;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

struct Pending(PathBuf);
impl Drop for Pending {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn browser_login(home: &Path, options: &Options, port: u64) -> Result<()> {
    use std::io::{BufRead, Read, Write};
    use zeroize::Zeroizing;
    ensure!(matches!(port, 1455 | 1457), "无效的本机授权端口");
    let redirect = format!("http://127.0.0.1:{port}/auth/callback");
    let verifier = oauth::random()?;
    let entry = oauth::entry(&redirect, &verifier)?;
    println!("{}", json!({"browser":entry.url.as_str()}));
    std::io::stdout().flush()?;

    // The GUI sends one validated callback via this attempt's private pipe.
    // EOF cancels the operation. Never echo the URL or raw endpoint errors.
    let mut poll = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: poll points to one initialized descriptor for the lifetime of the call.
    ensure!(
        unsafe { libc::poll(&mut poll, 1, 300_000) } == 1,
        "授权超时，请重试"
    );
    let mut line = Zeroizing::new(String::new());
    let size = std::io::stdin().lock().take(16_386).read_line(&mut line)?;
    ensure!(
        size > 0 && size < 16_386 && line.ends_with('\n'),
        "授权已取消或回调过长"
    );
    let callback = entry.callback(&line)?;
    let code = callback.code.context("授权已取消或失败")?;
    let proxy = match options.background_route() {
        "" => None,
        "direct" => Some("direct".to_owned()),
        route => Some(format!("http://{}", super::settings::endpoint(route)?)),
    };
    let tokens = oauth::exchange(proxy.as_deref(), &redirect, &verifier, &code)?;
    // A cancelled exchange must never reach the live profile.
    // SAFETY: the descriptor is still valid and no other reader has started.
    ensure!(unsafe { libc::poll(&mut poll, 1, 0) } == 0, "授权已取消");
    let mut auth = super::records::info(&tokens)?
        .auth
        .context("未收到完整的登录信息")?;
    auth["last_refresh"] = json!(chrono::Utc::now().to_rfc3339());
    storage::write_private(&home.join("auth.json"), &serde_json::to_vec(&auth)?, 0o600)
}

pub(super) fn authorize(
    cli: &Path,
    home: &Path,
    options: Options,
    input: Value,
    user_dir: &Path,
    target_id: Uuid,
) -> Result<Value> {
    let email = input["email"].as_str().unwrap_or("").trim().to_lowercase();
    ensure!(
        email.len() <= 320 && (email.is_empty() || email.contains('@')),
        "请核对登录邮箱"
    );
    let target = home.join("auth.json");
    storage::check_file(&target)?;
    let prior = transfer::binding(home)?;
    ensure!(
        !target.try_exists()? || prior.is_some(),
        "当前登录无法核对，请先确认原账号"
    );
    if let Some(existing) = &prior {
        ensure!(
            email.is_empty() || email == existing.identity.0,
            "重新授权仅限原账号，请核对邮箱"
        );
    }
    let dir = home.join(format!(".login-{}", Uuid::new_v4()));
    storage::private_dir(&dir)?;
    let pending = Pending(dir);
    storage::write_private(
        &pending.0.join("config.toml"),
        b"cli_auth_credentials_store = \"file\"\n",
        0o600,
    )?;
    let action = if let Some(port) = input["callbackPort"].as_u64() {
        browser_login(&pending.0, &options, port)?;
        "account"
    } else {
        "authorize"
    };
    let mut user = service::run(action, cli, &pending.0, options, json!({}))?;
    let proof = transfer::binding(&pending.0)?.context("未能确认文件登录，已保留原登录")?;
    ensure!(
        input["expectedKey"].is_null()
            || input["expectedKey"] == super::catalog::identity_key(&proof.identity),
        "工作区不匹配，未覆盖登录"
    );
    ensure!(
        user["binding"] == proof.stamp && (email.is_empty() || proof.identity.0 == email),
        "授权账号与预期邮箱不符，未保存登录"
    );
    // Lock the catalog only for the final check and write. The browser may
    // have been open for minutes and another profile may now own this login.
    let store = storage::Store::open(user_dir)?;
    ensure!(
        store.home(target_id) == home && !store.profile(target_id)?.options.archived,
        "授权期间绑定或归档状态发生变化，请重新选择账号"
    );
    let key = super::catalog::identity_key(&proof.identity);
    for row in &store.accounts {
        if row.key.as_ref() == Some(&key) && store.home(row.id) != home {
            ensure!(
                row.owner.is_none()
                    && !store.own_home(row).join("auth.json").try_exists()?
                    && !row.options.archived,
                "该账号已在账号库中，请从账号库绑定或先解除原绑定"
            );
        }
    }
    if let Ok(row) = store.account(target_id) {
        ensure!(
            row.email
                .as_ref()
                .is_none_or(|mail| mail == &proof.identity.0)
                && row.key.as_ref().is_none_or(|old| old == &key),
            "账号资料已变化，请重新授权"
        );
    }
    if let Some(existing) = prior {
        ensure!(
            existing.identity == proof.identity,
            "登录账号或工作区不符，已保留原登录"
        );
        ensure!(
            transfer::binding(home)?.is_some_and(|v| v.stamp == existing.stamp),
            "原登录已变更，已停止保存"
        );
    } else {
        ensure!(!target.try_exists()?, "此实例刚刚完成了其他登录，未覆盖");
    }
    storage::check_file(&target)?;
    let data = fs::read(pending.0.join("auth.json"))?;
    storage::write_private(&target, &data, 0o600)?;
    user["binding"] = json!(transfer::binding(home)?.context("请重新刷新账号")?.stamp);
    Ok(user)
}
