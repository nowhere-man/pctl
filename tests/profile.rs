use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    process::{Command, Stdio},
    thread,
};
use tempfile::tempdir;

const MIXED: &str = r#"
proxies:
  - {name: JP-01, type: http, server: localhost, port: 3211}
  - {name: US-01, type: trojan, server: localhost, port: 3212}
proxy-groups:
  - {name: Main, type: select, proxies: [JP-01, US-01]}
rules:
  - MATCH,Main
"#;

const GOOD: &str = r#"
mixed-port: 9999
tun:
  enable: true
allow-lan: true
external-controller: 0.0.0.0:9090
proxies:
  - {name: JP-01, type: http, server: localhost, port: 3211}
  - {name: US-01, type: http, server: localhost, port: 3212}
proxy-groups:
  - {name: Main, type: select, proxies: [Auto, JP-01, US-01]}
  - {name: Auto, type: url-test, proxies: [JP-01, US-01]}
  - {name: Web, type: select, proxies: [Main, DIRECT, JP-01, US-01]}
rules:
  - DOMAIN,example.org,Web
  - GEOIP,CN,DIRECT
  - MATCH,Main
"#;

#[test]
fn subscription_isolation_and_rollback() {
    let home = tempdir().unwrap();
    let dir = home.path().join(".config/pctl");
    let bin = home.path().join(".local/bin");
    fs::create_dir_all(&bin).unwrap();
    // No system processes are touched. A real Mihomo validation runs in the smoke test.
    for (name, to) in [
        ("mihomo", "/usr/bin/true"),
        ("launchctl", "/usr/bin/false"),
        ("systemctl", "/usr/bin/false"),
    ] {
        std::os::unix::fs::symlink(to, bin.join(name)).unwrap();
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/?token=placeholder&key=hello+world%2F$test!",
        listener.local_addr().unwrap()
    );
    let server = thread::spawn(move || {
        for body in [
            GOOD,
            &GOOD.replace("Main", "Second"),
            "<html>bad</html>",
            GOOD,
            MIXED,
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            assert!(request.starts_with("GET /?token=placeholder&key=hello+world%2F$test! "));
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        }
    });
    let run = |args: &[&str], success: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pctl"));
        cmd.args(args)
            .env("HOME", home.path())
            .env("XDG_RUNTIME_DIR", home.path().join("run"))
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("http_proxy", "http://127.0.0.1:1")
            .env("no_proxy", "")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        if args == ["sub", "add"] {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(url.as_bytes())
                .unwrap();
        }
        let out = child.wait_with_output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(success, out.status.success(), "{args:?} {err}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(!text.contains("placeholder") && !err.contains("placeholder"));
        text
    };
    run(&["filter", "set", "name=jp|台湾"], true);
    run(&["sub", "add"], true);
    let config = || fs::read_to_string(dir.join("mihomo.yaml")).unwrap();
    let original = config();
    let cache = fs::read_to_string(dir.join("subscriptions/1.yaml")).unwrap();
    assert!(cache.contains("GEOIP,CN,DIRECT"));
    for setting in [
        "log-level: error",
        "ipv6: false",
        "unified-delay: true",
        "tcp-concurrent: true",
        "geo-auto-update: false",
    ] {
        assert!(original.contains(setting), "{setting}");
    }
    assert!(original.contains("DOMAIN,example.org,Web"));
    assert!(original.contains("JP-01") && original.contains("MATCH,Main"));
    for removed in ["9999", "US-01", "Auto", "GEOIP,CN", "0.0.0.0"] {
        assert!(!original.contains(removed));
    }
    assert!(original.contains("enable: false") && original.contains("mixed-port: 7890"));
    run(&["sub", "add"], true);
    assert_eq!(config(), original);
    run(&["sub", "use", "2"], true);
    assert!(config().contains("MATCH,Second"));
    run(&["logs", "level"], false);
    run(&["sub", "add", &url], false);
    let stable = config();
    run(&["sub", "update"], false);
    run(&["filter", "set", "name=NO-MATCH"], false);
    run(&["filter", "set", "["], false);
    assert_eq!(config(), stable);
    assert_eq!(run(&["filter", "show"], true).trim(), "name=jp|台湾");
    run(&["filter", "set", "jp|台湾"], false);
    run(&["filter", "set", "type!=http"], true);
    let mixed = config();
    assert!(mixed.contains("log-level: error"));
    assert!(
        mixed.contains("US-01") && !mixed.contains("JP-01"),
        "{mixed}"
    );
    run(&["sub", "remove", "1"], true);
    assert!(!dir.join("subscriptions/1.yaml").exists());
    let list = run(&["sub", "list"], true);
    assert_eq!(list, "  ID  Host\n* 2   127.0.0.1\n");
    server.join().unwrap();
}
