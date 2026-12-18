//! Shared WebView2 bootstrap. Each caller supplies an independent temporary profile
//! and installs its own navigation policy before loading any content.
use crate::auth::Profile;
use anyhow::{ensure, Result};
use std::path::Path;
use webview2_com::{take_pwstr, Microsoft::Web::WebView2::Win32::*};
use windows::{
    core::{Interface, HSTRING, PCWSTR, PWSTR},
    Win32::Foundation::{BOOL, HWND},
};

pub fn create_private(
    environment: ICoreWebView2Environment,
    profile: &Profile,
    hwnd: HWND,
    handler: &ICoreWebView2CreateCoreWebView2ControllerCompletedHandler,
) -> Result<()> {
    unsafe {
        let env = environment.cast::<ICoreWebView2Environment10>()?;
        // Environment variables or machine policies may redirect the user data folder.
        let mut folder = PWSTR::null();
        env.UserDataFolder(&mut folder)?;
        ensure!(std::fs::canonicalize(take_pwstr(folder))? == profile.path.canonicalize()?);
        let options = env.CreateCoreWebView2ControllerOptions()?;
        options.SetIsInPrivateModeEnabled(true)?;
        env.CreateCoreWebView2ControllerWithOptions(hwnd, &options, handler)?;
    }
    Ok(())
}

pub fn configure(control: &ICoreWebView2Controller, scratch: &Profile) -> Result<ICoreWebView2> {
    unsafe {
        let web = control.CoreWebView2()?;
        let mut pid = 0;
        web.BrowserProcessId(&mut pid)?;
        scratch.track(pid);
        let profile = web.cast::<ICoreWebView2_13>()?.Profile()?;
        let mut private = BOOL::default();
        profile.IsInPrivateModeEnabled(&mut private)?;
        ensure!(private.as_bool());
        profile
            .cast::<ICoreWebView2Profile3>()?
            .SetPreferredTrackingPreventionLevel(COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT)?;
        let settings = web.Settings()?.cast::<ICoreWebView2Settings4>()?;
        settings.SetIsPasswordAutosaveEnabled(false)?;
        settings.SetIsGeneralAutofillEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetAreBrowserAcceleratorKeysEnabled(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        control
            .cast::<ICoreWebView2Controller4>()?
            .SetAllowExternalDrop(false)?;
        Ok(web)
    }
}

#[cfg(target_env = "msvc")]
pub(super) fn start(
    folder: &Path,
    handler: &ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler,
    options: Option<&ICoreWebView2EnvironmentOptions>,
) -> Result<()> {
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(folder),
            options,
            handler,
        )?;
    }
    Ok(())
}

#[cfg(target_env = "gnu")]
pub(super) fn start(
    folder: &Path,
    handler: &ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler,
    options: Option<&ICoreWebView2EnvironmentOptions>,
) -> Result<()> {
    use anyhow::{ensure, Context};
    use sha2::{Digest, Sha256};
    use std::{
        ffi::c_void,
        fs,
        io::{Read, Write},
        os::windows::fs::OpenOptionsExt,
        sync::OnceLock,
    };
    use windows::{
        core::{s, Interface, HRESULT},
        Win32::Storage::FileSystem::FILE_SHARE_READ,
        Win32::System::LibraryLoader::{
            GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
        },
    };

    type Create = unsafe extern "system" fn(PCWSTR, PCWSTR, *mut c_void, *mut c_void) -> HRESULT;
    static CREATE: OnceLock<Create> = OnceLock::new();
    const DLL: &[u8] = include_bytes!(env!("WEBVIEW2_LOADER"));

    // Load the SDK DLL by absolute path once, for the lifetime of the process.
    // Deny writes and replacement between byte verification and LoadLibrary.
    let create = if let Some(create) = CREATE.get() {
        *create
    } else {
        let name = format!("WebView2Loader-{:x}.dll", Sha256::digest(DLL));
        #[cfg(not(test))]
        let path = folder.parent().context("未找到浏览器目录")?.join(name);
        // The loader stays mapped until process exit. Keep it in the test
        // build directory so the temporary account sandbox can be removed.
        #[cfg(test)]
        let path = std::env::current_exe()?.with_file_name(name);
        ensure!(path.is_absolute());
        if !path.exists() {
            fs::File::create_new(&path)?.write_all(DLL)?;
        }
        let mut file = fs::File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(&path)?;
        ensure!(file.metadata()?.len() == DLL.len() as u64);
        let mut bytes = vec![0; DLL.len()];
        file.read_exact(&mut bytes)?;
        ensure!(bytes == DLL, "WebView2 加载器校验失败");
        unsafe {
            let module = LoadLibraryExW(
                &HSTRING::from(path.as_path()),
                None,
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )?;
            let proc = GetProcAddress(module, s!("CreateCoreWebView2EnvironmentWithOptions"))
                .context("WebView2 加载器不兼容")?;
            *CREATE.get_or_init(|| {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(proc)
            })
        }
    };
    unsafe {
        create(
            PCWSTR::null(),
            PCWSTR(HSTRING::from(folder).as_ptr()),
            options.map_or(std::ptr::null_mut(), Interface::as_raw),
            handler.as_raw(),
        )
        .ok()?;
    }
    Ok(())
}
