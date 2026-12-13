//! Temporary bench (measure/apply-sqlite): a host-shaped bundle applied
//! first and wholly in force, on fresh and reopened lakes, memory and SQLite.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use lakelands_api::LakeStore;
use lakelands_api::Location;
use lakelands_api::engine::OpenMode;
use lakelands_api::ontology::{Cardinality, ConstraintDecl, FieldDecl, RelationDecl, StorageKind};
use lakelands_api::seam::Seams;
use lakelands_api::write::Declaration;
use lakelands_core::conformance::fixture::{Lake, reference, type_decl, value_type, write_verb};
use lakelands_engine_mem::MemoryOpener;
use lakelands_engine_sqlite::SqliteOpener;

const TYPES: usize = 87;
const VTS: usize = 20;

/// 20 value types, 87 types (35 of 14 fields, 52 of 13: 1 166 fields), each
/// after the first referring to the one before through a `via` relation and
/// every third with a link-carried many-to-many relation, then 105 verbs.
fn bundle() -> Vec<Declaration> {
    let kinds = [StorageKind::Text, StorageKind::Number, StorageKind::Decimal, StorageKind::Boolean];
    let mut set = Vec::new();
    for v in 0..VTS {
        let mut vt = value_type(&format!("vt{v}"), kinds[v % 4]);
        if v % 4 == 0 && v % 8 == 0 {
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
        let rich = std::env::var_os("BENCH_RICH").is_some();
        if rich {
            for f in fields.iter_mut() {
                f.description = Some(format!("The {} of a t{t}, as the host says it.", f.name));
            }
        }
        let mut ty = type_decl(&format!("t{t}"), fields);
        if rich {
            ty.key = vec!["name".into()];
            ty.description = Some(format!("A record of kind t{t}."));
            ty.constraints.push(ConstraintDecl {
                name: "named".into(),
                holds: "name != ''".into(),
                description: None,
                at_ingest: Default::default(),
                over: None,
                each: None,
            });
        }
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
        set.push(write_verb(&format!("mark{t}"), &format!("t{t}"), "name", "'x'"));
    }
    for t in 0..18 {
        set.push(write_verb(&format!("touch{t}"), &format!("t{t}"), "f1", "true"));
    }
    assert_eq!(set.len(), 212);
    set
}

fn cpu() -> Duration {
    let mut u: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u) };
    let tv = |t: libc::timeval| Duration::new(t.tv_sec as u64, t.tv_usec as u32 * 1000);
    tv(u.ru_utime) + tv(u.ru_stime)
}

#[derive(Clone, Copy, PartialEq)]
enum Eng {
    Mem,
    Sqlite,
}

struct Env {
    eng: Eng,
    mem: Arc<MemoryOpener>,
    root: PathBuf,
}

impl Env {
    fn seams(&self) -> Seams {
        let engine: Arc<dyn lakelands_api::engine::EngineOpener> = match self.eng {
            Eng::Mem => self.mem.clone(),
            Eng::Sqlite => Arc::new(SqliteOpener),
        };
        Seams { engines: vec![engine], ..Seams::default() }
    }
    fn loc(&self, name: &str) -> Location {
        match self.eng {
            Eng::Mem => Location::memory(name),
            // A copied lake keeps the name its template was created under.
            Eng::Sqlite => {
                let lake = if name.starts_with("re_empty") {
                    "tpl_empty"
                } else if name.starts_with("re") {
                    "tpl_full"
                } else {
                    name
                };
                Location::sqlite(lake, self.root.join(name))
            }
        }
    }
    async fn open(&self, name: &str, mode: OpenMode) -> (Arc<dyn LakeStore>, Sample) {
        if self.eng == Eng::Sqlite && mode == OpenMode::Create {
            std::fs::create_dir_all(self.root.join(name)).unwrap();
        }
        lakelands_store::probe::take();
        let (w, c) = (Instant::now(), cpu());
        let s = lakelands_store::open(self.loc(name), self.seams(), mode).await.expect("open");
        let sample = Sample::done(w, c);
        (s, sample)
    }
}

