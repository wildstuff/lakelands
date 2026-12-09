//! `lakelands serve` answers `/livez` and `/readyz` from the moment its
//! door is bound, before any lake is open, and runs on the threads its
//! server configuration names; its stdio session reads a borrowed type
//! in the lender as the lender is at each read.

use std::fs;
use std::future::Future;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use lakelands_api::engine::OpenMode;
use lakelands_api::location::Location;
use lakelands_api::seam::Seams;
use lakelands_cli::Opening;

const WAIT: Duration = Duration::from_secs(60);

fn block_on<F: Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(f)
}

fn root(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("serve-ready")
        .join(name)
}

/// A port nothing listens on now.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// `GET path`: its status and body, or none where nothing answers.
fn get(addr: SocketAddr, path: &str) -> Option<(u16, String)> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).ok()?;
    write!(
        s,
        "GET {path} HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\r\n"
    )
    .ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    let status = out.split(' ').nth(1)?.parse().ok()?;
    Some((status, out.split_once("\r\n\r\n")?.1.to_owned()))
}

/// A root with one lake and a door on `port`.
fn made(name: &str, port: u16) -> PathBuf {
    made_with(
        name,
        serde_json::json!({"bind": format!("127.0.0.1:{port}")}),
    )
}

/// A root with one lake and the server section `server`.
fn made_with(name: &str, server: serde_json::Value) -> PathBuf {
    let dir = root(name);
    let _ = fs::remove_dir_all(&dir);
    let bin = env!("CARGO_BIN_EXE_lakelands");
    let run = |args: &[&str]| {
        let out = Command::new(bin)
            .arg("--root")
            .arg(&dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init"]);
    run(&["lake", "new", "finance"]);
    let file = dir.join("lakelands.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    config["server"] = server;
    fs::write(&file, serde_json::to_string_pretty(&config).unwrap()).unwrap();
    dir
}

/// While the primary lake's open is held up the door is up and starting;
/// an open that then fails ends the command, and the door with it.
#[test]
fn the_door_answers_while_the_primary_lake_is_opening_and_ends_with_a_failed_open() {
    const SHUT: u8 = 0;
    const RELEASED: u8 = 1;
    static GATE: AtomicU8 = AtomicU8::new(SHUT);

    let port = free_port();
    let dir = made("held", port);
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let open = |l: Location, m: OpenMode, s: Seams| -> Opening {
        Box::pin(async move {
            while GATE.load(Ordering::SeqCst) == SHUT {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            // The open fails once let go, as a damaged lake's does.
            let _ = (l, m, s);
            Err(lakelands_api::Error::unavailable(
                lakelands_api::error::Situation::Busy {
                    lake: "finance".into(),
                },
            ))
        })
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let argv = [
        "lakelands",
        "--root",
        dir.to_str().unwrap(),
        "serve",
        "--mcp",
    ];
    let probe = async {
        let started = Instant::now();
        let live = loop {
            if let Some(a) = tokio::task::spawn_blocking(move || get(addr, "/livez"))
                .await
                .unwrap()
            {
                break a;
            }
            assert!(started.elapsed() < WAIT, "the door never answered");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert_eq!(live, (200, r#"{"status":"up"}"#.into()));
        let ready = tokio::task::spawn_blocking(move || get(addr, "/readyz"))
            .await
            .unwrap();
        assert_eq!(ready, Some((503, r#"{"status":"starting"}"#.into())));
        GATE.store(RELEASED, Ordering::SeqCst);
    };
    let (code, ()) = block_on(async {
        tokio::join!(lakelands_cli::run(argv, &mut out, &mut err, &open), probe)
    });
    assert_eq!(code, 1, "{}", String::from_utf8_lossy(&err));
    // The command ended with its failed open: no door is left answering.
    assert_eq!(get(addr, "/livez"), None);
}

/// A served lake: `/livez` and `/readyz` answer 200 once every lake is open.
#[test]
fn a_served_lake_is_ready() {
    let port = free_port();
    let dir = made("ready", port);
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let mut server = Command::new(env!("CARGO_BIN_EXE_lakelands"))
        .arg("--root")
        .arg(&dir)
        .args(["serve", "--mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    let ready = loop {
        match get(addr, "/readyz") {
            Some((503, body)) => assert_eq!(body, r#"{"status":"starting"}"#),
            // Not bound yet.
            None => {}
            other => break other,
        }
        assert!(server.try_wait().unwrap().is_none(), "the server ended");
        assert!(started.elapsed() < WAIT, "never ready");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(ready, Some((200, r#"{"status":"ready"}"#.into())));
    assert_eq!(get(addr, "/livez").map(|a| a.0), Some(200));
    drop(server.stdin.take());
    assert!(server.wait().unwrap().success());
}

/// `serve` runs on the threads the server section names, every other
/// command on one.
#[test]
fn serve_runs_on_the_servers_threads_and_every_other_command_on_one() {
    use tokio::runtime::RuntimeFlavor;
    let dir = made_with(
        "threads",
        serde_json::json!({"bind": "127.0.0.1:0", "workers": 3}),
    );
    let on = |args: &[&str]| {
        let argv = ["lakelands", "--root", dir.to_str().unwrap()];
        let r = lakelands_cli::runtime(argv.iter().chain(args)).unwrap();
        (r.handle().runtime_flavor(), r.metrics().num_workers())
    };
    assert_eq!(on(&["serve", "--mcp"]), (RuntimeFlavor::MultiThread, 3));
    for other in [
        &["verify"][..],
        &["export", "--to", "x"],
        &["--help"],
        &["nonsense"],
    ] {
        assert_eq!(on(other).0, RuntimeFlavor::CurrentThread, "{other:?}");
    }
}

/// With a door, every lake beside the primary is opened to write before
/// the stdio session borrows from it: a lake is opened once per process,
/// so a lender opened to read first would leave the door read-only there.
#[test]
fn the_door_opens_its_other_lakes_to_write_before_any_is_lent() {
    use std::sync::Mutex;
    static MODES: Mutex<Vec<OpenMode>> = Mutex::new(Vec::new());

    let port = free_port();
    let dir = made("lent", port);
    let bin = env!("CARGO_BIN_EXE_lakelands");
    let made = Command::new(bin)
        .arg("--root")
        .arg(&dir)
        .args(["lake", "new", "parts"])
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    // The other lake records the mode it is opened in and does not open,
    // so the command ends at the first open the door needs and fails.
    let open = |l: Location, m: OpenMode, s: Seams| -> Opening {
        if l.lake.as_str() != "parts" {
            return lakelands_cli::open_store(l, m, s);
        }
        MODES.lock().unwrap().push(m);
        Box::pin(async move {
            Err(lakelands_api::Error::unavailable(
                lakelands_api::error::Situation::Busy {
                    lake: "parts".into(),
                },
            ))
        })
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let root = dir.to_str().unwrap();
    let argv = [
        "lakelands",
        "--root",
        root,
        "--lake",
        "finance",
        "serve",
        "--mcp",
    ];
    let code = block_on(lakelands_cli::run(argv, &mut out, &mut err, &open));
    assert_eq!(code, 1, "{}", String::from_utf8_lossy(&err));
    let modes = MODES.lock().unwrap().clone();
    assert!(!modes.is_empty(), "the door never opened its other lake");
    assert!(!modes.contains(&OpenMode::Read), "{modes:?}");
}

/// `serve --mcp` holds no lender open across its session: a record the
/// lender is given after the session opened, by another process, is
/// answered at the next borrowed read.
#[test]
fn a_borrowed_read_sees_what_the_lender_was_given_after_the_session_opened() {
    use std::io::{BufRead, BufReader};

    let dir = root("lent-live");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let bin = env!("CARGO_BIN_EXE_lakelands");
    let run = |args: &[&str]| {
        let out = Command::new(bin)
            .arg("--root")
            .arg(&dir)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {err}");
    };
    let bundle = |name: &str, file: &str, yaml: &str| {
        let path = dir.join(name).join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, yaml).unwrap();
        dir.join(name).to_str().unwrap().to_owned()
    };
    let part = |sku: &str, name: &str| {
        let file = dir.join(format!("{sku}.ndjson"));
        let line = format!(
            "{{\"type\": \"part\", \"key\": \"{sku}\", \"fields\": {{\"sku\": \"{sku}\", \"name\": \"{name}\"}}}}\n"
        );
        fs::write(&file, line).unwrap();
        run(&[
            "ingest",
            "--lake",
            "lend",
            file.to_str().unwrap(),
            "--source",
            "stock",
        ]);
    };
    run(&["init"]);
    run(&["lake", "new", "lend"]);
    run(&["lake", "new", "shelf"]);
    let kept = "name: part\nkey: [sku]\nfields:\n  sku: { type: text, authority: source }\n  name: { type: text, authority: source }\n";
    let kept = bundle("lent", "types/part.yaml", kept);
    run(&["apply", "--lake", "lend", &kept]);
    let lent = "name: part\nlender: lend\nkey:\n  sku: text\n";
    let lent = bundle("borrowing", "borrows/part.yaml", lent);
    run(&["apply", "--lake", "shelf", &lent]);
    part("p-1", "bolt");

    let mut server = Command::new(bin)
        .arg("--root")
        .arg(&dir)
        .args(["serve", "--lake", "shelf", "--mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut to = server.stdin.take().unwrap();
    let mut from = BufReader::new(server.stdout.take().unwrap()).lines();
    let mut ask = |id: u32, lines: &[&str]| -> serde_json::Value {
        for line in lines {
            writeln!(to, "{line}").unwrap();
        }
        let answer: serde_json::Value =
            serde_json::from_str(&from.next().unwrap().unwrap()).unwrap();
        assert_eq!(answer["id"], id, "{answer}");
        answer["result"].clone()
    };
    let get = |id: u32, sku: &str| {
        let args = serde_json::json!({"type": "part", "read": "get", "key": sku});
        let call = serde_json::json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": "borrowed", "arguments": args}});
        call.to_string()
    };
    let hello = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#;
    ask(1, &[hello]);
    let r = ask(
        2,
        &[
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            &get(2, "p-1"),
        ],
    );
    assert!(
        r["isError"] != true && r.to_string().contains("bolt"),
        "{r}"
    );

    part("p-2", "washer");
    let r = ask(3, &[&get(3, "p-2")]);
    assert!(
        r["isError"] != true && r.to_string().contains("washer"),
        "{r}"
    );
    drop(ask);
    drop(to);
    assert!(server.wait().unwrap().success());
}
