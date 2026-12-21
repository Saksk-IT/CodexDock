//! Collect old portable executables left by earlier updaters, including the
//! last update installed by a pre-0.4.10 client. Never run a backup.
use super::{fs, Path, PathBuf, Version, VERSION};
use codexdock_core::release::Package;
use std::os::windows::fs::MetadataExt;
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, MoveFileExW, VerQueryValueW,
        FILE_ATTRIBUTE_REPARSE_POINT, MOVEFILE_COPY_ALLOWED, MOVEFILE_WRITE_THROUGH,
    },
};

pub(super) fn directory(root: &Path) -> PathBuf {
    root.join("backups").join("updates")
}

fn previous_version<'a>(name: &'a str, current: &Version) -> Option<&'a str> {
    let (version, id) = name
        .strip_prefix("CodexDock-")?
        .strip_suffix(".bak")?
        .split_once('-')?;
    let parsed = Version::parse(version).ok()?;
    let uuid = uuid::Uuid::parse_str(id).ok()?;
    (parsed < *current
        && parsed.build.is_empty()
        && uuid.get_version_num() == 4
        && uuid.to_string() == id)
        .then_some(version)
}

// Require the version metadata embedded by build.rs as well as the filename.
// Look up only the three fixed fields and bound all reads to the version block.
fn our_binary(path: &Path, version: &str) -> bool {
    let name = HSTRING::from(path);
    let size = unsafe { GetFileVersionInfoSizeW(&name, None) };
    if !(1..=1024 * 1024).contains(&size) {
        return false;
    }
    let mut data = vec![0u16; (size as usize).div_ceil(2)];
    if unsafe { GetFileVersionInfoW(&name, 0, size, data.as_mut_ptr().cast()) }.is_err() {
        return false;
    }
    let matches = |field: PCWSTR, expected: &str| {
        let mut ptr = std::ptr::null_mut();
        let mut len = 0;
        if !unsafe { VerQueryValueW(data.as_ptr().cast(), field, &mut ptr, &mut len) }.as_bool() {
            return false;
        }
        let Some(offset) = ptr.addr().checked_sub(data.as_ptr().addr()) else {
            return false;
        };
        if offset % 2 != 0 {
            return false;
        }
        data.get(offset / 2..)
            .and_then(|rest| rest.get(..len as usize))
            .is_some_and(|text| {
                text.strip_suffix(&[0])
                    .unwrap_or(text)
                    .iter()
                    .copied()
                    .eq(expected.encode_utf16())
            })
    };
    matches(w!(r"\StringFileInfo\040904B0\ProductName"), "CodexDock")
        && matches(
            w!(r"\StringFileInfo\040904B0\OriginalFilename"),
            "CodexDock.exe",
        )
        && matches(w!(r"\StringFileInfo\040904B0\ProductVersion"), version)
}

pub(super) fn collect(
    folder: &Path,
    archive: &Path,
    current: &Version,
) -> std::io::Result<(usize, usize)> {
    let (mut moved, mut failed) = (0, 0);
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(version) = name.to_str().and_then(|s| previous_version(s, current)) else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file()
            || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
            || meta.len() > Package::Windows.max_bytes()
            || !our_binary(&path, version)
        {
            continue;
        }
        fs::create_dir_all(archive)?;
        // No REPLACE_EXISTING. If a destination exists, leave both files intact.
        let dest = archive.join(&name);
        if unsafe {
            MoveFileExW(
                &HSTRING::from(path.as_path()),
                &HSTRING::from(dest.as_path()),
                MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH,
            )
        }
        .is_ok()
            && !path.exists()
        {
            moved += 1;
        } else {
            failed += 1;
        }
    }
    Ok((moved, failed))
}

pub fn archive_previous(root: &Path) {
    let archive = directory(root);
    let _ = std::thread::Builder::new()
        .name("update-backups".into())
        .spawn(move || {
            let Ok(exe) = std::env::current_exe() else {
                return;
            };
            let Some(folder) = exe.parent() else { return };
            let Ok(current) = Version::parse(VERSION) else {
                return;
            };
            match collect(folder, &archive, &current) {
                Ok((0, 0)) => {}
                Ok((moved, failed)) => {
                    diagnostic!("update.backups", moved = moved, failed = failed)
                }
                Err(_) => diagnostic!("update.backups_error"),
            }
        });
}
