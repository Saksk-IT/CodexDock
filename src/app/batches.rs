use super::*;
use launch::batch::{self, Stage};

pub(super) fn edit_batch_option(r: &mut Rule, key: &str, k: usize) {
    match key {
        "parallel" => {
            r.parallel = if k == 0 {
                r.parallel.saturating_sub(1).max(1)
            } else {
                codexdock_core::recovery::parallel(r.parallel.saturating_add(1))
            }
        }
        "serial" => r.serial_directory = !r.serial_directory,
        "interrupt" => r.allow_interrupt = !r.allow_interrupt,
        _ => {}
    }
}

impl App {
    pub(super) fn update_batch_activity(&mut self) -> bool {
        let Some(Popup::Batch(i)) = self.popup else {
            self.progress_watch = Default::default();
            return false;
        };
        let mut view = self.batch_view.lock().unwrap();
        let Some(unit) = self.data.units.get(i).filter(|u| view.watching(u)) else {
            self.progress_watch = Default::default();
            return view.clear_activity();
        };
        if unit.process_issue.is_some()
            || !launch::connected(unit)
            || self
                .operations
                .get(&unit.profile.id)
                .is_some_and(|op| op.failure().is_none() && op.batch_progress().is_none())
        {
            self.progress_watch = Default::default();
            return view.observe(None);
        }
        let rows = self
            .progress_watch
            .read(&self.quotas, &self.data, i, &self.root, &self.runtime);
        view.observe(rows)
    }

    pub(super) fn batch_settings(&mut self, key: &str, k: usize) -> Result<()> {
        let r = &mut self.batch_rule;
        match key {
            "parallel" | "serial" | "interrupt" => edit_batch_option(r, key, k),
            "includeAll" => r.excluded_projects.clear(),
            "saveBatch" => {
                let rule = r.clone();
                self.save_recovery_rule(self.scope, rule)?;
                self.dismiss();
                self.toast("已保存，自动换号将使用工作台推荐的可用账号");
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) fn load_logs(&mut self) -> Result<()> {
        let scope = self
            .log_filter
            .as_ref()
            .map(|s| s.0)
            .or_else(|| self.scope.map(|i| self.data.units[i].number));
        let mut entries = recovery::history(&self.root, scope)?;
        if let Some((_, prefix)) = &self.log_filter {
            entries.retain(|e| e.message.starts_with(prefix))
        } else if let Some(key) = self.log_run {
            entries.retain(|e| e.key() == key);
        } else if !self.log_details {
            entries = recovery::summaries(&entries);
        }
        self.recovery_log = entries;
        self.sheet = 0.;
        self.popup = Some(Popup::RecoveryLog);
        Ok(())
    }
    pub(super) fn show_batch(&mut self, i: usize, history: bool) -> Result<()> {
        let unit = self.data.units.get(i).context("实例已移除")?;
        let k = self.data.account(i).context("请先绑定账号")?;
        self.batch_view = if let Some(live) = self
            .operations
            .get(&unit.profile.id)
            .filter(|op| op.failure().is_none())
            .and_then(|op| op.live.as_ref())
        {
            live.clone()
        } else {
            let view = batch::live();
            let run = self.batch_run(
                i,
                k,
                view.clone(),
                Trace {
                    unit: unit.number,
                    ticket: 0,
                },
            );
            self.runtime.spawn_blocking(move || run.preview(history));
            view
        };
        self.popup = Some(Popup::Batch(i));
        self.sheet = 0.;
        Ok(())
    }
    pub(super) fn batch_action(&mut self, i: usize, key: &str, k: usize) -> Result<()> {
        match key {
            "batchLast" => return self.show_batch(i, true),
            "checkSession" => return self.show_batch(i, false),
            "resumeQueue" => return self.continue_batch(i),
            _ => {}
        }
        let unit = &self.data.units[i];
        let trace = Trace {
            unit: unit.number,
            ticket: 0,
        };
        let view = self.batch_view.clone();
        let mut v = view.lock().unwrap();
        let batch = v.batch;
        match key {
            "pauseBatch" | "pauseLive" | "resumeLive" if v.active && v.dispatching && !v.cancel => {
                v.paused = match key {
                    "pauseLive" => true,
                    "resumeLive" => false,
                    _ => !v.paused,
                };
                recovery!(
                    trace,
                    "batch",
                    "批次 {} · {}",
                    batch,
                    if v.paused {
                        "暂停派发"
                    } else {
                        "继续派发"
                    }
                );
            }
            "stopBatch" if v.active => {
                v.cancel = true;
                v.paused = false;
                recovery!(trace, "cancel", "批次 {} · 取消本批恢复", batch);
            }
            "stopRow" if v.active => {
                if let Some(r) = v.rows.get(k).filter(|r| v.can_stop(r)) {
                    let id = r.id;
                    recovery!(
                        trace,
                        "cancel",
                        "批次 {} · 项目 {} · 会话 {} · 用户请求停止",
                        batch,
                        r.project_no,
                        r.number
                    );
                    v.stop.insert(id);
                }
            }
            "openThread" => {
                let id = v.rows.get(k).context("会话已变化")?.id;
                let run = self.batch_run(
                    i,
                    self.data.account(i).context("请先绑定账号")?,
                    view.clone(),
                    trace,
                );
                drop(v);
                self.runtime.spawn_blocking(move || {
                    if run.open_thread(id).is_err() {
                        run.view.lock().unwrap().note = "无法打开原会话，请核对实例连接"
                    }
                });
            }
            "excludeProject" if v.done && !v.history => {
                let row = v.rows.get(k).context("会话已变化")?;
                let path = row.directory();
                let exclude = row.stage != Stage::Excluded;
                drop(v);
                self.check_unit(i)?;
                let rule = self.data.edit_rule(Some(i));
                if exclude {
                    rule.excluded_projects.push(path)
                } else {
                    rule.excluded_projects
                        .retain(|s| !s.eq_ignore_ascii_case(&path))
                }
                self.commit()?;
                self.recovery_settings(Some(i), "已更新项目排除范围");
                return self.show_batch(i, false);
            }
            "rowLog" | "projectLog" | "batchLog" if batch != 0 => {
                let mut prefix = format!("批次 {batch} · ");
                if key != "batchLog" {
                    let row = v.rows.get(k).context("会话已变化")?;
                    prefix += &format!("项目 {} · ", row.project_no);
                    if key == "rowLog" {
                        prefix += &format!("会话 {} · ", row.number)
                    }
                }
                self.log_filter = Some((unit.number, prefix));
                drop(v);
                self.load_logs()?;
            }
            _ => {}
        }
        Ok(())
    }
}
