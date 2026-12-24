//! In-process business rules shared by the Windows UI, Mac helper and SwiftUI.
//! Keep storage, system APIs and UI-specific policy outside this crate.
pub mod account;
pub mod autologin;
pub mod catalog;
pub mod credits;
pub mod diagnostics;
pub mod nodes;
pub mod portable;
pub mod preview;
pub mod quota;
pub mod recovery;
pub mod release;
pub mod renewal;
pub mod rpc;
pub mod scheduling;
pub mod sessions;
pub mod skydive;
pub mod task;
pub mod upstream;

#[cfg(target_os = "macos")]
mod bridge;
pub mod workbench;
