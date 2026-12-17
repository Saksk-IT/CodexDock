use super::*;
use anyhow::{ensure, Context};

// Keep the full response in runs, including for older clients. Deleting an
// account removes its entry and, for the last member, the saved prompt too.
pub(super) fn init(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS test_batches (
            id INTEGER PRIMARY KEY, started INTEGER NOT NULL, label TEXT NOT NULL, prompt TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS test_entries (
            batch_id INTEGER NOT NULL REFERENCES test_batches(id),
            account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            position INTEGER NOT NULL, account_label TEXT NOT NULL,
            run_id INTEGER UNIQUE REFERENCES runs(id) ON DELETE CASCADE, succeeded INTEGER,
            PRIMARY KEY(batch_id, account_id)
        );
        CREATE INDEX IF NOT EXISTS test_entries_account ON test_entries(account_id);
        CREATE TRIGGER IF NOT EXISTS remove_empty_test AFTER DELETE ON test_entries
        WHEN NOT EXISTS (SELECT 1 FROM test_entries WHERE batch_id=OLD.batch_id)
        BEGIN DELETE FROM test_batches WHERE id=OLD.batch_id; END;",
    )?;
    Ok(())
}

pub struct TestSummary {
    pub id: i64,
    pub started: i64,
    pub label: String,
    // Legacy runs have no batch identity or saved prompt.
    pub prompt: Option<String>,
    pub accounts: String,
    pub total: usize,
    pub replied: usize,
}

impl Store {
    pub fn start_test(
        &mut self,
        model: &Model,
        targets: &[usize],
        label: &str,
        prompt: String,
    ) -> Result<TestBatch> {
        ensure!(!targets.is_empty(), "请先勾选测试账号");
        let started = now();
        let tx = self.0.transaction()?;
        tx.execute(
            "INSERT INTO test_batches(started,label,prompt) VALUES(?,?,?)",
            params![started, label, prompt],
        )?;
        let id = tx.last_insert_rowid();
        let mut rows = Vec::with_capacity(targets.len());
        for (position, &k) in targets.iter().enumerate() {
            let account_id = model.accounts[k].id.clone();
            let account = model.account_label(k);
            tx.execute(
                "INSERT INTO test_entries(batch_id,account_id,position,account_label) VALUES(?,?,?,?)",
                params![id, account_id, position, account],
            )?;
            rows.push(TestRow {
                ticket: None,
                account_id,
                account,
                outcome: None,
            });
        }
        tx.commit()?;
        Ok(TestBatch {
            id,
            started,
            label: label.into(),
            prompt,
            rows,
        })
    }

