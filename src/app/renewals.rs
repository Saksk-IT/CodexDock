//! Sign expired accounts in again without a visible window. The order, limits
//! and retry rules are in codexdock-core. This adapter owns the attempts.
use super::*;
use crate::auth::Credentials;
use crate::model::Workspace;
use codexdock_core::renewal::{Finished, Outcome, Source, Summary};
use workbench::Record;

const SCAN: i64 = 10;

/// A login attempt that ended before its worker returned a result.
pub(super) struct Ended {
    pub id: String,
    pub refused: bool,
    pub message: String,
}

pub(super) fn outcome(err: &anyhow::Error) -> Outcome {
    let text = err.to_string();
    if text.contains("不匹配") || text.contains("已存在") {
        Outcome::Refused
    } else {
        Outcome::Failed
    }
}

fn complete(a: &Account) -> bool {
    Credentials::load(a).is_ok_and(|c| c.password().is_some() && c.code(now()).is_some())
}

impl App {
    fn renewal_now(&self) -> i64 {
        #[cfg(test)]
        return now() + self.renewal_skew;
        #[cfg(not(test))]
        now()
    }
    /// Accounts that can start now. A running instance still uses its login.
    fn renewable(&self, k: usize) -> bool {
        let a = &self.data.accounts[k];
        !self.renewals.contains(&a.id)
            && !self.tasks.busy(&a.id)
            && self
                .authorizations
                .get(&a.id)
                .is_none_or(|auth| auth.label().is_none())
            && self.login_ready(k).is_ok()
            && complete(a)
    }

    pub(super) fn renewal_sheet(&mut self) -> Result<()> {
        let chosen = !self.selected.is_empty();
        let mut ids = if chosen {
            self.selected.iter().copied().collect::<Vec<_>>()
        } else {
            (0..self.data.accounts.len()).collect()
        };
        ids.sort_unstable();
        ids.retain(|&k| match self.data.accounts[k].access {
            Access::Reauthorize => true,
            Access::Pending => chosen,
            _ => false,
        });
        ensure!(
            !ids.is_empty(),
            if chosen {
                "所选账号都不需要重新授权"
            } else {
                "没有需要重新授权的账号"
            }
        );
        let total = ids.len();
        ids.retain(|&k| self.renewable(k));
        ensure!(
            !ids.is_empty(),
            "这些账号缺少密码或 2FA，或正在使用，无法自动授权"
        );
        let skipped = total - ids.len();
        let parallel = self.data.auto_verify.parallel();
        let info = format!(
            "同时进行 {parallel} 个。填写本机保存的密码和 2FA，并确认允许 Codex 访问。{}",
            if skipped > 0 {
                format!("跳过 {skipped} 个资料不全或正在使用的账号。")
            } else {
                "需要你操作的账号会跳过并列出原因。".into()
            }
        );
        self.prompt(
            "批量授权",
            &format!("在后台重新授权 {} 个账号，不弹出浏览器。", ids.len()),
            &info,
            "guard",
            "开始授权",
            ("applyRenew", 0),
        );
        self.inspector.ids = ids
            .into_iter()
            .map(|k| {
                let a = &self.data.accounts[k];
                (a.id.clone(), a.workspace.clone())
            })
            .collect();
        Ok(())
    }

    pub(super) fn apply_renewals(&mut self, ids: Vec<(String, Workspace)>) -> Result<()> {
        if self.renewals.progress().is_none() {
            self.renewal_reasons.clear();
        }
        let mut n = 0;
        for (id, _) in ids {
            if let Ok(k) = self.login_index(&id) {
                n += usize::from(self.renewable(k) && self.renewals.add(&id, Source::Batch));
            }
        }
        ensure!(n > 0, "所选账号已变化，请重新选择");
        self.selected.clear();
        self.toast(format!("已加入 {n} 个账号，在后台授权"));
        Ok(())
    }

    pub(super) fn stop_renewals(&mut self, source: Source) {
        for id in self.renewals.stop(source, self.renewal_now()) {
            self.drop_attempt(&id);
            // Switching it on again asks for the interrupted attempt. An
            // account stopped in a batch must not restart by itself.
            if source == Source::Automatic {
                if let Some(a) = self.data.accounts.iter_mut().find(|a| a.id == id) {
                    a.renewal.get_or_insert_default().at = 0;
                }
            }
        }
        if let Err(e) = self.commit() {
            self.toast(e);
        }
    }

    fn drop_attempt(&mut self, id: &str) {
        self.tasks.cancel_login(id);
        if let Some(mut auth) = self.authorizations.remove(id) {
            auth.login.cancel();
        }
    }

    fn queue_expired(&mut self, t: i64) {
        if !self.data.auto_verify.renew_login {
            return;
        }
        for k in 0..self.data.accounts.len() {
            let a = &self.data.accounts[k];
            if a.access == Access::Reauthorize
                && a.renewal.unwrap_or_default().allows(t)
                && self.renewable(k)
            {
                let id = a.id.clone();
                self.renewals.add(&id, Source::Automatic);
            }
        }
    }

