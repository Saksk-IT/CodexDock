//! Metadata only. Login credentials never appear in this catalog.
use super::{records::email_address, settings::Options};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, path::PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Instance {
    pub id: Uuid,
    pub name: String,
    pub project: Option<PathBuf>,
    #[serde(default)]
    pub options: Options,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct AccountRecord {
    #[serde(flatten)]
    pub profile: Instance,
    pub email: Option<String>,
    pub key: Option<String>,
    #[serde(default)]
    pub legacy_home: bool,
    // The live auth file, including rotations by official clients, is authoritative.
    #[serde(skip)]
    pub owner: Option<Uuid>,
}

impl std::ops::Deref for AccountRecord {
    type Target = Instance;
    fn deref(&self) -> &Instance {
        &self.profile
    }
}

pub(super) fn identity_key((email, workspace): &(String, String)) -> String {
    format!(
        "{:x}",
        Sha256::digest(format!("{}\0{}", email.to_lowercase(), workspace))
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Catalog {
    pub schema: u8,
    pub accounts: Vec<AccountRecord>,
    pub instances: Vec<Instance>,
}

impl Catalog {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema == 2, "账号库版本不兼容，已保留原文件");
        let mut ids = HashSet::new();
        ensure!(
            self.instances.iter().all(|i| ids.insert(i.id))
                && self
                    .accounts
                    .iter()
                    .all(|a| a.project.is_none() && ids.insert(a.id)),
            "账号或实例编号重复，已保留原文件"
        );
        Ok(())
    }

    pub fn migrate(
        legacy: Vec<Instance>,
        mut inspect: impl FnMut(&Instance) -> Result<(bool, Option<(String, String)>)>,
    ) -> Result<Self> {
        let mut result = Self {
            schema: 2,
            accounts: vec![],
            instances: vec![],
        };
        for profile in legacy {
            let (unused, identity) = inspect(&profile)?;
            let email = email_address(&profile.name).ok();
            // Keep any used project, desktop, session or custom directory in its original role.
            if unused && profile.project.is_none() && (email.is_some() || identity.is_some()) {
                result.accounts.push(AccountRecord {
                    email: identity.as_ref().map(|pair| pair.0.clone()).or(email),
                    key: identity.as_ref().map(identity_key),
                    profile,
                    legacy_home: true,
                    owner: None,
                });
            } else {
                result.instances.push(profile);
            }
        }
        result.validate()?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(name: &str) -> Instance {
        Instance {
            id: Uuid::new_v4(),
            name: name.into(),
            project: None,
            options: Options::default(),
        }
    }
    #[test]
    fn existing_projects_and_used_homes_stay_instances_while_accounts_leave_sidebar() -> Result<()>
    {
        let mut project = row("work@example.invalid");
        project.project = Some("/example".into());
        let used = row("used@example.invalid");
        let mut pending = row("pending@example.invalid");
        pending.options.tags.push("team".into());
        let before = pending.id;
        let data = Catalog::migrate(
            vec![
                row("codex"),
                row("codex 2"),
                project,
                used.clone(),
                pending,
                row("alias"),
            ],
            |i| {
                Ok((
                    i.id != used.id,
                    (i.name == "alias")
                        .then(|| ("user@example.invalid".into(), "workspace".into())),
                ))
            },
        )?;
        assert_eq!(data.instances.len(), 4);
        assert_eq!(data.accounts.len(), 2);
        assert_eq!(data.accounts[0].id, before);
        assert!(data.accounts[0].legacy_home);
        assert_eq!(data.accounts[0].options.tags, ["team"]);
        assert_eq!(
            data.accounts[1].email.as_deref(),
            Some("user@example.invalid")
        );
        assert!(data.accounts[1].owner.is_none());
        assert_ne!(
            data.accounts[1].key,
            Some(identity_key(&(
                "user@example.invalid".into(),
                "other".into()
            )))
        );
        Ok(())
    }
    #[test]
    fn never_accept_ambiguous_ids_or_future_schema() {
        let i = row("demo");
        assert!(Catalog::migrate(vec![i.clone(), i], |_| Ok((true, None))).is_err());
        let data: Catalog =
            serde_json::from_str(r#"{"schema":3,"instances":[],"accounts":[]}"#).unwrap();
        assert!(data.validate().is_err());
    }
}
