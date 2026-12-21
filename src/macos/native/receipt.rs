//! Only a confirmed exit can create evidence for the interrupted-turn path.
//! Store hashes, never the prompt, account details or project paths.
use super::*;
use codexdock_core::recovery::continuity::StopWindow;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Receipt {
    id: Uuid,
    source: String,
    turns: HashSet<String>,
    // Keyed by the complete target fingerprint after a known desktop
    // restart. Values are the original policy hashes, never paths or grants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after_close: Option<HashMap<String, String>>,
    pub(super) stop: StopWindow,
}

fn fingerprint(row: &Value) -> Result<String> {
    let values = [
        "id",
        "turn",
        "cwd",
        "project",
        "desktopContext",
        "policyContext",
    ]
    .map(|key| row[key].as_str().context(CHANGED))
    .into_iter()
    .collect::<Result<Vec<_>>>()?;
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&values)?)
    ))
}

impl Receipt {
    pub(super) fn prepare(home: &Path, input: &Value, selected: &[Value]) -> Result<Option<Self>> {
        let turns: HashSet<_> = selected
            .iter()
            .filter(|r| r["running"] == true)
            .map(fingerprint)
            .collect::<Result<_>>()?;
        if turns.is_empty() {
            ensure!(input["switchID"].is_null(), CHANGED);
            return Ok(None);
        }
        let id = serde_json::from_value::<Uuid>(input["switchID"].clone()).context(CHANGED)?;
        ensure!(
            !marker_dir(home)?.join(format!("{id}.stop")).try_exists()?,
            CHANGED
        );
        Ok(Some(Self {
            id,
            turns,
            after_close: Some(HashMap::new()),
            source: input["loginKey"].as_str().context(CHANGED)?.to_owned(),
            stop: StopWindow { start: 0, end: 0 },
        }))
    }

    pub(super) fn confirm(mut self, home: &Path, end: i64) -> Result<()> {
        self.stop.end = end;
        ensure!(self.stop.valid(), CHANGED);
        let dir = marker_dir(home)?;
        let path = dir.join(format!("{}.stop", self.id));
        ensure!(!path.try_exists()?, CHANGED);
        storage::write_private(&path, &serde_json::to_vec(&self)?, 0o600)?;
        std::fs::File::open(dir)?.sync_all()?;
        Ok(())
    }

    pub(super) fn load(session: &Session<'_>) -> Result<Self> {
        let id =
            serde_json::from_value::<Uuid>(session.input["switchID"].clone()).context(CHANGED)?;
        let path = marker_dir(session.home)?.join(format!("{id}.stop"));
        storage::check_file(&path)?;
        let data = std::fs::read(path).context(CHANGED)?;
        let receipt: Self = serde_json::from_slice(&data).context(CHANGED)?;
        ensure!(
            receipt.id == id
                && receipt.stop.valid()
                && receipt.source != catalog::identity_key(&session.proof.identity),
            CHANGED
        );
        Ok(receipt)
    }

    pub(super) fn pin(&mut self, current: &Value) -> Result<()> {
        let Some(reduced) = current["afterClose"].as_str() else {
            return Ok(());
        };
        ensure!(self.turns.contains(&fingerprint(current)?), POLICY_CHANGED);
        let mut expected = current.clone();
        expected["policyContext"] = json!(reduced);
        self.after_close.as_mut().context(CHANGED)?.insert(
            fingerprint(&expected)?,
            current["policyContext"]
                .as_str()
                .context(CHANGED)?
                .to_owned(),
        );
        Ok(())
    }

    // Return the original pinned hash to the queue. The actual sandbox and
    // approval used for dispatch always come from the fresh desktop read.
    pub(super) fn verify(
        &self,
        home: &Path,
        raw: &Value,
        inspected: &mut Value,
        live: &Value,
    ) -> Result<bool> {
        inspected["policyContext"] = live["context"].clone();
        if !self.stop.owns(raw) {
            return Ok(false);
        }
        let key = fingerprint(inspected)?;
        if self.turns.contains(&key) {
            return Ok(true);
        }
        ensure!(
            restart::guards_intact(Path::new(raw["cwd"].as_str().context(CHANGED)?)),
            POLICY_CHANGED
        );
        let original = match &self.after_close {
            Some(known) => known.get(&key).cloned(),
            None => restart::legacy_context(home, raw, live),
        }
        .context(POLICY_CHANGED)?;
        inspected["policyContext"] = json!(original);
        ensure!(
            self.turns.contains(&fingerprint(inspected)?),
            POLICY_CHANGED
        );
        Ok(true)
    }
}
