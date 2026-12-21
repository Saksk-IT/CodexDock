//! Codex Desktop can reload the base workspace policy after a switch, even
//! between the read-only scan and the final claim. Keep the full policy as
//! the primary proof and allow only the exact generated subset recorded here.
use super::*;
use std::io::{Read, Seek, SeekFrom};

pub(super) fn digest(model: Option<&str>, approval: &str, profile: &Value) -> Result<String> {
    let bytes = serde_json::to_vec(&(model, approval, profile))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn write(path: &Path) -> Value {
    json!({"path":{"type":"path","path":path},"access":"write"})
}

const PROTECTED: [&str; 4] = [".git", ".agents", ".codex", ".aws"];

fn guards(root: &Path) -> [Value; 4] {
    PROTECTED.map(|name| {
        json!({"path":{"type":"path","path":root.join(name)},
               "access":"read","missing_path_behavior":"skip"})
    })
}

// Match a complete group of rules, never all descendants of a directory.
// Keep any additional entries and the order of all retained rules intact.
fn generated(entries: &[Value], root: &Path) -> bool {
    entries.contains(&write(root)) && guards(root).iter().all(|guard| entries.contains(guard))
}

// Only recognize the dated folders used for desktop chats. An ordinary
// project nested under another workspace can have independent permissions.
fn chat_workspace(cwd: &Path) -> Option<&Path> {
    let parent = cwd.parent()?;
    let date = parent.file_name()?.to_str()?;
    if date.len() != 10 || chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_err() {
        return None;
    }
    parent.parent()
}

// The retained ancestor must not make a protected directory writable.
pub(super) fn guards_intact(cwd: &Path) -> bool {
    chat_workspace(cwd).is_none()
        || PROTECTED.iter().all(|name| {
            cwd.join(name)
                .symlink_metadata()
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        })
}

fn visualization(path: &Path, home: &Path, id: Uuid) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let Ok(date) = parent.strip_prefix(home.join("visualizations")) else {
        return false;
    };
    let Some(date) = date.to_str() else {
        return false;
    };
    date.len() == 10
        && chrono::NaiveDate::parse_from_str(date, "%Y/%m/%d").is_ok()
        && path == parent.join(id.to_string())
}

pub(super) fn after_close(profile: &Value, home: &Path, cwd: &str, id: Uuid) -> Option<Value> {
    if profile["type"] != "managed"
        || profile["file_system"]["type"] != "restricted"
        || profile["network"] != "restricted"
    {
        return None;
    }
    let cwd = Path::new(cwd);
    let entries = profile["file_system"]["entries"].as_array()?;
    let mut roots = Vec::new();
    // The ordinary workspace root must remain. Never remove the project's
    // only write grant, or infer a grant from a sibling with a similar name.
    if generated(entries, cwd) && chat_workspace(cwd).is_some_and(|p| generated(entries, p)) {
        roots.push(cwd);
    }
    let mut visuals = entries
        .iter()
        .filter_map(|e| e.pointer("/path/path")?.as_str())
        .map(Path::new)
        .filter(|p| visualization(p, home, id));
    if let Some(path) = visuals.next() {
        if visuals.next().is_some() || !generated(entries, path) {
            return None;
        }
        roots.push(path);
    }
    if roots.is_empty() {
        return None;
    }
    let mut reduced = profile.clone();
    let rules = reduced["file_system"]["entries"].as_array_mut()?;
    for root in roots {
        for rule in std::iter::once(write(root)).chain(guards(root)) {
            let pos = rules.iter().position(|e| e == &rule)?;
            rules.remove(pos);
            if rules.contains(&rule) {
                return None;
            }
        }
    }
    Some(reduced)
}

// Old .stop files have no alternate hash. Only consult the original, already
// validated rollout on a mismatch. Read a bounded tail, use the last turn's
// structured context, and require the old receipt to authenticate it as well.
pub(super) fn legacy_context(home: &Path, raw: &Value, live: &Value) -> Option<String> {
    let id = Uuid::parse_str(raw["id"].as_str()?).ok()?;
    let cwd = raw["cwd"].as_str()?;
    let approval = live["approval"].as_str()?;
    let model = live["model"].as_str().or_else(|| raw["model"].as_str())?;
    let mut file = std::fs::File::open(raw["path"].as_str()?).ok()?;
    let len = file.metadata().ok()?.len();
    let offset = len.saturating_sub(2 * 1024 * 1024);
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = vec![0; (len - offset) as usize];
    file.read_exact(&mut bytes).ok()?;
    if !bytes.ends_with(b"\n") || file.metadata().ok()?.len() != len {
        return None;
    }
    let mut lines = bytes.split(|b| *b == b'\n');
    if offset != 0 {
        lines.next();
    }
    for line in lines.rev().filter(|l| !l.is_empty()) {
        let record: Value = serde_json::from_slice(line).ok()?;
        if record["type"] != "turn_context" {
            continue;
        }
        let turn = &record["payload"];
        if turn["turn_id"] != raw["turn"]
            || turn["cwd"] != cwd
            || turn["model"] != model
            || turn["approval_policy"] != approval
        {
            return None;
        }
        let profile = &turn["permission_profile"];
        let reduced = after_close(profile, home, cwd, id)?;
        if live["context"] != digest(Some(model), approval, &reduced).ok()? {
            return None;
        }
        return digest(Some(model), approval, profile).ok();
    }
    None
}
