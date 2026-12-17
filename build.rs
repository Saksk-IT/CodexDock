//! Embed the original CodexDock logo and version details in the Windows executable.
use std::{env, fs, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=assets/CodexDock.ico");
    fs::copy("assets/CodexDock.ico", dir.join("dock.ico")).unwrap();
    let resource = r#"1 ICON "dock.ico"
STRINGTABLE
BEGIN
 101 "CodexDock"
END
1 VERSIONINFO
FILEVERSION @NUMBERS@,0
PRODUCTVERSION @NUMBERS@,0
FILEOS 0x40004
FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904B0"
  BEGIN
   VALUE "FileDescription", "CodexDock"
   VALUE "ProductName", "CodexDock"
   VALUE "FileVersion", "@VERSION@"
   VALUE "ProductVersion", "@VERSION@"
   VALUE "OriginalFilename", "CodexDock.exe"
   VALUE "LegalCopyright", "Includes work by jlcodes99 / Cockpit Tools, CC BY-NC-SA 4.0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END
"#;
    let version = env!("CARGO_PKG_VERSION");
    let resource = resource
        .replace("@VERSION@", version)
        .replace("@NUMBERS@", &version.replace('.', ","));
    fs::write(dir.join("dock.rc"), resource).unwrap();
    let gnu = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "gnu";
    let (cmd, params, name) = if gnu {
        (
            "windres",
            vec![
                "--input",
                "dock.rc",
                "--output-format=coff",
                "--output",
                "dock.o",
            ],
            "dock.o",
        )
    } else {
        (
            "rc.exe",
            vec!["/nologo", "/fo", "dock.res", "dock.rc"],
            "dock.res",
        )
    };
    let result = Command::new(cmd).args(params).current_dir(&dir).status();
    assert!(
        result.is_ok_and(|s| s.success()),
        "Windows resources require {cmd}"
    );
    println!(
        "cargo:rustc-link-arg-bin=codexdock={}",
        dir.join(name).display()
    );
}
