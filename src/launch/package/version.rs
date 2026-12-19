//! Store build numbers have four numeric parts. Neither the Electron file
//! version nor the release channel's three-part display version is comparable.
use super::*;
use std::{
    fmt,
    os::windows::io::{FromRawHandle, OwnedHandle},
};
use windows::{
    core::w,
    Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
};

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct Build(pub [u16; 4]);

impl Build {
    pub fn parse(value: &str) -> Option<Self> {
        let mut parts = value.split('.');
        let mut build = [0; 4];
        for n in &mut build {
            let part = parts.next()?;
            if !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *n = part.parse().ok()?;
        }
        parts.next().is_none().then_some(Self(build))
    }

    pub(super) fn package(full: &str) -> Option<Self> {
        let mut fields = full.split('_');
        let name = fields.next()?;
        let version = fields.next()?;
        let arch = fields.next()?;
        let _resource = fields.next()?;
        let publisher = fields.next()?;
        if fields.next().is_some()
            || arch.is_empty()
            || !format!("{name}_{publisher}").eq_ignore_ascii_case(FAMILY)
        {
            return None;
        }
        Self::parse(version)
    }

    // Staged on this PC does not imply registered for this Windows user.
    pub fn staged(self) -> bool {
        let full = HSTRING::from(format!("OpenAI.Codex_{self}_x64__2p2nqsd0c76g0"));
        package_string(|n, p| unsafe { GetStagedPackagePathByFullName(&full, n, p) }).is_ok()
    }
}

impl fmt::Display for Build {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d] = self.0;
        write!(f, "{a}.{b}.{c}.{d}")
    }
}

pub fn registered_build() -> Result<Option<Build>> {
    Ok(installed()?.map(|(build, _)| build))
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum Running {
    Store(Build),
    File(Build),
}

// Custom, unpackaged desktops can only report their EXE file version. Do
// not suggest a Microsoft Store upgrade by comparing it with a package build.
fn file_version(path: &Path) -> Option<Build> {
    use std::ptr;
    let name = HSTRING::from(path);
    let size = unsafe { GetFileVersionInfoSizeW(&name, None) };
    if !(1..=1024 * 1024).contains(&size) {
        return None;
    }
    let mut data = vec![0u32; (size as usize).div_ceil(4)];
    let mut block = ptr::null_mut();
    let mut len = 0;
    unsafe {
        GetFileVersionInfoW(&name, 0, size, data.as_mut_ptr().cast()).ok()?;
        VerQueryValueW(data.as_ptr().cast(), w!(r"\"), &mut block, &mut len)
            .ok()
            .ok()?;
    }
    let offset = block.addr().checked_sub(data.as_ptr().addr())?;
    if offset % 4 != 0 || len < 16 {
        return None;
    }
    // First four DWORDs of VS_FIXEDFILEINFO, within the returned buffer.
    let fields = data.get(offset / 4..)?.get(..4)?;
    let [0xfeef04bd, _, ms, ls] = *fields else {
        return None;
    };
    Some(Build([
        (ms >> 16) as u16,
        ms as u16,
        (ls >> 16) as u16,
        ls as u16,
    ]))
}

pub fn running(pid: u32, created: u64) -> Option<Running> {
    let handle = unsafe {
        OwnedHandle::from_raw_handle(
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
            .ok()?
            .0,
        )
    };
    let h = HANDLE(handle.as_raw_handle());
    if created == 0 || birth(h).ok()? != created {
        return None;
    }
    let mut no_package = false;
    let full = package_string(|n, p| {
        let code = unsafe { GetPackageFullName(h, n, p) };
        no_package = code == APPMODEL_ERROR_NO_PACKAGE;
        code
    });
    let result = if no_package {
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .ok()?;
        }
        let path = PathBuf::from(String::from_utf16(buf.get(..len as usize)?).ok()?);
        if store_path(&path) {
            return None;
        }
        Running::File(file_version(&path)?)
    } else {
        Running::Store(Build::package(&full.ok()?)?)
    };
    (unsafe { WaitForSingleObject(h, 0) } == WAIT_TIMEOUT).then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_build_checks_identity_and_all_four_numeric_components() {
        let name = "OpenAI.Codex_26.1215.5372.0_x64__2p2nqsd0c76g0";
        let version = Build::package(name).unwrap();
        assert_eq!(version.to_string(), "26.1215.5372.0");
        assert!(version > Build::parse("26.1215.999.99").unwrap());
        assert!(version < Build::parse("26.1215.5372.1").unwrap());
        for invalid in [
            "26.1215.41732",
            "0.0.1.2.3",
            "1.65536.0.0",
            "1.-1.2.3",
            "1.2.+3.4",
            "1.2..4",
        ] {
            assert!(Build::parse(invalid).is_none());
        }
        assert!(Build::package(&name.replace("OpenAI.Codex", "Other")).is_none());
        assert!(Build::package(&name.replace("2p2nqsd0c76g0", "other")).is_none());
    }

    #[test]
    fn unpackaged_file_version_is_read_from_fixed_metadata() {
        let path =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/kernel32.dll");
        assert!(file_version(&path).is_some_and(|v| v.0[0] > 0));
        assert!(file_version(&path.with_extension("missing")).is_none());
    }

    #[test]
    fn stale_receipt_never_uses_the_registered_build() {
        let this = unsafe { GetCurrentProcess() };
        let created = birth(this).unwrap();
        assert_eq!(running(std::process::id(), created + 1), None);
        assert_eq!(running(std::process::id(), 0), None);
    }

    #[test]
    #[ignore = "read-only check against locally running Store desktops"]
    fn live_store_versions() {
        let registered = registered_build().unwrap().unwrap();
        assert!(registered.staged());
        let root = installed_root().unwrap().unwrap();
        assert!(super::super::registered(&root).unwrap().exe.is_file());
        let version = Build::parse(&std::env::var("CODEXDOCK_TEST_BUILD").unwrap()).unwrap();
        assert_eq!(registered, version);
        for pid in std::env::var("CODEXDOCK_TEST_DESKTOP_PIDS")
            .unwrap()
            .split(',')
        {
            let pid = pid.parse::<u32>().unwrap();
            let receipt = identify(pid, true).unwrap();
            let actual = running(pid, receipt.birth);
            eprintln!("pid={pid} actual={actual:?} registered={version}");
            assert_eq!(actual, Some(Running::Store(version)));
            assert_eq!(running(pid, receipt.birth + 1), None);
        }
    }
}
