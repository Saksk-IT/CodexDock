use super::*;
use crate::{
    store::Store,
    tests::{account, Sandbox},
};
use serde_json::json;
use std::{net::Ipv4Addr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::{sleep, timeout},
};

const SAMPLE: &str = r#"
mixed-port: 9999
allow-lan: true
external-controller: 0.0.0.0:8080
rules: ["MATCH,DIRECT"]
tun: {enable: true}
proxies:
  - &base {name: "Tokyo, DIRECT", type: http, server: example.invalid, port: "8123", password: private-value}
  - {<<: *base, name: Singapore, port: 7499}
  - {name: unsafe, type: direct, server: foo, port: 1}
  - {name: unsafe2, type: ss, server: foo, port: 443, skip-cert-verify: true}
  - {name: unsafe3, type: http, server: foo, port: 443, dialer-proxy: DIRECT}
"#;

#[test]
fn catalog_only_keeps_encrypted_single_nodes_and_fixed_rules() {
    let catalog = Catalog::parse(SAMPLE.as_bytes()).unwrap();
    assert_eq!((catalog.nodes.len(), catalog.skipped), (2, 3));
    let mut route = catalog.nodes[0].clone();
    let mut legacy = serde_json::to_value(&route).unwrap();
    legacy.as_object_mut().unwrap().remove("follow_system");
    let upgraded = serde_json::from_value::<Route>(legacy).unwrap();
    assert!(!upgraded.follow_system);
    assert_eq!(upgraded.id, route.id);
    assert!(upgraded.node().is_ok());
    assert!(!format!("{route:?}").contains("private-value"));
    let raw = serde_json::to_string(&route).unwrap();
    assert!(!raw.contains("private-value") && !raw.contains("example.invalid"));
    let cfg = config(route.node().unwrap(), 18283);
    assert_eq!(cfg["mixed-port"], 18283);
    assert_eq!(cfg["allow-lan"], false);
    assert_eq!(cfg["tun"]["enable"], false);
    assert!(cfg.get("external-controller").is_none());
    assert_eq!(cfg["proxies"].as_array().unwrap().len(), 1);
    assert_eq!(cfg["proxies"][0]["port"], 8123);
    assert_eq!(cfg["proxies"][0]["name"], "dock-node");
    assert_eq!(cfg["rules"], json!(["MATCH,dock-node", "MATCH,REJECT"]));
    assert_eq!(
        catalog.nodes[1].node().unwrap()["password"],
        "private-value"
    );
    route.id = Uuid::new_v4();
    assert!(route.node().is_err());
    assert!(Catalog::parse(SAMPLE.replace("Singapore", "\"Tokyo, DIRECT\"").as_bytes()).is_err());
    let bad = Catalog::parse(b"proxies: [password: hidden-credential")
        .err()
        .unwrap();
    assert!(!bad.to_string().contains("hidden-credential"));
}

#[test]
fn assignments_survive_switch_detach_and_restart_and_never_export() {
    let dir = Sandbox::new();
    let mut db = Store::open(&dir.0).unwrap();
    let mut m = db.read().unwrap();
    m.accounts = (0..3).map(account).collect();
    m.proxies = Catalog::parse(SAMPLE.as_bytes()).unwrap().nodes;
    db.save_proxies(&m.proxies).unwrap();
    let dedicated = m.proxies[0].id;
    let shared = m.proxies[1].id;
    m.accounts[0].proxy = Some(dedicated);
    m.accounts[2].proxy = Some(dedicated);
    m.units[0].proxy = Some(shared);
    m.units[1].proxy = Some(shared);
    m.assign(0, Some(0)).unwrap();
    assert_eq!(m.account_proxy(0), Some(dedicated));
    assert_eq!(m.account_proxy(1), None);
    m.assign(0, Some(1)).unwrap();
    assert_eq!(m.account_proxy(0), Some(dedicated));
    assert_eq!(m.account_proxy(1), Some(shared));
    m.assign(2, Some(2)).unwrap();
    assert_eq!(m.account_proxy(2), Some(dedicated));
    assert!(m.route(m.units[2].proxy).unwrap().is_none());
    db.save(&m).unwrap();
    let mut saved = Store::open(&dir.0).unwrap().read().unwrap();
    assert_eq!(saved.proxies.len(), 2);
    assert_eq!(saved.account_proxy(0), Some(dedicated));
    assert_eq!(saved.account_proxy(1), Some(shared));
    saved.assign(0, None).unwrap();
    assert_eq!(saved.account_proxy(1), None);
    assert_eq!(saved.units[0].proxy, Some(shared));
    saved.accounts[2].proxy = Some(Uuid::new_v4());
    assert!(saved.route(saved.account_proxy(2)).is_err());
    m.accounts[0].access = crate::model::Access::Pending;
    for private in [true, false] {
        let bytes = crate::transfer::export(&[&m.accounts[0]], &dir.0, private).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        for needle in ["private-value", "Tokyo", &dedicated.to_string()] {
            assert!(!text.contains(needle));
        }
    }
}

