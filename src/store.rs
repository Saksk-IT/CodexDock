use crate::model::*;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::{collections::HashSet, path::Path};

mod binding;
mod history;
pub use history::TestSummary;
pub struct Store(Connection);
impl Store {
    pub fn open(root: &Path) -> Result<Self> {
        std::fs::create_dir_all(root)?;
        let mut db = Connection::open(root.join("codexdock.sqlite3"))?;
        // v0.1 used global UNIQUE(email) and UNIQUE(uid). Rebuild just that table
        // in one transaction without cascading deletes to existing runs or units.
        const ACCOUNTS: &str = "CREATE TABLE IF NOT EXISTS accounts (
          id TEXT PRIMARY KEY, email TEXT COLLATE NOCASE NOT NULL, uid TEXT,
          workspace TEXT NOT NULL, data TEXT NOT NULL,
          UNIQUE(email,workspace), UNIQUE(uid,workspace));";
        db.execute_batch(ACCOUNTS)?;
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('accounts') WHERE name='workspace')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            db.execute_batch("PRAGMA foreign_keys=OFF")?;
            let tx = db.transaction()?;
            tx.execute_batch(&ACCOUNTS.replace("accounts (", "accounts_new ("))?;
            tx.execute(
                "INSERT INTO accounts_new(rowid,id,email,uid,workspace,data)
                SELECT rowid,id,email,uid,?,data FROM accounts",
                [serde_json::to_string(&Workspace::default())?],
            )?;
            tx.execute_batch("DROP TABLE accounts; ALTER TABLE accounts_new RENAME TO accounts;")?;
            anyhow::ensure!(
                !tx.prepare("PRAGMA foreign_key_check")?.exists([])?,
                "账号库关联检查失败，已取消升级"
            );
            tx.commit()?;
        }
        db.execute_batch("PRAGMA foreign_keys=ON;
          CREATE TABLE IF NOT EXISTS settings (name TEXT PRIMARY KEY, data TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS units (id TEXT PRIMARY KEY, num INTEGER UNIQUE NOT NULL, account_id TEXT UNIQUE REFERENCES accounts(id) ON DELETE RESTRICT, data TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS runs (id INTEGER PRIMARY KEY, account_id TEXT, label TEXT NOT NULL, at INTEGER, result TEXT NOT NULL, FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE);")?;
        history::init(&db)?;
        let mut store = Self(db);
        if !store.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE name='prefs')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            store.save(&Model::fresh())?;
        }
        store.recover_binding(root)?;
        if store.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM units WHERE json_extract(data, '$.profile.userDataDir') = id)",
            [], |r| r.get::<_, bool>(0),
        )? {
            let upgraded = store.read()?;
            store.save(&upgraded)?;
        }
        Ok(store)
    }
    pub fn read(&self) -> Result<Model> {
        let mut m: Model = serde_json::from_str(&self.0.query_row(
            "SELECT data FROM settings WHERE name='prefs'",
            [],
            |r| r.get::<_, String>(0),
        )?)?;
        if let Some(raw) = self
            .0
            .query_row(
                "SELECT data FROM settings WHERE name='proxy-nodes'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            m.proxies = serde_json::from_str(&raw)?;
        }
        let mut a = self.0.prepare("SELECT data FROM accounts ORDER BY rowid")?;
        for s in a.query_map([], |r| r.get::<_, String>(0))? {
            m.accounts.push(serde_json::from_str(&s?)?)
        }
        let mut u = self.0.prepare("SELECT data FROM units ORDER BY rowid")?;
        for s in u.query_map([], |r| r.get::<_, String>(0))? {
            let mut unit: Unit = serde_json::from_str(&s?)?;
            unit.adopt_legacy_home();
            m.units.push(unit);
        }
        m.validate()?;
        Ok(m)
    }
    pub fn save(&mut self, m: &Model) -> Result<()> {
        self.persist(m, false)
    }
    pub fn save_proxies(&self, nodes: &[crate::proxy::Route]) -> Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO settings VALUES('proxy-nodes',?)",
            [serde_json::to_string(nodes)?],
        )?;
        Ok(())
    }
    fn persist(&mut self, m: &Model, finish_binding: bool) -> Result<()> {
        m.validate()?;
        let tx = self.0.transaction()?;
        tx.execute("DELETE FROM units", [])?;
        let ids = serde_json::to_string(&m.accounts.iter().map(|a| &a.id).collect::<Vec<_>>())?;
        tx.execute(
            "DELETE FROM accounts WHERE id NOT IN (SELECT value FROM json_each(?))",
            [ids],
        )?;
        for a in &m.accounts {
            tx.execute("INSERT INTO accounts(id,email,uid,workspace,data) VALUES(?,?,?,?,?)
              ON CONFLICT(id) DO UPDATE SET email=excluded.email,uid=excluded.uid,workspace=excluded.workspace,data=excluded.data",
              params![a.id,a.contact.email,a.uid,serde_json::to_string(&a.workspace)?,serde_json::to_string(a)?])?;
        }
        for u in &m.units {
            tx.execute(
                "INSERT INTO units VALUES(?,?,?,?)",
                params![u.profile.id, u.number, u.bound(), serde_json::to_string(u)?],
            )?;
        }
        let prefs = Model {
            global: m.global.clone(),
            refresh: m.refresh,
            running_refresh: Some(m.running_interval()),
            auto_verify: m.auto_verify,
            taskbar_quota: m.taskbar_quota,
            taskbar_sessions: m.taskbar_sessions,
            desktop_checks: m.desktop_checks,
            updates: m.updates.clone(),
            ..Model::default()
        };
        tx.execute(
            "INSERT OR REPLACE INTO settings VALUES('prefs',?)",
            [serde_json::to_string(&prefs)?],
        )?;
        if finish_binding {
            tx.execute("DELETE FROM settings WHERE name='binding-undo'", [])?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn record(&self, id: &str, label: &str, reply: &str) -> Result<()> {
        self.0.execute(
            "INSERT INTO runs(account_id,label,at,result) VALUES(?,?,?,?)",
            params![id, label, now(), reply],
        )?;
        Ok(())
    }
    pub fn wake_history(&self) -> Result<String> {
        let mut stmt=self.0.prepare("SELECT a.email, r.label, r.at, r.result FROM runs r JOIN accounts a ON r.account_id=a.id WHERE r.label='提前唤醒' ORDER BY r.id DESC LIMIT 50")?;
        let mut rows = stmt.query([])?;
        let mut text = String::new();
        while let Some(row) = rows.next()? {
            let stamp = crate::view::date(Some(row.get::<_, i64>(2)?));
            let reply = row.get::<_, String>(3)?;
            text.push_str(&format!(
                "{}    {}    {}\r\n{}\r\n\r\n",
                row.get::<_, String>(0)?,
                stamp,
                row.get::<_, String>(1)?,
                reply.chars().take(1400).collect::<String>()
            ));
        }
        if text.is_empty() {
            text.push_str("暂无记录")
        }
        Ok(text)
    }
    pub fn tested_accounts(&self) -> Result<HashSet<String>> {
        let mut stmt = self.0.prepare(
            "SELECT DISTINCT account_id FROM runs WHERE label <> '提前唤醒' AND account_id IS NOT NULL",
        )?;
        let ids = stmt.query_map([], |r| r.get(0))?;
        Ok(ids.collect::<rusqlite::Result<_>>()?)
    }
    #[cfg(test)]
    pub fn last(&self, id: &str, wake: bool) -> Result<Option<(String, i64, String)>> {
        Ok(self
            .0
            .query_row(
                "SELECT label,at,result FROM runs WHERE account_id=? AND (label='提前唤醒')=? ORDER BY id DESC LIMIT 1",
                params![id, wake],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?)
    }
}

impl Store {
    pub fn recent_wakes(&self) -> Result<Vec<(i64, String, String, String)>> {
        let mut q=self.0.prepare("SELECT r.at,r.label,a.email,r.result FROM runs r JOIN accounts a ON a.id=r.account_id WHERE r.label='提前唤醒' ORDER BY r.id DESC LIMIT 100")?;
        let rows = q.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
