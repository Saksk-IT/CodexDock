//! Validate the complete redirect, including state, for every input path.
//! A pasted URL never becomes an outgoing request.
use anyhow::{ensure, Context, Result};
use ureq::http::Uri;
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct Entry {
    pub url: Zeroizing<String>,
    redirect: String,
    state: Zeroizing<String>,
}

fn parameter(uri: &Uri, name: &str) -> Result<Option<String>> {
    let mut pairs = form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes())
        .filter(|(key, _)| key == name);
    let value = pairs.next().map(|(_, v)| v.into_owned());
    ensure!(pairs.next().is_none(), "链接中有重复的参数");
    Ok(value)
}

impl Entry {
    pub fn parse(url: &str) -> Result<Self> {
        ensure!(
            (url.starts_with("https://auth.openai.com/")
                || url.starts_with("https://chatgpt.com/"))
                && !url.contains(['#', '\\'])
                && url.len() <= 16384,
            "无法确认官方授权入口"
        );
        let uri = url.parse::<Uri>().context("授权入口格式无效")?;
        let state = parameter(&uri, "state")?
            .filter(|v| !v.is_empty())
            .context("缺少授权状态")?;
        let redirect = parameter(&uri, "redirect_uri")?.context("缺少回调地址")?;
        let port = redirect
            .parse::<Uri>()?
            .port_u16()
            .filter(|p| *p > 0)
            .context("缺少本机回调端口")?;
        ensure!(
            redirect == format!("http://localhost:{port}/auth/callback")
                || redirect == format!("http://127.0.0.1:{port}/auth/callback"),
            "无法确认本机回调入口"
        );
        Ok(Self {
            url: Zeroizing::new(url.into()),
            redirect,
            state: Zeroizing::new(state),
        })
    }
    #[cfg(windows)]
    pub(super) fn is_destination(&self, url: &str) -> bool {
        url.split_once('?')
            .is_some_and(|(base, _)| base == self.redirect)
    }
    pub fn callback(&self, text: &str) -> Result<Callback> {
        let text = text.trim();
        ensure!(
            text.len() <= 16384
                && text.bytes().all(|b| b.is_ascii_graphic())
                && !text.contains(['#', '\\']),
            "请粘贴浏览器地址栏中的完整回调链接"
        );
        let (base, _) = text
            .split_once('?')
            .context("请粘贴含授权参数的完整回调链接")?;
        ensure!(
            base == self.redirect,
            "回调地址与本次授权不匹配，请核对浏览器窗口"
        );
        let uri = text.parse::<Uri>().context("回调链接格式无效")?;
        ensure!(
            parameter(&uri, "state")?.as_deref() == Some(self.state.as_str()),
            "回调链接不属于本次授权，请重新复制"
        );
        let code = parameter(&uri, "code")?;
        let error = parameter(&uri, "error")?;
        ensure!(
            (code.as_ref().is_some_and(|s| !s.is_empty()) && error.is_none())
                || (error.as_ref().is_some_and(|s| !s.is_empty()) && code.is_none()),
            "回调链接缺少有效授权码"
        );
        Ok(Callback {
            code: code.map(Zeroizing::new),
        })
    }
}

pub struct Callback {
    pub(super) code: Option<Zeroizing<String>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn entry(port: u16) -> Entry {
        Entry::parse(&format!("https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A{port}%2Fauth%2Fcallback&state=abc%2Bdef")).unwrap()
    }
    #[test]
    fn only_the_matching_session_can_forward() {
        let e = entry(1455);
        let valid = "http://localhost:1455/auth/callback?code=test&state=abc%2Bdef";
        assert!(e.callback(valid).is_ok());
        assert!(e
            .callback(&valid.replace("code=test", "error=denied"))
            .is_ok());
        for bad in [
            valid.replace("localhost", "localhost@evil.example"),
            valid.replace("1455", "1456"),
            valid.replace("/auth/callback", "/cancel"),
            valid.replace("abc", "previous"),
            valid.replace("code=test", "code="),
            format!("{valid}&%73tate=dup"),
            format!("{valid}&code=more"),
            format!("{valid}&error=denied"),
            format!("{valid}#fragment"),
            format!("{valid}\r\nX-test: injected"),
        ] {
            let err = e.callback(&bad).err().unwrap().to_string();
            assert!(!err.contains("abc"));
        }
        assert!(Entry::parse(&e.url.replace("localhost", "example.com")).is_err());
        assert!(Entry::parse(
            &e.url
                .replace("auth.openai.com", "auth.openai.com@evil.example")
        )
        .is_err());
    }
}
