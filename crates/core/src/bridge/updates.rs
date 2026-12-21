use super::{with_text, StaticText};
use crate::release::{self, Package::Mac};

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

/// # Safety
/// Borrowed UTF-8 for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn cd_valid_digest(raw: *const u8, size: usize) -> bool {
    unsafe { with_text(raw, size, release::valid_digest) }.unwrap_or(false)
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
