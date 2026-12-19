//! The measurement bench of record 132 § Linux measurement: a host-shaped
//! bundle applied first on a fresh lake and on a reopened one, and applied
//! again while already in force, on the memory engine and on SQLite.
//!
//! ```sh
//! cargo run --release -p lakelands-store --example apply_bench -- DIR [RUNS]
//! ```
//!
//! `DIR` is a scratch directory on the disk to measure (it is emptied
//! first); `RUNS` is the number of runs of each row, three by default. A row
//! is its fastest run by wall time.
//!
//! `apply_bench DIR 1 PHASE ENGINE` runs one phase of one engine, for
//! counting flushes under `strace -f -c`: `PHASE` is `create` (open a fresh
//! lake, close), `fresh` (create, first apply, close), `reopen` (open the
//! empty lake copy, close) or `reopen-apply` (reopen, first apply, close);
//! `ENGINE` is `mem` or `sqlite`. Each phase unlinks `MARK-open-begins`,
//! `MARK-open-ends`, `MARK-close-begins` and `MARK-close-ends` (not there)
//! in the working directory, to be traced with `-e trace=...,unlink`. A phase's count is its run less the
//! shorter phase it contains.
//!
//! The bench uses only the public door, so it times the outer step. The
//! split of a step into its fold and its commit, and the open's lease, are
//! inside the store and not reachable from here without a seam in the
//! product; the durable step is read as the SQLite step less the memory one,
//! as the record reads it.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use lakelands_api::engine::{EngineOpener, OpenMode};
use lakelands_api::ontology::{Cardinality, FieldDecl, RelationDecl, StorageKind};
use lakelands_api::seam::Seams;
use lakelands_api::write::Declaration;
use lakelands_api::{LakeStore, Location};
use lakelands_conformance::fixture::{Lake, reference, type_decl, value_type, write_verb};
use lakelands_engine_mem::MemoryOpener;
use lakelands_engine_sqlite::SqliteOpener;

const TYPES: usize = 87;
const VTS: usize = 20;

/// 20 value types, 87 types (35 of 14 fields, 52 of 13: 1 166 fields), each
/// after the first referring to the one before through a `via` relation and
/// every third with a link-carried many-to-many relation, then 105 verbs.
fn bundle() -> Vec<Declaration> {
    let kinds = [
        StorageKind::Text,
        StorageKind::Number,
        StorageKind::Decimal,
        StorageKind::Boolean,
    ];
    let mut set = Vec::new();
    for v in 0..VTS {
        let mut vt = value_type(&format!("vt{v}"), kinds[v % 4]);
        if v % 8 == 0 {
            vt.one_of = vec!["a".into(), "b".into(), "c".into()];
        }
        if v % 4 == 2 {
            vt.scale = Some(2);
        }
        set.push(Declaration::ValueType(vt));
    }
    let mut fields_total = 0;
    for t in 0..TYPES {
        let n = if t < 35 { 14 } else { 13 };
        let mut fields = vec![FieldDecl::of("name", StorageKind::Text)];
        if t > 0 {
            fields.push(reference("parent", &format!("t{}", t - 1)));
        }
        let mut j = 0;
        while fields.len() < n {
            let v = (t + j) % VTS;
            let fd = if j % 2 == 0 {
                let mut fd = FieldDecl::of(format!("f{j}").as_str(), kinds[v % 4]);
                fd.ty.value_type = Some(format!("vt{v}").into());
                fd
            } else {
                FieldDecl::of(format!("f{j}").as_str(), kinds[j % 4])
            };
            fields.push(fd);
            j += 1;
        }
        fields_total += fields.len();
        let mut ty = type_decl(&format!("t{t}"), fields);
        if t > 0 {
            ty.relations.push(RelationDecl {
                via: Some("parent".into()),
                ..RelationDecl::to("up", format!("t{}", t - 1))
            });
        }
        if t % 3 == 0 {
            ty.relations.push(RelationDecl {
                cardinality: Cardinality::ManyToMany,
                ..RelationDecl::to("tags", format!("t{}", (t + 7) % TYPES))
            });
        }
        set.push(Declaration::Type(ty));
    }
    assert_eq!(fields_total, 1166);
    for t in 0..TYPES {
        set.push(write_verb(
            &format!("mark{t}"),
            &format!("t{t}"),
            "name",
            "'x'",
        ));
    }
    for t in 0..18 {
        set.push(write_verb(
            &format!("touch{t}"),
            &format!("t{t}"),
            "f1",
            "true",
        ));
    }
    assert_eq!(set.len(), 212);
    set
}

