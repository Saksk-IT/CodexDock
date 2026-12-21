use super::{with_text, StaticText};
use crate::release::{self, Manifest, Package::Mac, MAX_MANIFEST};
use base64::{engine::general_purpose::STANDARD, Engine};

#[no_mangle]
pub extern "C" fn cd_mac_target() -> StaticText {
    Mac.target().into()
}

#[no_mangle]
pub extern "C" fn cd_mac_max_bytes() -> u64 {
    Mac.max_bytes()
}

/// # Safety
/// Borrowed UTF-8 for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn cd_mac_version(raw: *const u8, size: usize) -> bool {
    unsafe { with_text(raw, size, release::mac_version) }
        .flatten()
        .is_some()
}

/// # Safety
/// Both buffers must be readable for their stated lengths.
#[no_mangle]
pub unsafe extern "C" fn cd_mac_newer(
    next: *const u8,
    next_len: usize,
    current: *const u8,
    current_len: usize,
) -> bool {
    let next = unsafe { with_text(next, next_len, release::mac_version) }.flatten();
    let current = unsafe { with_text(current, current_len, release::mac_version) }.flatten();
    next.zip(current)
        .is_some_and(|(next, current)| release::upgrade(&next, &current))
}

#[no_mangle]
pub extern "C" fn cd_mac_feed_name() -> StaticText {
    Mac.feed_name().into()
}

#[no_mangle]
pub extern "C" fn cd_manifest_limit() -> usize {
    MAX_MANIFEST as usize
}

#[repr(C)]
pub struct MacRelease {
    version: [u8; 29],
    signature: [u8; 64],
    length: usize,
}

/// # Safety
/// Both UTF-8 buffers must remain readable for the duration of the call.
/// Only a version and the exact verified detached signature cross the bridge.
#[no_mangle]
pub unsafe extern "C" fn cd_mac_release(
    json: *const u8,
    length: usize,
    key: *const u8,
    key_len: usize,
) -> MacRelease {
    let mut result = MacRelease {
        version: [0; 29],
        signature: [0; 64],
        length: 0,
    };
    if length > cd_manifest_limit() || key_len > 128 {
        return result;
    }
    // SAFETY: no reference is stored outside the two nested borrows.
    unsafe {
        with_text(json, length, |text| {
            with_text(key, key_len, |key| {
                if let Ok((feed, _)) = Manifest::read(Mac, text.as_bytes(), key) {
                    if let Some(dest) = result.version.get_mut(..feed.version.len()) {
                        dest.copy_from_slice(feed.version.as_bytes());
                        if STANDARD.decode_slice(&feed.signature, &mut result.signature) == Ok(64) {
                            result.length = dest.len();
                        }
                    }
                }
            })
        })
    };
    result
}

#[repr(C)]
pub struct Message {
    bytes: [u8; 144],
    length: usize,
}

/// # Safety
/// Version and digest must be readable for the specified byte counts.
/// The result is returned by value, with zero length for invalid metadata.
#[no_mangle]
pub unsafe extern "C" fn cd_mac_message(
    version: *const u8,
    version_len: usize,
    size: u64,
    digest: *const u8,
    digest_len: usize,
) -> Message {
    let mut result = Message {
        bytes: [0; 144],
        length: 0,
    };
    if version_len > 29 || digest_len != 64 {
        return result;
    }
    // SAFETY: buffers are scoped to the caller's nested Swift withUTF8 calls.
    unsafe {
        with_text(version, version_len, |version| {
            with_text(digest, digest_len, |digest| {
                if release::mac_version(version).is_some() && Mac.valid_metadata(size, digest) {
                    let message = release::message(Mac.target(), version, size, digest);
                    if let Some(dest) = result.bytes.get_mut(..message.len()) {
                        dest.copy_from_slice(message.as_bytes());
                        result.length = message.len();
                    }
                }
            })
        })
    };
    result
}
