//! Keep the current session usable on cancellation, wrong-account sign-in
//! and partial OAuth callbacks. The CLI owns PKCE and the loopback listener.
use super::{
    service,
    storage::{self, Options},
    transfer,
};
use anyhow::{ensure, Context, Result};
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

pub(super) fn authorize(cli: &Path, home: &Path, options: Options, input: Value) -> Result<Value> {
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
        "当前登录无法核对，请先退出原账号或新建实例"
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
    let mut user = service::run("authorize", cli, &pending.0, options, json!({}))?;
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
