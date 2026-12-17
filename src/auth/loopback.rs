//! Codex's registered loopback redirects use fixed ports. Share the socket
//! across this App's outstanding requests, never the PKCE verifier or result.
use super::{Callback, Entry};
use anyhow::{ensure, Context, Result};
use std::{
    net::Ipv4Addr,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{oneshot, Semaphore},
    task::JoinHandle,
    time::timeout,
};
use zeroize::Zeroizing;

#[derive(Clone, Default)]
pub struct Callbacks {
    listener: Arc<Mutex<Weak<Server>>>,
    #[cfg(test)]
    pub mock_exchange: Option<fn(&str) -> serde_json::Value>,
}

type Routes = Arc<Mutex<Vec<(Entry, oneshot::Sender<Callback>)>>>;
pub(super) struct Server {
    port: u16,
    routes: Routes,
    task: JoinHandle<()>,
}

impl Callbacks {
    pub(super) fn listen(&self) -> Result<Arc<Server>> {
        let mut current = self.listener.lock().unwrap();
        if let Some(server) = current.upgrade() {
            return Ok(server);
        }
        // Never ask another application to cancel a login to free its port.
        let ports = if cfg!(test) {
            &[0][..]
        } else {
            &[1455, 1457][..]
        };
        let server = Arc::new(Server::bind(ports)?);
        *current = Arc::downgrade(&server);
        Ok(server)
    }
}

impl Server {
    fn bind(ports: &[u16]) -> Result<Self> {
        let socket = ports
            .iter()
            .find_map(|&port| std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok())
            .context("本机授权端口 1455、1457 均不可用，请稍后重试")?;
        socket.set_nonblocking(true)?;
        let port = socket.local_addr()?.port();
        let listener = TcpListener::from_std(socket)?;
        let routes = Routes::default();
        let task = tokio::spawn(serve(listener, port, routes.clone()));
        Ok(Self { port, routes, task })
    }
    pub(super) fn redirect(&self) -> String {
        format!("http://127.0.0.1:{}/auth/callback", self.port)
    }
    pub(super) fn register(self: &Arc<Self>, entry: &Entry) -> Registration {
        let (tx, rx) = oneshot::channel();
        self.routes.lock().unwrap().push((entry.clone(), tx));
        Registration {
            server: self.clone(),
            rx,
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(super) struct Registration {
    server: Arc<Server>,
    pub rx: oneshot::Receiver<Callback>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.rx.close();
        self.server
            .routes
            .lock()
            .unwrap()
            .retain(|(_, tx)| !tx.is_closed());
    }
}

async fn serve(listener: TcpListener, port: u16, routes: Routes) {
    let permits = Arc::new(Semaphore::new(24));
    loop {
        let Ok((mut stream, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let Ok(permit) = permits.clone().try_acquire_owned() else {
            continue;
        };
        let routes = routes.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let _ = timeout(Duration::from_secs(4), async {
                let matched = receive(&mut stream, port, &routes).await.is_ok();
                let (status, message) = if matched {
                    ("200 OK", "已收到回调，请返回 CodexDock 查看授权结果。可以关闭此页。")
                } else {
                    ("400 Bad Request", "此链接无效、已使用或已过期。请返回对应的授权窗口。")
                };
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{message}",
                    message.len()
                );
                stream.write_all(reply.as_bytes()).await
            }).await;
        });
    }
}

async fn receive(socket: &mut TcpStream, port: u16, routes: &Routes) -> Result<()> {
    let mut buf = Zeroizing::new(vec![0u8; 24 * 1024]);
    let mut end = 0;
    let headers = loop {
        let n = socket.read(&mut buf[end..]).await?;
        ensure!(n > 0);
        end += n;
        if buf[..end].ends_with(b"\r\n\r\n") {
            break std::str::from_utf8(&buf[..end])?;
        }
    };
    let mut lines = headers.split("\r\n");
    let path = lines
        .next()
        .and_then(|l| l.strip_prefix("GET "))
        .and_then(|s| s.strip_suffix(" HTTP/1.1"))
        .context("无效请求")?;
    ensure!(path.starts_with("/auth/callback?"));
    let host = format!("127.0.0.1:{port}");
    let mut hosts = lines
        .filter_map(|s| s.split_once(':'))
        .filter(|(k, _)| k.eq_ignore_ascii_case("host"));
    ensure!(hosts.next().is_some_and(|(_, v)| v.trim() == host) && hosts.next().is_none());
    let url = Zeroizing::new(format!("http://{host}{path}"));
    let mut routes = routes.lock().unwrap();
    let (index, callback) = routes
        .iter()
        .enumerate()
        .find_map(|(i, (entry, _))| entry.callback(&url).ok().map(|cb| (i, cb)))
        .context("未找到对应授权")?;
    let (_, tx) = routes.swap_remove(index);
    tx.send(callback).map_err(|_| anyhow::anyhow!("授权已结束"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fallback_never_contacts_the_owner_and_last_registration_releases_the_port() {
        let occupied = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        occupied.set_nonblocking(true).unwrap();
        let port = occupied.local_addr().unwrap().port();
        assert!(Server::bind(&[port]).is_err());
        let server = Arc::new(Server::bind(&[port, 0]).unwrap());
        let actual = server.port;
        assert_ne!(port, actual);
        assert_eq!(
            occupied.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        let entry = Entry::parse(&format!(
            "https://auth.openai.com/oauth/authorize?redirect_uri={}&state=a",
            server.redirect()
        ))
        .unwrap();
        let reg = server.register(&entry);
        drop(server);
        assert!(std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, actual)).is_err());
        drop(reg);
        timeout(Duration::from_secs(1), async {
            while std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, actual)).is_err() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }
}