#[tokio::test]
#[ignore = "opt-in external requests via CODEXDOCK_TEST_PROXY_YAML and built helper"]
async fn live_yaml_probe_and_unauthenticated_quota() {
    let Some(file) = std::env::var_os("CODEXDOCK_TEST_PROXY_YAML") else {
        return;
    };
    let catalog = Catalog::load(Path::new(&file)).unwrap();
    assert_eq!(catalog.skipped, 0);
    for (i, route) in catalog.nodes.into_iter().enumerate() {
        let bound = uplink::for_server(&route.node().unwrap()).is_some();
        println!("node {}: physical uplink selected={bound}", i + 1);
        probe(Some(route.clone())).await.unwrap();
        // Same per-child environment as Codex. Do not read curlrc, cookies,
        // tokens or account data. The quota API should reject an anonymous GET.
        let lease = Lease::open(Some(route)).await.unwrap();
        let mut cmd = tokio::process::Command::new(
            std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                .join("System32/curl.exe"),
        );
        lease.endpoint().unwrap().environment(cmd.as_std_mut());
        let result = cmd
            .args([
                "-q",
                "--silent",
                "--output",
                "NUL",
                "--write-out",
                "%{http_code}",
                "--max-time",
                "20",
                "https://chatgpt.com/backend-api/wham/usage",
            ])
            .output()
            .await
            .unwrap();
        assert!(result.status.success());
        assert_eq!(&result.stdout, b"401");
        println!(
            "node {}: public IP valid, quota endpoint returned 401 without credentials",
            i + 1
        );
    }
}

pub(crate) async fn local_node() -> (Route, TcpListener) {
    let upstream = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = upstream.local_addr().unwrap().port();
    let yaml =
        format!("proxies: [{{name: node-{port}, type: http, server: 127.0.0.1, port: {port}}}]");
    (
        Catalog::parse(yaml.as_bytes())
            .unwrap()
            .nodes
            .pop()
            .unwrap(),
        upstream,
    )
}

#[tokio::test]
#[ignore = "requires the verified Windows Mihomo core and built CodexDock helper"]
async fn quota_and_exec_share_the_live_account_endpoint() {
    use crate::codex::{run, Job};
    let sandbox = Sandbox::new();
    let (route, _node) = local_node().await;
    let mut a = account(0);
    a.proxy = Some(route.id);
    let home = a.home(&sandbox.0);
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("mock-email"), &a.contact.email).unwrap();
    fs::write(home.join("check-proxy"), []).unwrap();
    let exe = crate::tests::fixture_cli(&sandbox.0);
    let job = Job::Message {
        label: "test".into(),
        prompt: "offline".into(),
        test: Some(crate::model::TestSettings::new("test", "high").unwrap()),
    };
    let update = run(&exe, &sandbox.0, a, &job, None, Some(route))
        .await
        .unwrap();
    assert!(update.reply.is_some());
    assert!(home.join("quota.pid").exists());
    let server = fs::read_to_string(home.join("app-server.proxy")).unwrap();
    let exec = fs::read_to_string(home.join("exec.proxy")).unwrap();
    assert_eq!(server, exec);
}