#[derive(Clone, Copy, PartialEq)]
enum Eng {
    Mem,
    Sqlite,
}

impl Eng {
    fn tag(self) -> &'static str {
        match self {
            Eng::Mem => "memory",
            Eng::Sqlite => "sqlite",
        }
    }
}

struct Env {
    eng: Eng,
    mem: Arc<MemoryOpener>,
    root: PathBuf,
}

impl Env {
    fn seams(&self) -> Seams {
        let engine: Arc<dyn EngineOpener> = match self.eng {
            Eng::Mem => self.mem.clone(),
            Eng::Sqlite => Arc::new(SqliteOpener),
        };
        Seams {
            engines: vec![engine],
            ..Seams::default()
        }
    }

    /// The location of a lake. A copied SQLite lake keeps the name its
    /// template was created under, so `lake` is that name.
    fn loc(&self, lake: &str, dir: &str) -> Location {
        match self.eng {
            Eng::Mem => Location::memory(dir),
            Eng::Sqlite => Location::sqlite(lake, self.root.join(dir)),
        }
    }

    async fn open(&self, lake: &str, dir: &str, mode: OpenMode) -> (Arc<dyn LakeStore>, Duration) {
        if self.eng == Eng::Sqlite && mode == OpenMode::Create {
            std::fs::create_dir_all(self.root.join(dir)).unwrap();
        }
        let began = Instant::now();
        let store = lakelands_store::open(self.loc(lake, dir), self.seams(), mode)
            .await
            .expect("open");
        (store, began.elapsed())
    }
}

/// One apply of the bundle, timed.
async fn apply(store: &Arc<dyn LakeStore>, set: &[Declaration]) -> Duration {
    let l = Lake::of(store.as_ref());
    let began = Instant::now();
    l.cat.apply(&l.own, set.to_vec()).await.expect("applied");
    began.elapsed()
}

