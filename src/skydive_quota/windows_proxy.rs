//! Explorer launches often have no proxy environment. Ask Windows for the
//! route to this URL only, without changing the CLI, updater or system settings.
use anyhow::{ensure, Result};
use windows::{core::HSTRING, Foundation::Uri, Networking::Connectivity::NetworkInformation};

pub(super) async fn resolve(assigned: Option<String>) -> Result<Option<String>> {
    if assigned.is_some() || ureq::Proxy::try_from_env().is_some() {
        // An unassigned route leaves ureq in charge of proxy environment and NO_PROXY.
        return Ok(assigned);
    }
    tokio::task::spawn_blocking(system_route).await?
}

fn system_route() -> Result<Option<String>> {
    // windows-core keeps the implicit MTA alive for its cached WinRT factories.
    // Tearing down an apartment per lookup breaks subsequent worker threads.
    let url = Uri::CreateUri(&HSTRING::from(super::URL))?;
    let config = NetworkInformation::GetProxyConfigurationAsync(&url)?.get()?;
    let routes = config.ProxyUris()?;
    if routes.Size()? == 0 {
        ensure!(config.CanConnectDirectly()?);
        return Ok(None);
    }
    let first = routes.GetAt(0)?;
    let scheme = first.SchemeName()?;
    ensure!(
        (scheme == "http" || scheme == "https")
            && first.UserName()?.is_empty()
            && first.Password()?.is_empty()
    );
    Ok(Some(first.AbsoluteUri()?.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn assigned_node_receives_only_the_https_tunnel_request() {
        use std::time::Duration;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = crate::proxy::Endpoint::new(listener.local_addr().unwrap().port()).unwrap();
        let route = resolve(Some(endpoint.url())).await.unwrap().unwrap();
        assert_eq!(route, endpoint.url());
        let job = tokio::task::spawn_blocking(move || {
            super::super::fetch("fake-token", "fixture-account", Some(&route))
        });
        let proxy = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut headers).await.unwrap() > 0);
            }
            assert!(headers.starts_with("CONNECT chatgpt.com:443 "));
            assert!(!headers.contains("fake-token") && !headers.contains("fixture-account"));
            reader
                .get_mut()
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n")
                .await
                .unwrap();
        };
        tokio::time::timeout(Duration::from_secs(4), proxy)
            .await
            .unwrap();
        assert!(job.await.unwrap().is_none());
    }

    #[test]
    #[ignore = "Read-only check of Windows proxy discovery. No login or HTTP quota request."]
    fn resolves_system_route() {
        for _ in 0..8 {
            let route = std::thread::spawn(system_route).join().unwrap().unwrap();
            assert!(route.is_none_or(|url| ureq::Proxy::new(&url).is_ok()));
        }
    }
}