    pub fn record_test(&mut self, batch: i64, row: &TestRow) -> Result<()> {
        let outcome = row.outcome.as_ref().context("测试尚未完成")?;
        let failure;
        let text = match outcome {
            Ok(text) => text,
            Err(error) => {
                failure = format!("未完成 · {error}");
                &failure
            }
        };
        let tx = self.0.transaction()?;
        let inserted = tx.execute(
            "INSERT INTO runs(account_id,label,at,result)
             SELECT e.account_id,b.label,?,? FROM test_entries e JOIN test_batches b ON b.id=e.batch_id
             WHERE e.batch_id=? AND e.account_id=? AND e.run_id IS NULL",
            params![now(), text, batch, row.account_id],
        )?;
        ensure!(inserted == 1, "找不到待保存的测试记录");
        tx.execute(
            "UPDATE test_entries SET run_id=?,succeeded=? WHERE batch_id=? AND account_id=?",
            params![
                tx.last_insert_rowid(),
                outcome.is_ok(),
                batch,
                row.account_id
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    // Load only the summaries here. Two submissions with the same prompt or
    // timestamp are still distinct, even if their replies were interleaved.
    pub fn test_history(&self) -> Result<Vec<TestSummary>> {
        let mut stmt = self.0.prepare(
            "SELECT b.id,b.started,b.label,substr(b.prompt,1,100),
                    substr(group_concat(e.account_label,'、' ORDER BY e.position),1,120),
                    count(*),sum(coalesce(e.succeeded,0))
             FROM test_batches b JOIN test_entries e ON e.batch_id=b.id GROUP BY b.id
             UNION ALL
             SELECT r.id,coalesce(r.at,0),r.label,NULL,a.email,1,r.result NOT LIKE '未完成 · %'
             FROM runs r JOIN accounts a ON a.id=r.account_id
             WHERE r.label <> '提前唤醒' AND NOT EXISTS (SELECT 1 FROM test_entries WHERE run_id=r.id)
             ORDER BY 2 DESC,1 DESC",
        )?;
        let items = stmt.query_map([], |r| {
            Ok(TestSummary {
                id: r.get(0)?,
                started: r.get(1)?,
                label: r.get(2)?,
                prompt: r.get(3)?,
                accounts: r.get(4)?,
                total: r.get(5)?,
                replied: r.get(6)?,
            })
        })?;
        Ok(items.collect::<rusqlite::Result<_>>()?)
    }

    pub fn load_test(&self, item: &TestSummary) -> Result<TestBatch> {
        let (prompt, sql) = if item.prompt.is_some() {
            let prompt = self.0.query_row(
                "SELECT prompt FROM test_batches WHERE id=?",
                [item.id],
                |r| r.get(0),
            )?;
            (
                prompt,
                "SELECT e.account_id,e.account_label,e.succeeded,r.result
                      FROM test_entries e LEFT JOIN runs r ON r.id=e.run_id
                      WHERE e.batch_id=? ORDER BY e.position",
            )
        } else {
            (
                String::new(),
                "SELECT r.account_id,a.email,r.result NOT LIKE '未完成 · %',r.result
                 FROM runs r JOIN accounts a ON a.id=r.account_id
                 WHERE r.id=? AND r.label <> '提前唤醒'",
            )
        };
        let mut stmt = self.0.prepare(sql)?;
        let rows = stmt
            .query_map([item.id], |r| {
                let outcome = match r.get::<_, Option<bool>>(2)? {
                    Some(true) => Ok(r.get(3)?),
                    Some(false) => {
                        let msg: String = r.get(3)?;
                        Err(msg.strip_prefix("未完成 · ").unwrap_or(&msg).to_owned())
                    }
                    None => Err("测试中断，未保存回复".into()),
                };
                Ok(TestRow {
                    ticket: None,
                    account_id: r.get(0)?,
                    account: r.get(1)?,
                    outcome: Some(outcome),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        ensure!(!rows.is_empty(), "该测试记录已移除");
        Ok(TestBatch {
            id: item.id,
            started: item.started,
            label: item.label.clone(),
            prompt,
            rows,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{account, Sandbox};

    #[test]
    fn replay_keeps_each_submission_and_its_original_replies() -> Result<()> {
        let t = Sandbox::new();
        let mut db = Store::open(&t.0)?;
        let mut model = db.read()?;
        model.accounts = vec![account(0), account(1)];
        model.accounts[1].contact.alias = "原始名称".into();
        db.save(&model)?;
        let prompt = "相同的多行提示词\r\n".repeat(80);
        let long = format!("未完成 · 这是回复原文\n{}", "正文".repeat(2000));
        let mut first = db.start_test(&model, &[1, 0], "自定义测试", prompt.clone())?;
        first.rows[1].outcome = Some(Err("测试失败".into()));
        db.record_test(first.id, &first.rows[1])?;
        let mut second = db.start_test(&model, &[0], "自定义测试", prompt.clone())?;
        db.0.execute("UPDATE test_batches SET started=123", [])?;
        second.rows[0].outcome = Some(Ok("新回复".into()));
        db.record_test(second.id, &second.rows[0])?;
        first.rows[0].outcome = Some(Ok(long.clone()));
        db.record_test(first.id, &first.rows[0])?;
        assert!(db.record_test(first.id, &first.rows[0]).is_err());
        db.record(&model.accounts[0].id, "提前唤醒", "唤醒回复")?;
        model.accounts[1].contact.alias = "新名称".into();
        db.save(&model)?;
        drop(db);

        let db = Store::open(&t.0)?;
        let items = db.test_history()?;
        assert_eq!(items.len(), 2);
        assert_eq!(db.load_test(&items[0])?.rows[0].text(), "新回复");
        assert_eq!((items[1].total, items[1].replied), (2, 1));
        let replay = db.load_test(&items[1])?;
        assert_eq!(replay.prompt, prompt);
        assert_eq!(replay.rows[0].account, first.rows[0].account);
        assert_eq!(replay.rows[0].outcome, Some(Ok(long)));
        assert_eq!(replay.rows[1].outcome, Some(Err("测试失败".into())));
        model.accounts.swap(0, 1);
        assert_eq!(replay.account_index(&model, 1), Some(0));
        assert_eq!(replay.account_index(&model, 2), Some(1));
        Ok(())
    }

    #[test]
    fn interrupted_test_and_account_removal_keep_only_remaining_entries() -> Result<()> {
        let t = Sandbox::new();
        let mut db = Store::open(&t.0)?;
        let mut model = db.read()?;
        model.accounts = vec![account(0), account(1)];
        db.save(&model)?;
        let mut batch = db.start_test(&model, &[0, 1], "自定义测试", "ciallo".into())?;
        batch.rows[0].outcome = Some(Ok("你好".into()));
        db.record_test(batch.id, &batch.rows[0])?;
        drop(db);

        let mut db = Store::open(&t.0)?;
        let items = db.test_history()?;
        assert_eq!((items[0].total, items[0].replied), (2, 1));
        let replay = db.load_test(&items[0])?;
        assert!(replay.rows[1].text().contains("中断"));
        model.accounts.remove(0);
        db.save(&model)?;
        let items = db.test_history()?;
        assert_eq!((items[0].total, items[0].replied), (1, 0));
        assert_eq!(db.load_test(&items[0])?.account_index(&model, 1), Some(0));
        model.accounts.clear();
        db.save(&model)?;
        assert!(db.test_history()?.is_empty());
        assert!(!db.0.prepare("SELECT 1 FROM test_batches")?.exists([])?);
        Ok(())
    }
}