    fn begin_renewal(&mut self, id: &str, t: i64) -> Result<()> {
        let k = self.login_index(id)?;
        ensure!(!self.tasks.busy(id), "此账号已有任务正在进行");
        self.login_ready(k)?;
        // Count the attempt before any request, so a crash cannot repeat it.
        let a = &mut self.data.accounts[k];
        a.renewal.get_or_insert_default().at = t;
        self.commit()?;
        self.start_hidden_login(k)
    }

    pub(super) fn poll_renewals(&mut self, ended: Vec<Ended>) -> bool {
        let t = self.renewal_now();
        let mut changed = !ended.is_empty();
        for end in ended {
            let result = if end.refused {
                Outcome::Refused
            } else {
                Outcome::Failed
            };
            self.end_renewal(&end.id, result, &end.message);
        }
        let running = self
            .renewals
            .running()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        for id in running {
            let Some(auth) = self.authorizations.get(&id) else {
                // The account was deleted or its attempt was cancelled.
                self.release_renewal(&id);
                changed = true;
                continue;
            };
            let pause = auth.login.pause();
            if self.renewals.needs_user(&id, pause.is_some(), t) {
                if let Some(pause) = pause {
                    let message = auth.login.reason().unwrap_or_default();
                    diagnostic!("renewal.pause", reason = pause.code());
                    self.end_renewal(&id, pause.outcome(), &message);
                    changed = true;
                }
            }
        }
        if t - self.renewal_scan >= SCAN || t < self.renewal_scan {
            self.renewal_scan = t;
            self.queue_expired(t);
        }
        while let Some((id, source)) = self.renewals.start(self.data.auto_verify.parallel(), t) {
            changed = true;
            // The account may have recovered or been taken over while waiting.
            let expired = self.login_index(&id).is_ok_and(|k| {
                let access = &self.data.accounts[k].access;
                *access == Access::Reauthorize
                    || source == Source::Batch && *access == Access::Pending
            });
            if !expired {
                self.release_renewal(&id);
            } else if let Err(e) = self.begin_renewal(&id, t) {
                self.end_renewal(&id, outcome(&e), &e.to_string());
            }
        }
        changed
    }

    pub(super) fn end_renewal(&mut self, id: &str, result: Outcome, message: &str) {
        let t = self.renewal_now();
        if !self.renewals.is_running(id) {
            return; // The worker and its page can both report the same end.
        }
        self.drop_attempt(id);
        let mut who = String::new();
        if let Some(a) = self.data.accounts.iter_mut().find(|a| a.id == id) {
            who = a.contact.email.clone();
            a.renewal.get_or_insert_default().record(result, t);
            if result != Outcome::Done {
                a.issue = message.into();
            }
        }
        if let Err(e) = self.commit() {
            self.toast(e);
        }
        let kind = match result {
            Outcome::Done => "done",
            Outcome::Manual => "manual",
            Outcome::Refused => "refused",
            Outcome::Failed => "failed",
        };
        diagnostic!("renewal.end", result = kind);
        let done = result == Outcome::Done;
        self.ui.completed.insert(
            0,
            Record {
                stamp: t,
                title: Kind::Login.title().into(),
                who: who.clone(),
                state: if done { "已完成" } else { "失败" },
                message: if done {
                    "已在后台重新授权".into()
                } else {
                    message.into()
                },
            },
        );
        self.ui.completed.truncate(100);
        let Some(end) = self.renewals.finish(id, result, t) else {
            return;
        };
        if end.source == Source::Batch && !done {
            // Count by kind. The quoted page text differs between accounts.
            let kind = message.split('：').next().unwrap_or(message);
            match self.renewal_reasons.iter_mut().find(|(r, _)| r == kind) {
                Some((_, n)) => *n += 1,
                None => self.renewal_reasons.push((kind.into(), 1)),
            }
        }
        if end.source == Source::Automatic {
            self.toast(if done {
                format!("{who} 已自动重新授权")
            } else {
                format!("{who} 自动授权未完成 · {message}")
            });
        }
        self.finish_batch(end);
    }

    /// Leave an account to the user without judging the attempt.
    pub(super) fn release_renewal(&mut self, id: &str) {
        if let Some(end) = self.renewals.release(id, self.renewal_now()) {
            self.finish_batch(end);
        }
    }

    fn finish_batch(&mut self, end: Finished) {
        let Some(Summary {
            total,
            done,
            manual,
            failed,
        }) = end.summary
        else {
            return;
        };
        if total == 0 {
            return;
        }
        let line = format!("共 {total} 个，成功 {done} 个，需手动 {manual} 个，失败 {failed} 个。");
        if self.popup.is_some() || self.form.is_some() || self.ui.tour.is_some() {
            self.toast(format!("批量授权结束，{line}"));
            return;
        }
        let info = if done == total {
            "登录身份均已核对，正在刷新额度。".into()
        } else {
            self.renewal_reasons
                .sort_by_key(|(_, n)| std::cmp::Reverse(*n));
            let mut list = self
                .renewal_reasons
                .iter()
                .take(3)
                .map(|(reason, n)| format!("{reason} {n} 个"))
                .collect::<Vec<_>>()
                .join("、");
            if self.renewal_reasons.len() > 3 {
                list.push('等');
            }
            format!("{list}。每个账号的原因见账号库和任务记录。")
        };
        self.prompt(
            "批量授权结束",
            &line,
            &info,
            "guard",
            "查看任务记录",
            ("nav", workbench::TASKS),
        );
    }
}
