use crate::model::Account;
use anyhow::{ensure, Context, Result};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha1::Sha1;
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        System::{DataExchange::*, Memory::*},
    },
};
use zeroize::Zeroizing;

#[derive(Default)]
pub struct Credentials {
    password: Option<Zeroizing<String>>,
    key: Option<Zeroizing<Vec<u8>>>,
    invalid: bool,
}

impl Credentials {
    // Read only these two fields from the encrypted portable envelope. Do not
    // materialize other extensions or login tokens in the dialog.
    pub fn load(account: &Account) -> Result<Self> {
        #[derive(Deserialize)]
        struct Private {
            #[serde(alias = "accountPassword")]
            account_password: Option<String>,
            #[serde(alias = "twoFactorSecret")]
            two_factor_secret: Option<String>,
        }
        #[derive(Deserialize)]
        struct Envelope {
            extra: Private,
        }
        let Some(protected) = &account.portable else {
            return Ok(Self::default());
        };
        let fields = protected.open::<Envelope>(&account.id)?.extra;
        let password = fields
            .account_password
            .map(Zeroizing::new)
            .filter(|p| !p.is_empty());
        let secret = fields
            .two_factor_secret
            .map(Zeroizing::new)
            .filter(|v| !v.trim().is_empty());
        let key = secret.as_ref().and_then(|secret| {
            let clean = Zeroizing::new(
                secret
                    .trim_end_matches('=')
                    .bytes()
                    .filter(|b| !b.is_ascii_whitespace() && *b != b'-')
                    .map(|b| b.to_ascii_uppercase())
                    .collect::<Vec<_>>(),
            );
            data_encoding::BASE32_NOPAD
                .decode(&clean)
                .ok()
                .filter(|v| !v.is_empty())
                .map(Zeroizing::new)
        });
        Ok(Self {
            password,
            invalid: secret.is_some() && key.is_none(),
            key,
        })
    }
    pub fn password(&self) -> Option<&str> {
        self.password.as_ref().map(|p| p.as_str())
    }
    pub fn missing_code(&self) -> &'static str {
        if self.invalid {
            "密钥格式无效，请检查 Base32"
        } else {
            "未导入 2FA 密钥"
        }
    }
    pub fn code(&self, time: i64) -> Option<Zeroizing<String>> {
        let key = self.key.as_ref()?;
        let counter = u64::try_from(time).ok()? / 30;
        let mut mac = Hmac::<Sha1>::new_from_slice(key).ok()?;
        mac.update(&counter.to_be_bytes());
        let digest = mac.finalize().into_bytes();
        let i = (digest[19] & 0x0f) as usize;
        let value = u32::from_be_bytes(digest[i..i + 4].try_into().ok()?) & 0x7fff_ffff;
        Some(Zeroizing::new(format!("{:06}", value % 1_000_000)))
    }
}

// Windows takes ownership of the allocation only after SetClipboardData succeeds.
unsafe fn place(format: u32, data: &[u16]) -> Result<()> {
    let mem = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(data))?;
    let dest = GlobalLock(mem).cast::<u16>();
    if dest.is_null() {
        let _ = GlobalFree(mem);
        anyhow::bail!("无法写入剪贴板");
    }
    std::ptr::copy_nonoverlapping(data.as_ptr(), dest, data.len());
    let _ = GlobalUnlock(mem);
    if let Err(err) = SetClipboardData(format, HANDLE(mem.0)) {
        let _ = GlobalFree(mem);
        return Err(err.into());
    }
    Ok(())
}

pub fn copy(owner: HWND, text: &str) -> Result<()> {
    ensure!(!text.is_empty() && !text.contains('\0'), "无法复制此内容");
    let wide = Zeroizing::new(text.encode_utf16().chain([0]).collect::<Vec<_>>());
    unsafe {
        let private = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        ensure!(private != 0, "无法设置剪贴板隐私标记");
        OpenClipboard(owner).context("剪贴板正忙，请重试")?;
        let result = (|| {
            EmptyClipboard()?;
            place(private, &[0, 0])?;
            place(13, &wide) // CF_UNICODETEXT
        })();
        let _ = CloseClipboard();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Model, tests::Sandbox, transfer};

    #[test]
    fn imported_totp_rfc6238_and_password() {
        let tmp = Sandbox::new();
        let mut m = Model::fresh();
        let rows = transfer::parse_text("test@example.com----p@ss# 123----gezdgnbv gy3tqojq gezdgnbv gy3tqojq\nbad@example.com----secret----!!").unwrap();
        transfer::import(&mut m, rows, &tmp.0).unwrap();
        let c = Credentials::load(&m.accounts[0]).unwrap();
        assert_eq!(c.password(), Some("p@ss# 123"));
        for (t, expected) in [
            (59, "287082"),
            (1111111109, "081804"),
            (1111111111, "050471"),
            (1234567890, "005924"),
            (20000000000, "353130"),
        ] {
            assert_eq!(c.code(t).unwrap().as_str(), expected);
        }
        let bad = Credentials::load(&m.accounts[1]).unwrap();
        assert!(bad.code(59).is_none() && bad.invalid);
        assert!(Credentials::load(&Account::default())
            .unwrap()
            .password()
            .is_none());
    }
}