async fn send_connect(ep: Endpoint, host: &str) -> TcpStream {
    let mut socket = TcpStream::connect((Ipv4Addr::LOCALHOST, ep.0.get()))
        .await
        .unwrap();
    socket
        .write_all(format!("CONNECT {host} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes())
        .await
        .unwrap();
    socket
}

async fn check_tunnel(ep: Endpoint, listener: &TcpListener, name: &str) {
    let host = format!("{name}.invalid:443");
    let mut client = send_connect(ep, &host).await;
    // Mihomo may wait for the first tunneled bytes before dialing upstream.
    tokio::join!(
        async {
            let mut data = [0u8; 4096];
            let n = client.read(&mut data).await.unwrap();
            assert!(String::from_utf8_lossy(&data[..n]).contains("200"));
            client.write_all(b"through").await.unwrap();
        },
        async {
            let (mut upstream, _) = listener.accept().await.unwrap();
            let mut data = [0u8; 4096];
            let n = upstream.read(&mut data).await.unwrap();
            assert!(String::from_utf8_lossy(&data[..n]).starts_with(&format!("CONNECT {host} ")));
            upstream
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .unwrap();
            upstream.read_exact(&mut data[..7]).await.unwrap();
            assert_eq!(&data[..7], b"through");
        }
    );
}

#[tokio::test]
#[ignore = "requires the verified Windows Mihomo core and built CodexDock helper"]
async fn real_mihomo_two_routes_and_no_direct_retry() {
    let (a, left) = local_node().await;
    let (b, right) = local_node().await;
    let (first, second) = tokio::join!(
        Lease::open_for(Some(a), Some(1)),
        Lease::open_for(Some(b), Some(2))
    );
    let (first, second) = (first.unwrap(), second.unwrap());
    let (one, two) = (first.endpoint().unwrap(), second.endpoint().unwrap());
    assert_ne!(one, two);
    timeout(Duration::from_secs(10), async {
        tokio::join!(
            check_tunnel(one, &left, "left"),
            check_tunnel(two, &right, "right")
        );
    })
    .await
    .unwrap();
    drop(left);
    let trap = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let mut socket = send_connect(one, &trap.local_addr().unwrap().to_string()).await;
    let result = timeout(Duration::from_secs(15), async {
        let _ = socket.write_all(b"first bytes").await;
        let mut data = Vec::new();
        let _ = socket.read_to_end(&mut data).await;
    });
    tokio::select! {
        _ = trap.accept()=>panic!("failed node was bypassed"),
        end = result=>end.unwrap()
    }
    timeout(
        Duration::from_secs(6),
        check_tunnel(two, &right, "still-up"),
    )
    .await
    .unwrap();
    drop(first);
    // Use an idle child as the instance. The manager gives up its pipe
    // completely, and the supervisor must wait for the exact process.
    use std::os::windows::io::AsRawHandle;
    use std::process::Stdio;
    use windows::Win32::Foundation::HANDLE;
    let mut instance =
        std::process::Command::new(std::env::var_os("CODEXDOCK_TEST_HELPER").unwrap())
            .arg(HELPER)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
    let started = crate::launch::Started {
        pid: instance.id(),
        birth: crate::launch::birth(HANDLE(instance.as_raw_handle())).unwrap(),
    };
    second.attach(started).await.unwrap();
    sleep(Duration::from_millis(300)).await;
    timeout(
        Duration::from_secs(6),
        check_tunnel(two, &right, "after-handoff"),
    )
    .await
    .unwrap();
    drop(instance.stdin.take());
    instance.wait().unwrap();
    for port in [one, two] {
        timeout(Duration::from_secs(6), async {
            while TcpStream::connect((Ipv4Addr::LOCALHOST, port.0.get()))
                .await
                .is_ok()
            {
                sleep(Duration::from_millis(80)).await;
            }
        })
        .await
        .unwrap();
    }
}