fn copy_dir(from: &Path, to: &Path) {
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

/// The fastest of the runs of a row, by wall time.
struct Row {
    label: String,
    runs: Vec<Duration>,
}

impl Row {
    fn new(eng: Eng, what: &str) -> Row {
        Row {
            label: format!("{} {what}", eng.tag()),
            runs: Vec::new(),
        }
    }
    fn best(&self) -> Duration {
        self.runs.iter().copied().min().expect("a row has a run")
    }
    fn median(&self) -> Duration {
        let mut r = self.runs.clone();
        r.sort();
        r[r.len() / 2]
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

async fn engine(eng: Eng, set: &[Declaration], root: &Path, runs: usize) -> Vec<Row> {
    let env = Env {
        eng,
        mem: Arc::new(MemoryOpener::new()),
        root: root.join(eng.tag()),
    };
    std::fs::create_dir_all(&env.root).unwrap();
    let mut first = Row::new(eng, "first apply, fresh lake");
    let mut in_force = Row::new(eng, "apply in force, fresh lake");
    for run in 0..runs {
        let name = format!("fresh{run}");
        let (s, _) = env.open(&name, &name, OpenMode::Create).await;
        first.runs.push(apply(&s, set).await);
        in_force.runs.push(apply(&s, set).await);
        s.close().await.unwrap();
    }
    // Templates: an empty lake, and one holding the bundle.
    let (s, _) = env.open("tpl_empty", "tpl_empty", OpenMode::Create).await;
    s.close().await.unwrap();
    let (s, _) = env.open("tpl_full", "tpl_full", OpenMode::Create).await;
    apply(&s, set).await;
    s.close().await.unwrap();

    let mut open_empty = Row::new(eng, "open, empty lake");
    let mut re_first = Row::new(eng, "first apply, reopened lake");
    let mut open_full = Row::new(eng, "open, lake holding the bundle");
    let mut re_force = Row::new(eng, "apply in force, reopened lake");
    for run in 0..runs {
        let (lake, dir) = match eng {
            Eng::Sqlite => {
                let dir = format!("re_empty{run}");
                copy_dir(&env.root.join("tpl_empty"), &env.root.join(&dir));
                ("tpl_empty".to_string(), dir)
            }
            Eng::Mem => {
                let dir = format!("re_empty{run}");
                let (s, _) = env.open(&dir, &dir, OpenMode::Create).await;
                s.close().await.unwrap();
                (dir.clone(), dir)
            }
        };
        let (s, open) = env.open(&lake, &dir, OpenMode::Write).await;
        open_empty.runs.push(open);
        re_first.runs.push(apply(&s, set).await);
        s.close().await.unwrap();

        let (lake, dir) = match eng {
            Eng::Sqlite => {
                let dir = format!("re_full{run}");
                copy_dir(&env.root.join("tpl_full"), &env.root.join(&dir));
                ("tpl_full".to_string(), dir)
            }
            Eng::Mem => ("tpl_full".to_string(), "tpl_full".to_string()),
        };
        let (s, open) = env.open(&lake, &dir, OpenMode::Write).await;
        open_full.runs.push(open);
        re_force.runs.push(apply(&s, set).await);
        s.close().await.unwrap();
    }
    vec![first, in_force, open_empty, re_first, open_full, re_force]
}

/// A marker for `strace -e trace=...,unlink`: an unlink of a file that is
/// not there, named for the point reached, so that a flush is read as
/// before or after it.
fn mark(at: &str) {
    let _ = std::fs::remove_file(format!("MARK-{at}"));
}

/// One phase alone. The setup before the `strace` marker line is not
/// separable, so each phase is its own process run on a prepared tree.
async fn one_phase(eng: Eng, phase: &str, set: &[Declaration], root: &Path) {
    let env = Env {
        eng,
        mem: Arc::new(MemoryOpener::new()),
        root: root.join(eng.tag()),
    };
    std::fs::create_dir_all(&env.root).unwrap();
    match phase {
        "create" | "fresh" => {
            mark("open-begins");
            let (s, _) = env.open("fresh", "fresh", OpenMode::Create).await;
            mark("open-ends");
            if phase == "fresh" {
                apply(&s, set).await;
            }
            mark("close-begins");
            s.close().await.unwrap();
            mark("close-ends");
        }
        "reopen" | "reopen-apply" => {
            // The template is made by a Create open and a close; only the
            // copy's open is the phase.
            let (s, _) = env.open("tpl", "tpl", OpenMode::Create).await;
            s.close().await.unwrap();
            let (lake, dir) = match eng {
                Eng::Sqlite => {
                    copy_dir(&env.root.join("tpl"), &env.root.join("re"));
                    ("tpl", "re")
                }
                Eng::Mem => ("tpl", "tpl"),
            };
            mark("open-begins");
            let (s, _) = env.open(lake, dir, OpenMode::Write).await;
            mark("open-ends");
            if phase == "reopen-apply" {
                apply(&s, set).await;
            }
            mark("close-begins");
            s.close().await.unwrap();
            mark("close-ends");
        }
        _ => panic!("PHASE is create, fresh, reopen or reopen-apply"),
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let mut args = std::env::args().skip(1);
    let root = PathBuf::from(args.next().expect("usage: apply_bench DIR [RUNS]"));
    let runs: usize = args
        .next()
        .map_or(3, |n| n.parse().expect("RUNS is a number"));
    assert!(runs > 0, "RUNS is at least 1");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let set = bundle();
    if let Some(phase) = args.next() {
        let eng = match args.next().as_deref() {
            Some("mem") => Eng::Mem,
            Some("sqlite") => Eng::Sqlite,
            _ => panic!("ENGINE is mem or sqlite"),
        };
        one_phase(eng, &phase, &set, &root).await;
        return;
    }
    let mut rows = engine(Eng::Mem, &set, &root, runs).await;
    rows.extend(engine(Eng::Sqlite, &set, &root, runs).await);
    println!(
        "{:<48}{:>12}{:>12}   runs (ms)",
        "row", "best ms", "median ms"
    );
    for r in &rows {
        let all: Vec<String> = r.runs.iter().map(|d| format!("{:.2}", ms(*d))).collect();
        println!(
            "{:<48}{:>12.2}{:>12.2}   {}",
            r.label,
            ms(r.best()),
            ms(r.median()),
            all.join(" ")
        );
    }
    // The durable step, as the record reads it: SQLite less memory.
    let n = rows.len() / 2;
    println!("---");
    for (m, s) in rows[..n].iter().zip(&rows[n..]) {
        if m.label.contains("apply") {
            let d = ms(s.best()) - ms(m.best());
            println!(
                "durable step, {}: {:.2} ms (sqlite less memory)",
                m.label.trim_start_matches("memory "),
                d
            );
        }
    }
    println!("fold/commit split and open.lease: not reachable from the public door");
}
