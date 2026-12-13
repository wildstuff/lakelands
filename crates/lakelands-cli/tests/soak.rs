//! The soak's short mode: the open book served for two minutes on SQLite,
//! its server killed every ten to twenty seconds and stopped cleanly once,
//! every acknowledged write, the reader limited to one partner and the
//! feed checked after each start, and the export verified, imported and
//! read alike once a minute. It holds that the soak still builds and its
//! checks still pass; the 24-hour runs are the `soak` example's. The same
//! runs on PostgreSQL when `LAKELANDS_TEST_PG_URL` names a server
//! (`scripts/conformance.sh pg` runs it), in a database of the soak's own
//! there: it drops every connection to its database, and the one named
//! is other tests'.

#[path = "../examples/soak/driver.rs"]
mod driver;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_short_soak_with_kills_runs_clean() {
    let plan = driver::Plan::short(
        env!("CARGO_BIN_EXE_lakelands").into(),
        env!("CARGO_TARGET_TMPDIR").into(),
    );
    clean_and_measured(&driver::run(plan).await);
}

#[test]
fn a_short_soak_on_postgresql_runs_clean() {
    let named = std::env::var("LAKELANDS_TEST_PG_URL").unwrap_or_default();
    if named.trim().is_empty() {
        return;
    }
    let (server, _) = named
        .trim()
        .rsplit_once('/')
        .expect("a URL names a database");
    let name = format!("lakelands_soak_{}", std::process::id());
    let sql = |sql: String| {
        let mut client = postgres::Client::connect(&named, postgres::NoTls).expect("the server");
        client.batch_execute(&sql).expect("the statement");
    };
    sql(format!("CREATE DATABASE {name}"));
    let plan = driver::Plan {
        engine: driver::Engine::Postgres {
            url: format!("{server}/{name}"),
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
    clean_and_measured(&report);
    sql(format!("DROP DATABASE {name} WITH (FORCE)"));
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
