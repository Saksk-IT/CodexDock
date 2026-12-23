//! Read an excerpt only on an explicit request from the workbench. No IPC,
//! subscriptions, message logging or saved copies of a conversation.
use super::*;
use codexdock_core::sessions::{recent_dialogue, Excerpt};
use std::io::{Read, Seek, SeekFrom};
use windows::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, FILE_NAME_NORMALIZED};

fn indexed(db: &Connection, t: &Thread) -> Result<PathBuf> {
    let (cwd,path):(String,String)=db.query_row("SELECT cwd,rollout_path FROM threads
        WHERE id=?1 AND updated_at=?2 AND archived=0 AND source='vscode' AND originator='Codex Desktop'
        AND (thread_source IS NULL OR thread_source='user') AND attached_thread_parent_id IS NULL
        AND agent_role IS NULL AND agent_nickname IS NULL AND model_provider='openai'",
        rusqlite::params![t.id.to_string(),t.updated],|r|Ok((r.get(0)?,r.get(1)?)))?;
    ensure!(Path::new(&cwd) == t.directory, "会话项目已变化");
    Ok(path.into())
}

fn excerpt(home: &Path, path: &Path, t: &Thread) -> Result<Vec<Excerpt>> {
    let root = home.canonicalize()?.join("sessions");
    let end = format!("-{}.jsonl", t.id);
    let owned = |p: &Path| {
        p.starts_with(&root)
            && p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.starts_with("rollout-") && n.ends_with(&end))
    };
    ensure!(
        path.is_absolute()
            && (path.starts_with(home.join("sessions")) || path.starts_with(&root))
            && !path
                .components()
                .any(|c| c == std::path::Component::ParentDir)
            && owned(&path.canonicalize()?),
        "记录位置无效"
    );
    let mut file = std::fs::File::open(path)?;
    let mut name = vec![0u16; 32768];
    let n = unsafe {
        GetFinalPathNameByHandleW(
            HANDLE(file.as_raw_handle()),
            &mut name,
            FILE_NAME_NORMALIZED,
        )
    } as usize;
    ensure!(
        n > 0 && n < name.len() && owned(Path::new(&String::from_utf16(&name[..n])?)),
        "记录位置已变化"
    );
    use windows::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe {
        GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info)?;
    }
    let meta = file.metadata()?;
    ensure!(meta.is_file() && info.nNumberOfLinks == 1, "会话记录不可用");
    let len = meta.len();
    let mut header = vec![0; len.min(128 * 1024) as usize];
    file.read_exact(&mut header)?;
    let first = header.split(|b| *b == b'\n').next().context("记录为空")?;
    let data: Value = serde_json::from_slice(first)?;
    ensure!(
        data["type"] == "session_meta"
            && data["payload"]["id"] == t.id.to_string()
            && data["payload"]["cwd"]
                .as_str()
                .is_some_and(|s| Path::new(s) == t.directory),
        "会话标识已变化"
    );
    let offset = len.saturating_sub(1024 * 1024);
    file.seek(SeekFrom::Start(offset))?;
    let mut tail = vec![0; (len - offset) as usize];
    file.read_exact(&mut tail)?;
    let start = if offset == 0 {
        0
    } else {
        tail.iter()
            .position(|b| *b == b'\n')
            .context("没有完整记录")?
            + 1
    };
    let end = tail
        .iter()
        .rposition(|b| *b == b'\n')
        .context("会话仍在写入")?
        + 1;
    Ok(recent_dialogue(&tail[start..end]))
}

pub(crate) fn read_dialogue(
    unit: &Unit,
    account: &Account,
    root: &Path,
    t: &Thread,
) -> Result<Vec<Excerpt>> {
    authenticated(unit, account, root)?;
    let home = unit.home(root);
    let db = state::history(&home).context("无法读取会话索引")?;
    db.busy_timeout(Duration::from_millis(200))?;
    let path = indexed(&db, t)?;
    let messages = excerpt(&home, &path, t)?;
    ensure!(indexed(&db, t)? == path, "会话索引已变化");
    authenticated(unit, account, root)?;
    Ok(messages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn validates_index_file_location_metadata_and_complete_records() {
        let sandbox = crate::tests::Sandbox::new();
        let home = &sandbox.0;
        let folder = home.join("sessions");
        fs::create_dir_all(&folder).unwrap();
        let t = Thread {
            id: Uuid::new_v4(),
            turn: None,
            title: "example".into(),
            project: "project".into(),
            directory: home.join("example"),
            updated: 1,
            status: Status::Unknown,
        };
        let path = folder.join(format!("rollout-test-{}.jsonl", t.id));
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE threads(id,cwd,rollout_path,updated_at,archived,source,originator,thread_source,attached_thread_parent_id,agent_role,agent_nickname,model_provider)").unwrap();
        db.execute("INSERT INTO threads VALUES (?,?,?,1,0,'vscode','Codex Desktop','user',NULL,NULL,NULL,'openai')",
            rusqlite::params![t.id.to_string(),t.directory.to_str(),path.to_str()]).unwrap();
        assert_eq!(indexed(&db, &t).unwrap(), path);
        db.execute("UPDATE threads SET archived=1", []).unwrap();
        assert!(indexed(&db, &t).is_err());
        db.execute("UPDATE threads SET archived=0, updated_at=2", [])
            .unwrap();
        assert!(indexed(&db, &t).is_err());
        let header = |id| json!({"type":"session_meta","payload":{"id":id,"cwd":t.directory}});
        fs::write(&path, format!("{}\n", header(Uuid::new_v4()))).unwrap();
        assert!(excerpt(home, &path, &t).is_err());
        let msg = json!({"type":"event_msg","payload":{"type":"user_message","message":"hello"}});
        fs::write(&path, format!("{}\n{msg}\n{msg}", header(t.id))).unwrap();
        assert_eq!(excerpt(home, &path, &t).unwrap().len(), 1);
        let elsewhere = home.join(path.file_name().unwrap());
        fs::hard_link(&path, &elsewhere).unwrap();
        assert!(excerpt(home, &elsewhere, &t).is_err());
        assert!(excerpt(home, &path, &t).is_err());
    }
}
