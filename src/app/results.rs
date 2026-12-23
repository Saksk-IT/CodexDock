use super::*;

pub struct TestHistory {
    pub items: Vec<crate::store::TestSummary>,
    pub offset: f32,
}

impl App {
    pub(super) fn open_test(&mut self, library: bool) -> Result<()> {
        ensure!(!self.selected.is_empty(), "请先勾选要测智的账号");
        let targets = self.batch();
        ensure!(
            targets.len() == self.selected.len(),
            "可见账号已变化，请核对所选账号"
        );
        if library {
            ensure!(self.page == 1, "请从账号库发起");
            let mut draft = composer::TaskDraft::new()?;
            for i in targets {
                let account = &self.data.accounts[i];
                draft.library.push((account.id.clone(), account.active()));
                if account.active() {
                    draft.selected.insert(account.id.clone());
                }
            }
            ensure!(
                !draft.selected.is_empty(),
                "所选账号均未通过验证，请先授权或刷新验证"
            );
            self.ui.composer = Some(draft);
            self.popup = Some(Popup::NewTask);
            return Ok(());
        }
        let ids: Vec<_> = targets
            .into_iter()
            .map(|i| &self.data.accounts[i])
            .filter(|a| a.active())
            .map(|a| a.id.clone())
            .collect();
        ensure!(!ids.is_empty(), "所选账号均未通过验证，请先授权或刷新验证");
        let skipped = self.selected.len() - ids.len();
        let mut detail = format!(
            "将向 {} 个已验证账号各发送一次请求，会消耗额度。",
            ids.len()
        );
        if skipped > 0 {
            detail.push_str(&format!("跳过 {skipped} 个未验证账号。"));
        }
        let (action, title, prompt) = if self.custom_test {
            (("send", 0), "自定义提示词", DEFAULT_TEST_PROMPT)
        } else {
            (("send", 0), PELICAN_LABEL, PELICAN)
        };
        let mut form = Form::new(
            self.hwnd,
            &self.canvas,
            action,
            title,
            &detail,
            "确认发送",
            &[("*提示词", prompt.into())],
        )?;
        form.add_test_settings(self.hwnd, &self.canvas)?;
        form.test_accounts = ids;
        self.form = Some(form);
        Ok(())
    }

    pub(super) fn open_test_history(&mut self) -> Result<()> {
        let mut items = self.db.test_history()?;
        // Unfinished tests in this session will still open their live popup.
        items.retain(|item| {
            item.prompt.is_none()
                || !self
                    .test_batches
                    .iter()
                    .any(|b| b.id == item.id && b.summary().active())
        });
        self.test_history = Some(TestHistory { items, offset: 0. });
        self.popup = Some(Popup::TestHistory);
        Ok(())
    }

    pub(super) fn reopen_test(&mut self, k: usize) -> Result<()> {
        let history = self.test_history.as_mut().context("请先打开测试记录")?;
        let item = history.items.get(k).context("找不到测试记录")?;
        let batch = self.db.load_test(item)?;
        history.offset = self.sheet;
        self.test_batches.push(batch);
        self.open_results(self.test_batches.len() - 1);
        Ok(())
    }

    pub(super) fn send_messages(
        &mut self,
        targets: Vec<usize>,
        test: Option<TestSettings>,
        label: &'static str,
        prompt: String,
    ) -> Result<()> {
        let message = |text: &str| Job::Message {
            test: test.clone(),
            label: label.into(),
            prompt: text.into(),
        };
        if let Some(settings) = &test {
            let batch = self
                .db
                .start_test(&self.data, &targets, label, prompt, settings)?;
            let i = self.test_batches.len();
            // Preparing a profile can fail synchronously in pump().
            self.test_batches.push(batch);
            for k in 0..targets.len() {
                let batch = &mut self.test_batches[i];
                let row = &mut batch.rows[k];
                row.ticket = self
                    .tasks
                    .push(row.account_id.clone(), message(&batch.prompt));
                if row.ticket.is_none() {
                    // Never wait for a reply from a job rejected by the queue.
                    self.complete_row(i, k, Err("账号已有测试任务，未重复发送".into()));
                }
            }
        } else {
            for k in targets {
                self.tasks
                    .push(self.data.accounts[k].id.clone(), message(&prompt));
            }
        }
        self.pump();
        Ok(())
    }

