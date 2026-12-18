//! Offline executable used only by the native tests. Each profile must opt in.
#![windows_subsystem = "windows"]
use std::{
    fs,
    io::{self, BufRead, Read, Write},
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
    let email = fs::read_to_string(home.join("mock-email")).unwrap_or_else(|_| {
        // A fresh login check runs in temporary storage, with only our synthetic
        // account ID. It must never fall back to the previously saved account.
        assert!(home.parent().unwrap().ends_with("auth-browser"));
        let file = fs::read_to_string(home.join("auth.json")).unwrap();
        file.split_once("\"account_id\":\"")
            .unwrap()
            .1
            .split('"')
            .next()
            .unwrap()
            .to_owned()
    });
    assert!(email.ends_with("@example.com"));
    let pid = process::id().to_string();
    if home.join("check-proxy").exists() {
        let url = std::env::var("HTTPS_PROXY").unwrap();
        assert_eq!(std::env::var("HTTP_PROXY").unwrap(), url);
        assert_eq!(std::env::var("ALL_PROXY").unwrap(), url);
        assert_eq!(
            std::env::var("NO_PROXY").unwrap(),
            "localhost,127.0.0.1,::1,[::1]"
        );
        let port: u16 = url
            .strip_prefix("http://127.0.0.1:")
            .unwrap()
            .parse()
            .unwrap();
        std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let task = std::env::args().nth(1).unwrap();
        fs::write(home.join(format!("{task}.proxy")), url).unwrap();
    }
    match std::env::args().nth(1).as_deref() {
        Some("--user-data-dir") => {
            // An untracked desktop holds the profile until the test closes stdin.
            io::stdin().read_to_end(&mut Vec::new()).unwrap();
            return;
        }
        Some(path) if path.starts_with("--user-data-dir=") && home.join("mock-launch").exists() => {
            fs::write(home.join("launch.pid"), &pid).unwrap();
            if home.join("mock-cdp").exists() {
                serve_fixture_desktop(&home);
            } else {
                hold(&home.join("mock-launch"));
            }
            return;
        }
        Some("exec") => {
            let mut prompt = String::new();
            io::stdin().read_to_string(&mut prompt).unwrap();
            assert!(!prompt.is_empty());
            if std::env::args().nth(2).as_deref() == Some("resume") {
                let args: Vec<_> = std::env::args().skip(3).collect();
                assert_eq!(args.len(), 4);
                assert_eq!(
                    (&*args[0], &*args[1], &*args[3]),
                    ("--json", "--skip-git-repo-check", "-")
                );
                let id = &args[2];
                let mut proof = fs::File::create_new(home.join("resume.proof")).unwrap();
                writeln!(proof, "{id}").unwrap();
                writeln!(
                    proof,
                    "{}",
                    fs::read_to_string(home.join("auth.json")).unwrap()
                )
                .unwrap();
                write!(proof, "{prompt}").unwrap();
                drop(proof);
                println!(r#"{{"type":"thread.started","thread_id":"{id}"}}"#);
                hold(&home.join("hold-resume"));
                if home.join("fail-resume").exists() {
                    println!(
                        r#"{{"type":"turn.failed","error":{{"message":"HTTP 429 untrusted-response"}}}}"#
                    );
                    return;
                }
                println!(r#"{{"type":"turn.completed"}}"#);
                return;
            }
            fs::write(
                home.join("exec.args"),
                std::env::args().skip(2).collect::<Vec<_>>().join("\n"),
            )
            .unwrap();
            fs::write(home.join("exec.prompt"), prompt).unwrap();
            fs::write(home.join("exec.pid"), &pid).unwrap();
            hold(&home.join("hold"));
            let reply = fs::read_to_string(home.join("exec.reply"))
                .unwrap_or_else(|_| format!("offline reply for {email}"));
            println!("{reply}");
            return;
        }
        Some("app-server") => {}
        Some("resume") if home.join("mock-launch").exists() => {
            assert_eq!(std::env::args().count(), 3);
            fs::write(home.join("reopened"), std::env::args().nth(2).unwrap()).unwrap();
            fs::write(home.join("launch.pid"), &pid).unwrap();
            hold(&home.join("mock-launch"));
            return;
        }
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
        let result = if line.contains("\"account/read\"") {
            hold(&home.join("hold-read"));
            if home.join("expired-login").exists() {
                println!(r#"{{"id":{id},"error":{{"message":"invalid_grant"}}}}"#);
                io::stdout().flush().unwrap();
                continue;
            }
            format!(
                r#"{{"account":{{"type":"chatgpt","email":"{email}","planType":"plus"}},"userId":"{email}"}}"#
            )
        } else if line.contains("\"account/rateLimits/read\"") {
            fs::write(home.join("quota.pid"), &pid).unwrap();
            hold(&home.join("hold-quota"));
            if home.join("fail-quota").exists() {
                "{}".into()
            } else if home.join("no-quota").exists() {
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

// This fixture accepts only the five CDP messages used by the desktop adapter.
// It reads prebuilt JSON for test turns and never executes renderer code.
fn serve_fixture_desktop(home: &Path) {
    use std::os::windows::io::FromRawHandle;
    let pair = std::env::args()
        .find_map(|a| {
            a.strip_prefix("--remote-debugging-io-pipes=")
                .map(str::to_string)
        })
        .unwrap();
    let handles: Vec<_> = pair
        .split(',')
        .map(|s| s.parse::<usize>().unwrap())
        .collect();
    let mut input = io::BufReader::new(unsafe { fs::File::from_raw_handle(handles[0] as _) });
    let mut output = unsafe { fs::File::from_raw_handle(handles[1] as _) };
    let config = fs::read_to_string(home.join("mock-cdp")).unwrap();
    let rows: Vec<_> = config
        .lines()
        .map(|line| line.split('|').collect::<Vec<_>>())
        .collect();
    let mut submitted = vec![false; rows.len()];
    let mut interrupted=None::<String>;
    loop {
        let mut bytes = Vec::new();
        if input.read_until(0, &mut bytes).unwrap_or(0) == 0 {
            return;
        }
        let msg = String::from_utf8(bytes).unwrap();
        let id = msg
            .split_once("\"id\":")
            .unwrap()
            .1
            .split(',')
            .next()
            .unwrap();
        let mut quit = false;
        let result = if msg.contains("Target.getTargets") {
            r#"{"targetInfos":[{"type":"page","url":"app://-/index.html","targetId":"fixture"}]}"#
                .to_owned()
        } else if msg.contains("Target.attachToTarget") {
            r#"{"sessionId":"fixture"}"#.into()
        } else if msg.contains("Runtime.evaluate") {
            let payload = if msg.contains(r#"\"op\":\"quit\""#) {
                quit = true;
                r#"{"quitting":true}"#.to_string()
            } else if msg.contains(r#"\"op\":\"open\""#) {
                let row = rows.iter().find(|r| msg.contains(r[0])).unwrap();
                fs::write(home.join("opened-thread"), row[0]).unwrap();
                r#"{"opened":true}"#.to_string()
            } else if msg.contains(r#"\"op\":\"stop\""#) {
                // Only the synthetic active turn may be interrupted. The next
                // desktop reads the same interrupted ID from the same profile.
                let row=&rows[0];
                assert!(submitted[0] && msg.contains(row[0]) && msg.contains(row[2]));
                let next=fs::read_to_string(home.join("next-turn")).unwrap();
                let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
                let stopped=row[5].replace("\"active\":true","\"active\":false")
                    .replace("inProgress","interrupted").replace("\"completed\":null",&format!("\"completed\":{stamp}"));
                let new=row[4].replace(row[2],&next);
                let running=row[5].replace(row[2],&next);
                fs::write(home.join("mock-cdp"),format!("{}|{}|{next}|{stopped}|{new}|{running}",row[0],row[2])).unwrap();
                interrupted=Some(stopped);
                r#"{"stopping":true}"#.into()
            } else if msg.contains(r#"\"op\":\"start\""#) {
                let j = rows.iter().position(|row| msg.contains(row[0])).unwrap();
                assert!(!submitted[j] && msg.contains(rows[j][1]));
                assert_eq!(
                    fs::read(home.join("auth.json")).unwrap(),
                    fs::read(home.join("expected-login")).unwrap()
                );
                let marker=if home.join("next-turn").exists(){rows[j][2].to_string()}else{j.to_string()};
                fs::File::create_new(home.join(format!("submitted-{marker}"))).unwrap();
                submitted[j] = true;
                format!(r#"{{"started":"{}"}}"#, rows[j][2])
            } else {
                let complete = home.join("complete-turns").exists();
                let manual = fs::read_to_string(home.join("manual-turn")).ok();
                let has_manual = |id: &str| manual.as_ref().is_some_and(|t| t.contains(id));
                let states = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| msg.contains(r[0]) || has_manual(r[0]))
                    .map(|(i, r)| {
                        if has_manual(r[0]) {
                            manual.as_deref().unwrap()
                        } else if let Some(s)=interrupted.as_deref().filter(|_| i==0) {
                            s
                        } else if !submitted[i] {
                            r[3]
                        } else if !complete && r.len() > 5 {
                            r[5]
                        } else {
                            r[4]
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                format!(r#"{{"rows":[{states}]}}"#)
            };
            format!(r#"{{"result":{{"value":{payload}}}}}"#)
        } else {
            assert!(msg.contains("Target.detachFromTarget"));
            "{}".into()
        };
        write!(output, "{{\"id\":{id},\"result\":{result}}}\0").unwrap();
        if quit {
            return;
        }
    }
}
