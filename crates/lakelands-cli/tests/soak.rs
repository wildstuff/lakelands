//! The soak's short mode: the open book served for two minutes on SQLite,
//! its server killed every ten to twenty seconds and stopped cleanly once,
//! every acknowledged write, the reader limited to one partner and the
//! feed checked after each start, and the export verified, imported and
//! read alike once a minute. It holds that the soak still builds and its
//! checks still pass; the 24-hour runs are the `soak` example's. The same
//! runs on PostgreSQL when `LAKELANDS_TEST_PG_URL` names a server
//! (`scripts/conformance.sh pg` runs it), in a schema of its own, as the
//! other pg tests work: it needs no `CREATEDB`, and it drops only the
//! connections its own lake holds. The SQLite run is given its scratch
//! root as a relative path, as a run by hand often is; the PostgreSQL run
//! holds that each hourly check found the live schema alone (the import's
//! copy dropped once compared) and that a run without a red leaves none.

#[path = "../examples/soak/driver.rs"]
mod driver;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_short_soak_with_kills_runs_clean() {
    let plan = driver::Plan::short(
        env!("CARGO_BIN_EXE_lakelands").into(),
        relative(env!("CARGO_TARGET_TMPDIR").as_ref()),
    );
    assert!(plan.scratch.is_relative(), "{}", plan.scratch.display());
    clean_and_measured(&driver::run(plan).await);
}

/// `to` as a path relative to the working directory: up to the root of
/// the file system, then down to `to`.
fn relative(to: &std::path::Path) -> std::path::PathBuf {
    let here = std::env::current_dir().expect("a working directory");
    let mut path = std::path::PathBuf::new();
    for _ in here.components().skip(1) {
        path.push("..");
    }
    path.extend(to.components().skip(1));
    path
}

#[test]
fn a_short_soak_on_postgresql_runs_clean() {
    let named = std::env::var("LAKELANDS_TEST_PG_URL").unwrap_or_default();
    if named.trim().is_empty() {
        return;
    }
    let plan = driver::Plan {
        engine: driver::Engine::Postgres {
            url: named.trim().to_owned(),
            plain: true,
        },
        ..driver::Plan::short(
            env!("CARGO_BIN_EXE_lakelands").into(),
            env!("CARGO_TARGET_TMPDIR").into(),
        )
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("a runtime");
    let report = runtime.block_on(driver::run(plan));
    drop(runtime);
    // The soak's lakes, the live one and the import checks': a run without
    // a red drops them all. Any still there are dropped here and fail it.
    let url = named.trim().to_owned();
    let prefix = format!("lakelands_soak_{}_", std::process::id());
    let mut client = postgres::Client::connect(&url, postgres::NoTls).expect("the server");
    let left = client
        .query(
            "SELECT nspname FROM pg_namespace WHERE starts_with(nspname, $1)",
            &[&prefix],
        )
        .expect("the schemas");
    let schemas: Vec<(String, String)> = left.iter().map(|r| (url.clone(), r.get(0))).collect();
    let names: Vec<String> = schemas.iter().map(|(_, s)| s.clone()).collect();
    lakelands_test_pg::drop_all_off_thread(schemas);
    clean_and_measured(&report);
    assert!(names.is_empty(), "a clean run left its schemas: {names:?}");
    // Each hourly check found the live schema alone: the copy it
    // imported was dropped once compared.
    let json = report.json();
    let checks = (json["lines"].as_array().into_iter().flatten()).filter(|l| l["what"] == "check");
    for c in checks {
        assert_eq!(c["data"]["schemas"], 1, "{c}");
    }
}

/// No red, and at least one check, each with its measurements.
fn clean_and_measured(report: &driver::Report) {
    assert!(report.red().is_none(), "{}", report.json());
    // Each check measures the lake's size and, on Linux, the server's
    // memory, split: the driver reads it from `/proc`, which no other
    // system has.
    let json = report.json();
    let checks: Vec<_> = (json["lines"].as_array().into_iter().flatten())
        .filter(|l| l["what"] == "check")
        .collect();
    let measured = |c: &&serde_json::Value| {
        let (memory, size) = (&c["data"]["memory"], c["data"]["size_bytes"].as_u64());
        let memory_read = ["rss_kib", "anon_kib", "file_kib"]
            .iter()
            .all(|k| memory[k].as_u64().is_some());
        (memory_read || !cfg!(target_os = "linux")) && size.is_some_and(|b| b > 0)
    };
    assert!(!checks.is_empty() && checks.iter().all(measured), "{json}");
}

/// A kill already sent when the drop comes cannot be cancelled: the drop
/// waits for it and finds the server gone, where a bare abort and a look
/// at `alive` would drop onto a process the kill has ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kill_in_flight_stops_the_drop() {
    let child = tokio::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .expect("a child");
    let mut server = driver::Server::around(child);
    let pid = server.pid.to_string();
    let mut killer = tokio::spawn(async move {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let _ = std::process::Command::new("kill")
            .args(["-KILL", &pid])
            .status();
    });
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert!(!driver::ready_to_drop(&mut killer, &mut server).await);
}
