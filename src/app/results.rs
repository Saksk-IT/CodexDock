use super::*;

/// One confirmed test. Tickets keep replies paired with the original selection
/// even when another batch finishes first or the page changes.
pub struct TestBatch {
    pub label: &'static str,
    pub prompt: String,
    pub rows: Vec<TestRow>,
}

pub struct TestRow {
    ticket: u64,
    account_id: String,
    pub account: String,
    pub outcome: Option<Result<String, String>>,
}

impl TestBatch {
    // Action 0 belongs to the prompt. Account positions can change while testing.
    pub fn account_index(&self, model: &Model, action: usize) -> Option<usize> {
        let row = self.rows.get(action.checked_sub(1)?)?;
        model.accounts.iter().position(|a| a.id == row.account_id)
    }
}

impl TestRow {
    pub fn text(&self) -> &str {
        match &self.outcome {
            Some(Ok(text) | Err(text)) => text,
            None => "",
        }
    }
}

impl App {
    pub(super) fn send_messages(
        &mut self,
        targets: Vec<usize>,
        wake: bool,
        label: &'static str,
        prompt: String,
    ) {
        let mut rows = Vec::new();
        for k in targets {
            let job = Job::Message {
                wake,
                label: label.into(),
                prompt: prompt.clone(),
            };
            let id = self.data.accounts[k].id.clone();
            if let Some(ticket) = self.tasks.push(id, job) {
                if !wake {
                    rows.push(TestRow {
                        ticket,
                        account_id: self.data.accounts[k].id.clone(),
                        account: self.data.account_label(k),
                        outcome: None,
                    });
                }
            }
        }
        // Preparing a profile can fail synchronously in pump().
        if !rows.is_empty() {
            self.test_batches.push(TestBatch {
                label,
                prompt,
                rows,
            });
        }
        self.pump();
    }

    pub(super) fn finish_test(&mut self, ticket: u64, outcome: Result<String, String>) {
        if let Some(row) = self
            .test_batches
            .iter_mut()
            .flat_map(|batch| &mut batch.rows)
            .find(|row| row.ticket == ticket)
        {
            row.outcome = Some(outcome);
        }
    }

    pub(super) fn show_test_results(&mut self) -> bool {
        if self.test_batches.is_empty()
            || self.form.is_some()
            || self.operating()
            || self.canvas.pressed.is_some()
            || !matches!(self.popup, None | Some(Popup::Tasks(Kind::Test)))
        {
            return false;
        }
        let Some(i) = self
            .test_batches
            .iter()
            .position(|batch| batch.rows.iter().all(|row| row.outcome.is_some()))
        else {
            return false;
        };
        self.popup = Some(Popup::TestResults(i));
        self.sheet = 0.;
        true
    }

    pub(super) fn result_action(&mut self, i: usize, key: &str, k: usize) -> Result<()> {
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
            ("测试提示词", batch.label, batch.prompt.as_str())
        } else {
            let row = batch.rows.get(k - 1).context("找不到测试结果")?;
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
                self.form = Some(Form::new(
                    self.hwnd,
                    &self.canvas,
                    ("view", k),
                    title,
                    detail,
                    "返回测试结果",
                    &[("*完整内容（只读）", text.into())],
                )?);
            }
            _ => {}
        }
        Ok(())
    }
}