#[derive(Clone)]
struct Sample {
    wall: Duration,
    cpu: Duration,
    phases: Vec<(&'static str, u64)>,
}

impl Sample {
    fn done(w: Instant, c: Duration) -> Sample {
        let (wall, cpu) = (w.elapsed(), cpu() - c);
        Sample { wall, cpu, phases: lakelands_store::probe::take() }
    }
}

async fn apply(store: &Arc<dyn LakeStore>, set: &[Declaration]) -> Sample {
    let l = Lake::of(store.as_ref());
    lakelands_store::probe::take();
    let (w, c) = (Instant::now(), cpu());
    let mut who = l.own.clone();
    if std::env::var_os("BENCH_NARROW").is_some() {
        // a writer of the schema that is not shown one field
        let mut g = lakelands_api::principal::TypeGrants::default();
        g.fields.insert("f1".into(), lakelands_api::principal::Access::None);
        who.grants.types.insert("zz_unheld".into(), g);
    }
    let who = &who;
    lakelands_store::probe::take();
    let (w, c) = (Instant::now(), cpu());
    l.cat.apply(who, set.to_vec()).await.expect("applied");
    Sample::done(w, c)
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

/// The fastest of `runs` by wall time; the least CPU reported alongside.
struct Best {
    wall: Duration,
    cpu: Duration,
    at: Option<Sample>,
}
impl Best {
    fn new() -> Best {
        Best { wall: Duration::MAX, cpu: Duration::MAX, at: None }
    }
    fn add(&mut self, s: Sample) {
        self.cpu = self.cpu.min(s.cpu);
        if s.wall < self.wall {
            self.wall = s.wall;
            self.at = Some(s);
        }
    }
}

fn ms(d: Duration) -> String {
    format!("{:.2}", d.as_secs_f64() * 1e3)
}

fn show(label: &str, b: &Best, rows: &mut Vec<String>) {
    let s = b.at.as_ref().unwrap();
    let ph: Vec<String> = (s.phases.iter())
        .filter(|(_, ns)| *ns > 20_000)
        .map(|(n, ns)| format!("{n}={:.2}", *ns as f64 / 1e6))
        .collect();
    rows.push(format!("{label}\twall {} ms\tcpu {} ms", ms(b.wall), ms(b.cpu)));
    println!("{label}: wall {} ms, cpu {} ms\n    {}", ms(b.wall), ms(b.cpu), ph.join(" "));
}

async fn engine(eng: Eng, set: &[Declaration], root: &Path, rows: &mut Vec<String>) {
    let env = Env { eng, mem: Arc::new(MemoryOpener::new()), root: root.to_path_buf() };
    let tag = match eng { Eng::Mem => "mem", Eng::Sqlite => "sqlite" };
    // fresh first and fresh in force
    let (mut first, mut again) = (Best::new(), Best::new());
    for run in 0..3 {
        let (s, _) = env.open(&format!("fresh{run}"), OpenMode::Create).await;
        first.add(apply(&s, set).await);
        if run == 2 {
            for _ in 0..3 {
                again.add(apply(&s, set).await);
            }
        }
        s.close().await.unwrap();
    }
    show(&format!("{tag} fresh first"), &first, rows);
    show(&format!("{tag} fresh in-force"), &again, rows);
    // templates: empty, and holding the bundle
    let (s, _) = env.open("tpl_empty", OpenMode::Create).await;
    s.close().await.unwrap();
    let (s, _) = env.open("tpl_full", OpenMode::Create).await;
    apply(&s, set).await;
    s.close().await.unwrap();
    let (mut ofirst, mut rfirst, mut ofull, mut rfull) = (Best::new(), Best::new(), Best::new(), Best::new());
    for run in 0..3 {
        // reopened first
        let name = match eng {
            Eng::Sqlite => {
                copy_dir(&root.join("tpl_empty"), &root.join(format!("re_empty{run}")));
                format!("re_empty{run}")
            }
            Eng::Mem => {
                let n = format!("re_empty{run}");
                let (s, _) = env.open(&n, OpenMode::Create).await;
                s.close().await.unwrap();
                n
            }
        };
        let (s, o) = env.open(&name, OpenMode::Write).await;
        ofirst.add(o);
        rfirst.add(apply(&s, set).await);
        s.close().await.unwrap();
        // reopened in force
        let name = match eng {
            Eng::Sqlite => {
                copy_dir(&root.join("tpl_full"), &root.join(format!("re_full{run}")));
                format!("re_full{run}")
            }
            Eng::Mem => "tpl_full".to_string(),
        };
        let (s, o) = env.open(&name, OpenMode::Write).await;
        ofull.add(o);
        let a = apply(&s, set).await;
        let stamped = a.phases.iter().find(|(n, _)| *n == "app.stamp").unwrap().1;
        assert_eq!(stamped, 0, "the in-force apply appended");
        rfull.add(a);
        s.close().await.unwrap();
    }
    show(&format!("{tag} open (empty lake)"), &ofirst, rows);
    show(&format!("{tag} reopened first"), &rfirst, rows);
    show(&format!("{tag} open (lake holding the bundle)"), &ofull, rows);
    show(&format!("{tag} reopened in-force"), &rfull, rows);
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let root = PathBuf::from(std::env::var("BENCH_DIR").expect("BENCH_DIR"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let set = bundle();
    if let Ok(n) = std::env::var("BENCH_LOOP") {
        // profiling: reopen the lake holding the bundle and apply it again, n times
        let env = Env { eng: Eng::Sqlite, mem: Arc::new(MemoryOpener::new()), root: root.clone() };
        let (s, _) = env.open("tpl_full", OpenMode::Create).await;
        apply(&s, &set).await;
        s.close().await.unwrap();
        let only_apply = std::env::var("BENCH_LOOP_FRESH").is_err();
        for i in 0..n.parse::<usize>().unwrap() {
            if only_apply {
                copy_dir(&root.join("tpl_full"), &root.join("re"));
                let (s, _) = env.open("re", OpenMode::Write).await;
                apply(&s, &set).await;
                s.close().await.unwrap();
            } else {
                let (s, _) = env.open(&format!("f{i}"), OpenMode::Create).await;
                apply(&s, &set).await;
                s.close().await.unwrap();
                let _ = std::fs::remove_dir_all(root.join(format!("f{i}")));
            }
        }
        return;
    }
    let mut rows = Vec::new();
    engine(Eng::Mem, &set, &root, &mut rows).await;
    engine(Eng::Sqlite, &set, &root, &mut rows).await;
    println!("---");
    for r in rows {
        println!("{r}");
    }
}
