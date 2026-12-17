//! Offline executable used only by the native tests. Each profile must opt in.
#![windows_subsystem = "windows"]
use std::{
    fs,
    io::{self, BufRead, Read, Write},
    net::TcpListener,
    path::Path,
    process, thread,
    time::Duration,
};

fn hold(file: &Path) {
    for _ in 0..1000 {
        if !file.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("test did not release mock process");
}

fn main() {
    let home = std::path::PathBuf::from(std::env::var_os("CODEX_HOME").unwrap());
    let email = fs::read_to_string(home.join("mock-email")).unwrap();
    assert!(email.ends_with("@example.com"));
    let pid = process::id().to_string();
    if home.join("check-proxy").exists() {
        let url = std::env::var("HTTPS_PROXY").unwrap();
        assert_eq!(std::env::var("HTTP_PROXY").unwrap(), url);
        assert_eq!(std::env::var("ALL_PROXY").unwrap(), url);
        assert_eq!(std::env::var("NO_PROXY").unwrap(), "localhost,127.0.0.1,::1,[::1]");
        let port: u16 = url.strip_prefix("http://127.0.0.1:").unwrap().parse().unwrap();
        std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let task = std::env::args().nth(1).unwrap();
        fs::write(home.join(format!("{task}.proxy")), url).unwrap();
    }
    match std::env::args().nth(1).as_deref() {
        Some("exec") => {
            let mut prompt = String::new();
            io::stdin().read_to_string(&mut prompt).unwrap();
            assert!(!prompt.is_empty());
            fs::write(home.join("exec.prompt"), prompt).unwrap();
            fs::write(home.join("exec.pid"), &pid).unwrap();
            hold(&home.join("hold"));
            let reply = fs::read_to_string(home.join("exec.reply"))
                .unwrap_or_else(|_| format!("offline reply for {email}"));
            println!("{reply}");
            return;
        }
        Some("app-server") => {}
        None if home.join("mock-launch").exists() => {
            fs::write(home.join("launch.pid"), &pid).unwrap();
            hold(&home.join("mock-launch"));
            return;
        }
        _ => panic!("unexpected command"),
    }
    fs::write(home.join("server.pid"), &pid).unwrap();
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let Some((_, tail)) = line.split_once("\"id\":") else {
            continue;
        };
        let id = tail.split(',').next().unwrap();
        let result = if line.contains("\"account/login/start\"") {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let url = format!("https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A{port}%2Fauth%2Fcallback&state=fixture");
            fs::write(home.join("port"), port.to_string()).unwrap();
            println!(r#"{{"id":{id},"result":{{"loginId":"mock","authUrl":"{url}"}}}}"#);
            println!(
                r#"{{"method":"account/login/completed","params":{{"loginId":"other","success":false}}}}"#
            );
            io::stdout().flush().unwrap();
            if home.join("deny").exists() {
                println!(
                    r#"{{"method":"account/login/completed","params":{{"loginId":"mock","success":false}}}}"#
                );
                io::stdout().flush().unwrap();
            } else {
                thread::spawn(move || {
                    for (path, status) in [
                        ("/auth/callback?code=demo&state=fixture", "302 Found"),
                        ("/success", "200 OK"),
                    ] {
                        let (mut socket, _) = listener.accept().unwrap();
                        let mut buf = [0; 1024];
                        let n = socket.read(&mut buf).unwrap();
                        assert!(std::str::from_utf8(&buf[..n])
                            .unwrap()
                            .starts_with(&format!("GET {path} HTTP/1.1\r\n")));
                        write!(socket, "HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n").unwrap();
                    }
                    println!(
                        r#"{{"method":"account/login/completed","params":{{"loginId":"mock","success":true}}}}"#
                    );
                    io::stdout().flush().unwrap();
                });
            }
            continue;
        } else if line.contains("\"account/login/cancel\"") {
            assert!(line.contains("\"loginId\":\"mock\""));
            fs::write(home.join("cancelled"), &pid).unwrap();
            // A stuck child must be terminated even without an acknowledgement.
            thread::sleep(Duration::from_secs(15));
            return;
        } else if line.contains("\"account/read\"") {
            hold(&home.join("hold-read"));
            format!(
                r#"{{"account":{{"type":"chatgpt","email":"{email}","planType":"plus"}},"userId":"{email}"}}"#
            )
        } else if line.contains("\"account/rateLimits/read\"") {
            fs::write(home.join("quota.pid"), &pid).unwrap();
            hold(&home.join("hold-quota"));
            if home.join("no-quota").exists() {
                r#"{"rateLimits":{"primary":{"usedPercent":100,"windowDurationMins":300}},"ordinaryUsageAllowed":false}"#.into()
            } else if home.join("future-reset").exists() {
                r#"{"rateLimits":{"primary":{"usedPercent":0,"windowDurationMins":300,"resetsAt":4102444800}},"ordinaryUsageAllowed":true}"#.into()
            } else {
                r#"{"rateLimits":{"primary":{"usedPercent":0,"windowDurationMins":300},"secondary":{"usedPercent":9,"windowDurationMins":10080}},"ordinaryUsageAllowed":true}"#.into()
            }
        } else {
            "{}".to_string()
        };
        println!(r#"{{"id":{id},"result":{result}}}"#);
        io::stdout().flush().unwrap();
    }
}