    pub(super) fn finish_test(&mut self, ticket: u64, outcome: Result<String, String>) {
        for (i, batch) in self.test_batches.iter().enumerate() {
            if let Some(k) = batch.rows.iter().position(|row| row.ticket == Some(ticket)) {
                self.complete_row(i, k, outcome);
                break;
            }
        }
    }

    fn complete_row(&mut self, i: usize, k: usize, outcome: Result<String, String>) {
        let batch = &mut self.test_batches[i];
        let row = &mut batch.rows[k];
        row.completed = Some(now());
        row.outcome = Some(outcome);
        match self.db.record_test(batch.id, row) {
            Ok(()) => {
                self.tested.insert(row.account_id.clone());
            }
            Err(err) => self.toast(format!("测试记录保存失败 · {err}")),
        }
        if self.popup == Some(Popup::TestResults(i)) {
            if let Some(start) = self
                .previews
                .comparison
                .filter(|s| (*s..*s + 2).contains(&k))
            {
                self.previews
                    .compare(&self.test_batches[i], start, self.hwnd, &self.root);
            }
        }
    }

    pub(super) fn show_test_results(&mut self) -> bool {
        if self.test_batches.is_empty()
            || self.form.is_some()
            || self.canvas.pressed.is_some()
            || !matches!(self.popup, None | Some(Popup::Tasks(Kind::Test)))
        {
            return false;
        }
        let Some(i) = self
            .test_batches
            .iter()
            .position(|batch| !batch.summary().active())
        else {
            return false;
        };
        self.open_results(i);
        true
    }

    pub(super) fn open_results(&mut self, i: usize) {
        self.popup = Some(Popup::TestResults(i));
        self.sheet = 0.;
        self.previews = crate::preview::Previews::for_batch(&self.test_batches[i]);
        let batch = &self.test_batches[i];
        if batch.rows.len() > 1 || batch.summary().active() {
            self.previews.compare(batch, 0, self.hwnd, &self.root);
        } else if let Some(k) = self.previews.first() {
            self.select_preview(k);
        }
    }

    fn select_preview(&mut self, k: usize) {
        if self.previews.select(k, self.hwnd, &self.root).is_err() {
            self.preview_unavailable();
        }
    }

    pub(super) fn preview_unavailable(&mut self) {
        self.previews.list();
        self.toast("网页预览不可用，已显示原文。请检查 WebView2 运行时。");
    }

    pub(super) fn result_action(&mut self, i: usize, key: &str, k: usize) -> Result<()> {
        if key == "compareResults" {
            let batch = &self.test_batches[i];
            ensure!(k < batch.rows.len(), "批次账号已变化");
            self.previews.compare(batch, k, self.hwnd, &self.root);
            self.sheet = 0.;
            return Ok(());
        }
        if key == "previewResult" {
            if self.previews.comparison.is_some() {
                self.previews.list();
            }
            self.select_preview(k);
            return Ok(());
        }
        if key == "resultList" {
            self.previews.list();
            return Ok(());
        }
        let batch = &self.test_batches[i];
        if key == "flagResult" {
            let index = batch
                .account_index(&self.data, k)
                .context("找不到对应的测试账号")?;
            let marked = self.toggle_low_quality(index)?;
            self.toast(if marked {
                "已标记降智，已从自动候选中排除"
            } else {
                "已取消降智标记"
            });
            return Ok(());
        }
        let (title, detail, text) = if k == 0 {
            ("测试提示词", batch.label.as_str(), batch.prompt.as_str())
        } else {
            let row = batch.rows.get(k - 1).context("找不到测试结果")?;
            ensure!(row.outcome.is_some(), "正在等待账号回复");
            let title = if matches!(row.outcome, Some(Err(_))) {
                "失败原因"
            } else {
                "原始回复"
            };
            (title, row.account.as_str(), row.text())
        };
        match key {
            "copyResult" => {
                crate::auth::copy(self.hwnd, text)?;
                self.toast(format!("已复制{title}"));
            }
            "readResult" => {
                let mut form = Form::new(
                    self.hwnd,
                    &self.canvas,
                    ("view", k),
                    title,
                    detail,
                    "返回测试结果",
                    &[("*完整内容（只读）", text.into())],
                )?;
                if k != 0 {
                    form.show_reply(
                        &self.canvas,
                        text,
                        matches!(batch.rows[k - 1].outcome, Some(Err(_))),
                    );
                }
                self.form = Some(form);
            }
            _ => {}
        }
        Ok(())
    }
}
