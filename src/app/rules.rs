//! Stage changes while the native sheet is open. Do not update the scheduler
//! or the instance scope until the user confirms the whole rule.
use super::*;

pub struct RuleDraft {
    pub scope: Option<usize>,
    id: Option<String>,
    pub inherit: bool,
    pub rule: Rule,
    pub confirmed: bool,
}

impl RuleDraft {
    pub fn mode(&self) -> usize {
        if self.inherit {
            0
        } else if self.rule.auto_resume {
            if self.rule.multi {
                4
            } else {
                3
            }
        } else if self.rule.quota_alert {
            2
        } else {
            1
        }
    }
    pub fn needs_consent(&self, model: &Model) -> bool {
        if self.inherit {
            model.global.auto_resume
        } else {
            self.rule.auto_resume
        }
    }
}

pub(super) fn validate_automatic(rule: &Rule) -> Result<()> {
    ensure!(!rule.prompt.trim().is_empty(), "请先填写续跑提示词");
    ensure!(
        (0..100).contains(&rule.hourly) && (0..100).contains(&rule.weekly),
        "请先将两项阈值设为 100% 以下，否则没有可用的备用账号"
    );
    Ok(())
}

pub(super) fn limits(v: &[String], automatic: bool) -> Result<(i32, i32)> {
    let hourly = v[0].parse().context("5 小时阈值应为整数")?;
    let weekly = v[1].parse().context("周阈值应为整数")?;
    let max = if automatic { 99 } else { 100 };
    ensure!(
        (0..=max).contains(&hourly) && (0..=max).contains(&weekly),
        "阈值应在 0 到 {max} 之间"
    );
    Ok((hourly, weekly))
}

impl App {
    pub(super) fn open_rule(&mut self, k: usize) -> Result<()> {
        let scope = k.checked_sub(1);
        ensure!(k <= self.data.units.len(), "实例已变化");
        let mut rule = self.data.scoped_rule(scope).clone();
        rule.parallel = codexdock_core::recovery::parallel(rule.parallel);
        self.ui.rule_edit = Some(RuleDraft {
            scope,
            id: scope.map(|i| self.data.units[i].profile.id.clone()),
            inherit: scope.is_some_and(|i| self.data.units[i].custom.is_none()),
            rule,
            confirmed: false,
        });
        self.popup = Some(Popup::RuleEditor);
        self.sheet = 0.;
        Ok(())
    }

    pub(super) fn edit_rule_field(&mut self, key: &str, v: &[String]) -> Result<()> {
        ensure!(self.popup == Some(Popup::RuleEditor), "请重新打开规则窗口");
        let draft = self.ui.rule_edit.as_mut().context("请重新打开规则窗口")?;
        if key == "draftPrompt" {
            ensure!(!v[0].trim().is_empty(), "续跑提示词不能为空");
            draft.rule.prompt.clone_from(&v[0]);
        } else {
            (draft.rule.hourly, draft.rule.weekly) = limits(v, draft.rule.auto_resume)?;
        }
        draft.confirmed = false;
        Ok(())
    }

    pub(super) fn edit_rule_dialog(&mut self, key: &'static str, k: usize) -> Result<()> {
        let draft = self.ui.rule_edit.as_mut().context("请重新打开规则窗口")?;
        let scope = draft.scope;
        if let Some(i) = scope {
            ensure!(
                self.data
                    .units
                    .get(i)
                    .is_some_and(|u| Some(&u.profile.id) == draft.id.as_ref()),
                "实例已变化，请重新打开设置"
            );
        }
        match key {
            "copyRulePrompt" => {
                let rule = if draft.inherit {
                    &self.data.global
                } else {
                    &draft.rule
                };
                crate::auth::copy(self.hwnd, &rule.prompt)?;
                self.toast("已复制续跑提示词");
            }
            "includeAll" if draft.mode() == 4 => {
                draft.rule.excluded_projects.clear();
                draft.confirmed = false;
            }
            "draftMode" if k <= 4 && (k > 0 || scope.is_some()) => {
                draft.inherit = k == 0;
                draft.rule.auto_resume = k >= 3;
                draft.rule.multi = k == 4;
                draft.rule.quota_alert = k == 2;
                draft.confirmed = false;
            }
            "draftLimit" | "draftPrompt" if !draft.inherit => {
                let rule = &draft.rule;
                let (title, info, items) = if key == "draftPrompt" {
                    (
                        "续跑提示词",
                        "请避免填写账号或密钥。应用后仍需确认并保存恢复规则。",
                        vec![("*提示词", rule.prompt.clone())],
                    )
                } else {
                    ("触发条件","任一项达到或低于阈值时触发。填 0 表示用完才触发。备用账号两项都需要高于阈值。", vec![("5 小时剩余（%）",rule.hourly.to_string()),("周额度剩余（%）",rule.weekly.to_string())])
                };
                self.form = Some(Form::new(
                    self.hwnd,
                    &self.canvas,
                    (key, 0),
                    title,
                    info,
                    "应用到草稿",
                    &items,
                )?);
            }
            "parallel" | "serial" | "interrupt" if draft.mode() == 4 => {
                super::batches::edit_batch_option(&mut draft.rule, key, k);
                draft.confirmed = false;
            }
            "ruleConsent" => draft.confirmed = !draft.confirmed,
            "saveRule" => {
                ensure!(
                    !draft.needs_consent(&self.data) || draft.confirmed,
                    "请先确认恢复授权"
                );
                if draft.inherit {
                    let i = scope.context("请先选择实例")?;
                    if self.data.global.auto_resume {
                        validate_automatic(&self.data.global)?;
                        ensure!(
                            !self.data.global.multi
                                || self.data.units[i].profile.launch_mode
                                    == InstanceLaunchMode::App,
                            "CLI 实例仍使用单会话恢复"
                        );
                    }
                    self.submit(("inherit", i), Vec::new())?;
                } else {
                    let rule = draft.rule.clone();
                    self.save_recovery_rule(scope, rule)?;
                }
                self.dismiss();
                self.toast("已保存恢复规则");
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn save_recovery_rule(&mut self, scope: Option<usize>, rule: Rule) -> Result<()> {
        if rule.auto_resume {
            validate_automatic(&rule)?;
        }
        if rule.auto_resume && rule.multi {
            ensure!(
                scope.is_none_or(
                    |i| self.data.units[i].profile.launch_mode == InstanceLaunchMode::App
                ),
                "CLI 实例仍使用单会话恢复"
            );
            if scope.is_none() && !self.data.global.multi {
                for unit in &mut self.data.units {
                    if unit.profile.launch_mode == InstanceLaunchMode::Cli && unit.custom.is_none()
                    {
                        unit.custom = Some(self.data.global.clone());
                        unit.recovery_check = RecoveryCheck::Idle;
                    }
                }
            }
        }
        let action = if rule.auto_resume && rule.multi {
            "已确认跨项目多会话恢复"
        } else if rule.auto_resume {
            "已开启自动换号并续跑"
        } else {
            "处理方式已更改"
        };
        *self.data.edit_rule(scope) = rule;
        self.commit()?;
        self.recovery_settings(scope, action);
        Ok(())
    }
}
