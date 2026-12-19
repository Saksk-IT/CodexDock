//! Account-local DPAPI storage for the portable fields that aren't display data.
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{LocalFree, HLOCAL},
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    },
};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Protected(String);

impl std::fmt::Debug for Protected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Protected(..)")
    }
}

impl Protected {
    pub fn seal<T: Serialize>(id: &str, value: &T) -> Result<Self> {
        let data = Zeroizing::new(serde_json::to_vec(value)?);
        Ok(Self(STANDARD.encode(crypt(&data, id, true)?)))
    }

    pub fn open<T: DeserializeOwned>(&self, id: &str) -> Result<T> {
        let bytes = STANDARD.decode(&self.0).context("本机账号数据已损坏")?;
        let data = crypt(&bytes, id, false)?;
        serde_json::from_slice(&data).context("无法读取本机账号数据")
    }
}

fn blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

fn crypt(bytes: &[u8], id: &str, encrypt: bool) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(!bytes.is_empty() && !id.is_empty(), "缺少账号数据");
    let input = blob(bytes)?;
    let entropy = blob(id.as_bytes())?;
    let mut output = CRYPT_INTEGER_BLOB::default();
    let flags = CRYPTPROTECT_UI_FORBIDDEN;
    // Both functions treat input and entropy as read-only, and return a
    // LocalAlloc buffer owned by the caller. DPAPI defaults to current user.
    unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                Some(&entropy),
                None,
                None,
                flags,
                &mut output,
            )
            .context("Windows 无法保护账号数据")?;
        } else {
            CryptUnprotectData(&input, None, Some(&entropy), None, None, flags, &mut output)
                .context("无法解密账号数据，请使用原 Windows 用户或重新导入 JSON")?;
        }
        ensure!(!output.pbData.is_null(), "Windows 未返回账号数据");
        let data = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copy = Zeroizing::new(data.to_vec());
        data.zeroize();
        let _ = LocalFree(HLOCAL(output.pbData.cast()));
        Ok(copy)
    }
}
