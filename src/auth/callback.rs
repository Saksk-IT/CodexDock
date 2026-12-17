//! Forward a browser callback only to the loopback listener from this login.
//! Never pass a pasted URL to a browser, proxy, shell, or redirect handler.
use anyhow::{ensure, Context, Result};
use std::{net::Ipv4Addr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};
use ureq::http::Uri;
use zeroize::Zeroizing;

pub struct Entry {
    pub url: Zeroizing<String>,
    redirect: String,
    state: Zeroizing<String>,
    port: u16,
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
            port,
            state: Zeroizing::new(state),
        })
    }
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
        let (base, query) = text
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
            port: self.port,
            query: Zeroizing::new(query.into()),
        })
    }
}

pub struct Callback {
    port: u16,
    query: Zeroizing<String>,
}

impl Callback {
    async fn get(&self, path: &str) -> Result<u16> {
        let mut socket = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).await?;
        let request = Zeroizing::new(format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
            self.port
        ));
        socket.write_all(request.as_bytes()).await?;
        let mut status = [0; 12];
        socket.read_exact(&mut status).await?;
        ensure!(
            matches!(&status[..9], b"HTTP/1.1 " | b"HTTP/1.0 "),
            "回调服务响应异常"
        );
        let code = std::str::from_utf8(&status[9..])?.parse()?;
        // Drain a bounded response without retaining headers (Location may
        // contain sensitive metadata). Never follow a Location from the wire.
        let _ = tokio::io::copy(&mut socket.take(128 * 1024), &mut tokio::io::sink()).await;
        Ok(code)
    }
    pub async fn submit(&self) -> Result<()> {
        timeout(Duration::from_secs(35), async {
            let path = Zeroizing::new(format!("/auth/callback?{}", self.query.as_str()));
            let code = self.get(&path).await?;
            // The CLI completes the default browser flow on GET /success.
            let code = if code == 302 {
                self.get("/success").await?
            } else {
                code
            };
            ensure!(code == 200, "回调未被接受，请核对链接");
            Ok(())
        })
        .await
        .context("本机回调超时，请重试")?
    }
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
    #[tokio::test]
    async fn manual_callback_finishes_on_same_local_listener_only() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            for (path, reply) in [
                (
                    "/auth/callback?code=a%2Bb&state=abc%2Bdef",
                    "302 Found\r\nLocation: https://example.invalid/",
                ),
                ("/success", "200 OK"),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 1024];
                let n = socket.read(&mut buf).await.unwrap();
                assert!(std::str::from_utf8(&buf[..n])
                    .unwrap()
                    .starts_with(&format!("GET {path} HTTP/1.1\r\n")));
                socket
                    .write_all(format!("HTTP/1.1 {reply}\r\nContent-Length: 0\r\n\r\n").as_bytes())
                    .await
                    .unwrap();
            }
        });
        let callback = entry(port)
            .callback(&format!(
                "http://localhost:{port}/auth/callback?code=a%2Bb&state=abc%2Bdef"
            ))
            .unwrap();
        callback.submit().await.unwrap();
        server.await.unwrap();
    }
}
