//! The Lakelands root: a directory the operator names, holding the
//! configuration (`lakelands.json`) and one location per lake
//! (`lakes/<id>.json`).
//!
//! Everything the CLI knows comes from these files and its flags; it
//! reads no environment variable.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lakelands_api::engine::OpenMode;
use lakelands_api::id::LakeId;
use lakelands_api::location::{EngineConfig, Location, PgTlsMode};
use lakelands_api::principal::{Grants, Principal, PrincipalKind, WriteContext};
use lakelands_api::seam::{Credential, EmbedBackend, PrincipalResolver, Seams};
use lakelands_server::HttpConfig;
use lakelands_server::resolver::{Entry, StaticResolver};
use serde::{Deserialize, Serialize};

use crate::say::Failure;

/// The configuration file's name, in the root.
pub const CONFIG: &str = "lakelands.json";

/// The root's configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The configuration format's version.
    pub lakelands: u32,
    /// The id the CLI acts as when no `--as` is given: the lake's owner,
    /// holding every grant.
    pub owner: String,
    /// Other principals, for `--as <name>` and for the server's callers.
    #[serde(default)]
    pub principals: Vec<Entry>,
    /// The HTTP door: where it listens and which browser origins may
    /// call it. Absent until the operator configures a server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<HttpConfig>,
    /// The function backings that reach outside the lake, and what each
    /// may reach: the hosts `http` may call, the commands `exec` may run.
    /// Absent, a lake computes its fields with `expr` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backings: Option<lakelands_backings::Config>,
    /// The embedding client: the endpoint, model and vector length a
    /// hybrid search embeds its text through. Absent, no backend is
    /// bound and search ranks lexically.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embed: Option<lakelands_backings::EmbedConfig>,
    /// The webhook endpoints `serve` delivers fired triggers and object-set
    /// changes to. Absent, nothing is delivered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deliver: Option<lakelands_backings::DeliverConfig>,
    /// The ticker: how often `serve` looks whether a lake's date, read in
    /// the lake's own zone, rolled over, to age each lake it writes once a
    /// day. Absent, `serve` ages nothing, and aging is
    /// `lakelands age --today` or the host's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aging: Option<crate::ticker::AgingConfig>,
    /// The mirrors: which types of which lake `serve` copies into which
    /// other lake of this root, read as which principal. Absent, nothing
    /// is mirrored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror: Option<crate::mirror::MirrorConfig>,
    /// The standby: `serve` opens each lake beside its writer, follows
    /// its log and takes the lease once the writer is gone. Absent,
    /// `serve` takes each lease at its open and is refused where another
    /// process holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standby: Option<StandbyConfig>,
    /// The key store that seals a source's values of erasable fields:
    /// `lakelands-backings`' file keyring, one file per lake in a directory
    /// outside every lake's. Absent, no key store is bound, and a value
    /// that would be sealed is refused
    /// (`docs/decisions/058-a-source-may-be-forgotten.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<KeysConfig>,
    /// Where `lake new` makes a SQLite lake's directory, relative to the
    /// root where it is relative: `lakes` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lakes_dir: Option<PathBuf>,
    /// Where `export` writes when it is given no `--to`, as `lakes_dir`:
    /// `exports` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exports_dir: Option<PathBuf>,
    /// Where backups are to be kept, as `lakes_dir`: `backups` when
    /// absent. Nothing writes there yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backups_dir: Option<PathBuf>,
}

/// The `standby` section of a root's `lakelands.json`
/// (`docs/decisions/076-a-lake-keeps-one-writer-and-a-dataset-that-outgrows-it-becomes-several-lakes.md`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandbyConfig {
    /// How often a standby asks whether its lake's lease is free, in
    /// milliseconds. Only the lease's lock says the writer is gone: no
    /// wait takes the lease from a writer that holds it.
    #[serde(default = "default_try")]
    pub try_millis: u64,
}

fn default_try() -> u64 {
    1000
}

impl StandbyConfig {
    /// How often a standby tries the lease.
    pub fn every(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.try_millis.max(1))
    }
}

/// Where the root's key store keeps its keys.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeysConfig {
    /// The keyring's directory, relative to the root where it is relative.
    pub keyring: PathBuf,
}

/// An opened root.
pub struct Root {
    /// Its directory, as the operator named it.
    pub dir: PathBuf,
    /// Its configuration.
    pub config: Config,
    /// The embedding client its configuration names, built when the root
    /// was opened.
    embed: Option<Arc<dyn EmbedBackend>>,
}

fn show(p: &Path) -> String {
    p.display().to_string()
}

/// The name of the principal whose grant stops a configuration's `text`
/// being read, where a grant is what stops it: the reader of a grant does not
/// know whose it is, so the file is read again for the place it stopped at.
fn grant_holder(text: &str) -> Option<String> {
    use serde_path_to_error::Segment;
    // The strict read says where a positional grant sits, which the plain
    // read does not refuse; it sorts a map's keys, but a principal's index
    // in its lake's list is a sequence's, and keeps its place.
    let file: serde_json::Value = serde_json::from_str(text).ok()?;
    let refused = lakelands_api::strict::read::<Config>(file.clone()).err()?;
    let place: Vec<&Segment> = refused.path().iter().collect();
    let [
        Segment::Map { key: list },
        Segment::Seq { index },
        Segment::Map { key: field },
        ..,
    ] = place[..]
    else {
        return None;
    };
    if list != "principals" || field != "grants" {
        return None;
    }
    let name = file.get(list)?.get(index)?.get("name")?.as_str()?;
    Some(name.to_owned())
}

/// The first key a map of a principal's grant repeats in a configuration's
/// `text`, with the principal's name: a map keeps its last value for a key
/// written twice, so a restriction written first would drop without a word.
/// A `serde_json::Value` cannot tell: it has kept the last value by then, so
/// the text is walked as it is read.
fn repeated_in_a_grant(text: &str) -> Option<(String, String)> {
    use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
    use std::cell::RefCell;

    type Found = RefCell<Option<(Vec<String>, String)>>;
    struct Walk<'a> {
        path: Vec<String>,
        found: &'a Found,
    }
    impl<'de> DeserializeSeed<'de> for Walk<'_> {
        type Value = ();
        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
            d.deserialize_any(self)
        }
    }
    impl<'de> Visitor<'de> for Walk<'_> {
        type Value = ();
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("any JSON")
        }
        fn visit_bool<E>(self, _: bool) -> Result<(), E> {
            Ok(())
        }
        fn visit_i64<E>(self, _: i64) -> Result<(), E> {
            Ok(())
        }
        fn visit_u64<E>(self, _: u64) -> Result<(), E> {
            Ok(())
        }
        fn visit_f64<E>(self, _: f64) -> Result<(), E> {
            Ok(())
        }
        fn visit_str<E>(self, _: &str) -> Result<(), E> {
            Ok(())
        }
        fn visit_unit<E>(self) -> Result<(), E> {
            Ok(())
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
            let mut index = 0;
            loop {
                let mut path = self.path.clone();
                path.push(index.to_string());
                let next = Walk {
                    path,
                    found: self.found,
                };
                if seq.next_element_seed(next)?.is_none() {
                    return Ok(());
                }
                index += 1;
            }
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            let mut seen = BTreeSet::new();
            while let Some(key) = map.next_key::<String>()? {
                // Only a repeat inside a principal's grant counts: one met
                // earlier elsewhere must not hide a later one in a grant.
                let in_a_grant = matches!(
                    &self.path[..],
                    [list, _, field, ..] if list == "principals" && field == "grants"
                );
                if !seen.insert(key.clone()) && in_a_grant {
                    let mut found = self.found.borrow_mut();
                    if found.is_none() {
                        *found = Some((self.path.clone(), key.clone()));
                    }
                }
                let mut path = self.path.clone();
                path.push(key);
                map.next_value_seed(Walk {
                    path,
                    found: self.found,
                })?;
            }
            Ok(())
        }
    }

    let found = Found::default();
    let read = &mut serde_json::Deserializer::from_str(text);
    DeserializeSeed::deserialize(
        Walk {
            path: Vec::new(),
            found: &found,
        },
        read,
    )
    .ok()?;
    let (path, key) = found.into_inner()?;
    let [list, index, field, ..] = &path[..] else {
        return None;
    };
    if list != "principals" || field != "grants" {
        return None;
    }
    let file: serde_json::Value = serde_json::from_str(text).ok()?;
    let name = file
        .get(list)?
        .get(index.parse::<usize>().ok()?)?
        .get("name")?;
    Some((name.as_str()?.to_owned(), key))
}

/// Create a root. Refuses to overwrite an existing one.
pub fn init(dir: &Path, owner: &str) -> Result<(), Failure> {
    let file = dir.join(CONFIG);
    if file.exists() {
        return Err(Failure::new(
            format!(
                "{} already holds a Lakelands root; nothing was changed",
                show(dir)
            ),
            "to start another root, name a directory without a lakelands.json",
        ));
    }
    let config = Config {
        lakelands: 1,
        owner: owner.to_owned(),
        principals: Vec::new(),
        server: None,
        backings: None,
        embed: None,
        deliver: None,
        aging: None,
        mirror: None,
        standby: None,
        keys: None,
        lakes_dir: None,
        exports_dir: None,
        backups_dir: None,
    };
    fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    write_new(&file, &config)?;
    fs::create_dir_all(dir.join("lakes")).map_err(|e| io(dir, e))
}

/// `path` with its links followed and its `.` and `..` taken out: its
/// longest part that exists, canonical, and the rest as named, so a
/// keyring not made yet is judged where it will be.
fn canonical(path: &Path) -> PathBuf {
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let mut at = path.to_path_buf();
    let mut out = loop {
        if let Ok(real) = at.canonicalize() {
            break real;
        }
        match at.components().next_back() {
            Some(last) => rest.push(last.as_os_str().to_owned()),
            None => break at.clone(),
        }
        if !at.pop() {
            break PathBuf::new();
        }
    };
    for part in rest.into_iter().rev() {
        match part.to_str() {
            Some("..") => {
                out.pop();
            }
            Some(".") => {}
            _ => out.push(part),
        }
    }
    out
}

/// Write a JSON file that must not exist yet.
fn write_new<T: Serialize>(file: &Path, value: &T) -> Result<(), Failure> {
    let mut text = serde_json::to_string_pretty(value).expect("configuration serialises");
    text.push('\n');
    let mut open = fs::OpenOptions::new();
    open.write(true).create_new(true);
    // A location may hold a database password: its operator's alone.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    match open.open(file) {
        Ok(mut f) => std::io::Write::write_all(&mut f, text.as_bytes()).map_err(|e| io(file, e)),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(Failure::new(
            format!("{} exists already; nothing was changed", show(file)),
            "remove it first if you mean to replace it",
        )),
        Err(e) => Err(io(file, e)),
    }
}

fn io(p: &Path, e: std::io::Error) -> Failure {
    Failure::new(
        format!("could not use {}: {e}", show(p)),
        "check that the path exists and that you may read and write it",
    )
}

/// What `lake new --engine postgres` is given: the database's URL, which
/// the location file then holds in plain text, and its schema and TLS.
#[derive(Default)]
pub struct PgNew {
    pub url: Option<String>,
    pub schema: Option<String>,
    pub tls_disabled: bool,
    pub ca_file: Option<PathBuf>,
}

impl PgNew {
    /// Whether any member was given.
    fn given(&self) -> bool {
        self.url.is_some() || self.schema.is_some() || self.tls_disabled || self.ca_file.is_some()
    }

    /// The location of lake `id` in PostgreSQL, from what was given.
    fn location(&self, id: &str) -> Result<Location, Failure> {
        if !cfg!(feature = "pg") {
            return Err(Failure::new(
                "this build of lakelands has no PostgreSQL engine",
                "build it with the `pg` feature, or choose `sqlite` or `memory`",
            ));
        }
        let Some(url) = &self.url else {
            return Err(Failure::new(
                "a PostgreSQL lake needs `--url`",
                "name the database, as `--url postgres://user@host/database`; the location file holds the URL, password included, as plain text",
            ));
        };
        if self.tls_disabled && self.ca_file.is_some() {
            return Err(Failure::new(
                "`--no-tls` and `--ca-file` contradict each other",
                "a CA file verifies a TLS connection: leave one of them out",
            ));
        }
        let mut location = Location::postgres(id, url.clone());
        if let EngineConfig::Postgres { schema, tls, .. } = &mut location.engine {
            schema.clone_from(&self.schema);
            if self.tls_disabled {
                tls.mode = PgTlsMode::Disable;
            }
            tls.ca_file.clone_from(&self.ca_file);
        }
        Ok(location)
    }
}

impl Root {
    /// What the root plugs into every lake it opens: the function
    /// backings its configuration allows and its embedding client. The
    /// opener adds the engines.
    pub fn seams(&self) -> Seams {
        Seams {
            backings: self
                .config
                .backings
                .as_ref()
                .map(|b| {
                    // `ca_file` is the root's, as the embedding client's is.
                    let mut b = b.clone();
                    if let Some(http) = &mut b.http {
                        http.ca_file = http.ca_file.take().map(|f| self.dir.join(f));
                    }
                    lakelands_backings::backings(&b)
                })
                .unwrap_or_default(),
            embed: self.embed.clone(),
            // `sys.mirror`, for the lakes a mirror writes into.
            vocabulary: self.config.mirror.as_ref().map(|m| {
                Arc::new(crate::mirror::MirrorVocabulary::of(m))
                    as Arc<dyn lakelands_api::seam::SystemVocabulary>
            }),
            keys: self.keyring().map(|dir| {
                Arc::new(lakelands_backings::keyring::FileKeyring::new(dir))
                    as Arc<dyn lakelands_api::seam::KeyStore>
            }),
            ..Seams::default()
        }
    }

    /// Where `export` writes lake `lake` when it is given no `--to`: a
    /// directory of its own in `exports_dir`, named by the time, in UTC.
    pub fn export_dir(&self, lake: &LakeId) -> PathBuf {
        use crate::ticker::Clock as _;
        let now = crate::ticker::SystemClock.now().to_string();
        let stamp: String = (now[..19].chars())
            .filter(|c| *c != '-' && *c != ':')
            .collect();
        let exports = self.config.exports_dir.as_deref();
        let exports = self.dir.join(exports.unwrap_or(Path::new("exports")));
        exports.join(format!("{lake}-{stamp}Z"))
    }

    /// The keyring's directory, where `keys` names one.
    fn keyring(&self) -> Option<PathBuf> {
        let named = &self.config.keys.as_ref()?.keyring;
        Some(match named.is_relative() {
            true => self.dir.join(named),
            false => named.clone(),
        })
    }

    /// A keyring inside a lake's directory, or its projection's, would go
    /// wherever the lake's files go, a backup or a copy, and a destroyed key
    /// with them: it is refused (058).
    fn keyring_outside_the_lakes(&self) -> Result<(), Failure> {
        let Some(keyring) = self.keyring() else {
            return Ok(());
        };
        let keyring = canonical(&keyring);
        if let Some(lake) = self.lake_holding(&keyring)? {
            return Err(Failure::new(
                format!(
                    "the keyring {} is inside the lake `{lake}`'s directory",
                    show(&keyring)
                ),
                "name a keyring directory outside every lake's, in the keys section of the configuration",
            ));
        }
        Ok(())
    }

    /// The lake whose directory holds `path`, canonical, if one does.
    fn lake_holding(&self, path: &Path) -> Result<Option<String>, Failure> {
        for lake in self.lakes() {
            let EngineConfig::Sqlite {
                dir,
                projection_dir,
                ..
            } = self.location(Some(&lake))?.engine
            else {
                continue;
            };
            if std::iter::once(dir)
                .chain(projection_dir)
                .any(|dir| path.starts_with(canonical(&dir)))
            {
                return Ok(Some(lake));
            }
        }
        Ok(None)
    }

    /// The root's file keyring, where `keys` names one.
    pub fn file_keyring(&self) -> Option<lakelands_backings::keyring::FileKeyring> {
        self.keyring()
            .map(lakelands_backings::keyring::FileKeyring::new)
    }

    /// A copy of a lake's keys is kept apart from its backup, neither
    /// directory inside the other, outside every lake's directory, and
    /// apart from the keyring's own: a backup that holds both holds what
    /// forgetting destroys
    /// (`docs/decisions/077-a-backup-is-an-export-that-grows.md`), and a
    /// copy written over the live keyring breaks a running serve's writes.
    pub fn keys_apart(&self, keys: &Path, backup: &Path) -> Result<(), Failure> {
        let (keys, backup) = (canonical(keys), canonical(backup));
        let todo = "keep the keys' copy in a directory of its own, apart from the backup, the \
                    keyring and every lake's directory";
        if keys.starts_with(&backup) || backup.starts_with(&keys) {
            let what = format!(
                "the keys' directory {} and the backup's {} are one inside the other",
                show(&keys),
                show(&backup)
            );
            return Err(Failure::new(what, todo));
        }
        if self.keyring().map(|ring| canonical(&ring)) == Some(keys.clone()) {
            let what = format!(
                "the keys' directory {} is the keyring's own: the copy would replace the live \
                 file under a running serve's open connection, and its next write would fail",
                show(&keys)
            );
            return Err(Failure::new(what, todo));
        }
        self.outside_the_lakes(&keys, "keys'")
    }

    /// A backup, and a copy of a lake's keys, are written outside every
    /// lake's directory: a run into one would write into the files its
    /// writer appends to.
    pub fn outside_the_lakes(&self, dir: &Path, whose: &str) -> Result<(), Failure> {
        let dir = canonical(dir);
        if let Some(lake) = self.lake_holding(&dir)? {
            let what = format!(
                "the {whose} directory {} is inside the lake `{lake}`'s directory",
                show(&dir)
            );
            let todo = "name a directory of its own, outside every lake's directory";
            return Err(Failure::new(what, todo));
        }
        Ok(())
    }

    /// Open the root in `dir`.
    pub fn open(dir: &Path) -> Result<Root, Failure> {
        let root = Root::open_to_add_a_lake(dir)?;
        root.keyring_outside_the_lakes()?;
        root.deliver_to_held_lakes()?;
        root.mirror_held_lakes()?;
        Ok(root)
    }

    /// Open the root in `dir` to create a lake in it: as [`Root::open`],
    /// except that a `deliver` endpoint may name the lake not created yet.
    pub fn open_to_add_a_lake(dir: &Path) -> Result<Root, Failure> {
        let file = dir.join(CONFIG);
        let text = match fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Err(Failure::new(
                    format!("{} is not a Lakelands root (it has no {CONFIG})", show(dir)),
                    format!(
                        "run `lakelands init {}` first, or name the root with --root",
                        show(dir)
                    ),
                ));
            }
            Err(e) => return Err(io(&file, e)),
        };
        if let Some((name, key)) = repeated_in_a_grant(&text) {
            return Err(Failure::new(
                format!(
                    "{}: the grant of principal `{name}` repeats the key `{key}`",
                    show(&file)
                ),
                "write each key of a grant once: a repeated key keeps its last value, so a \
                 restriction written first would drop instead of stopping the root",
            ));
        }
        if let Some(why) = crate::ticker::AgingConfig::gone(&text) {
            return Err(Failure::new(
                format!("{}: {why}", show(&file)),
                "remove `utc_offset` from the aging section, and name each lake's zone with \
                 `lakelands settings set zone <IANA name>`, as `Europe/Berlin`",
            ));
        }
        let config: Config =
            lakelands_api::strict::from_str(&text).map_err(|e| match grant_holder(&text) {
            Some(name) => Failure::new(
                format!(
                    "{}: the grant of principal `{name}` is not understood: {e}",
                    show(&file)
                ),
                "correct the grant: a grant narrows what a principal may do, so one that is not \
                 understood stops the root instead of dropping a restriction",
            ),
            None => Failure::new(
                format!("{} is not a valid configuration: {e}", show(&file)),
                "correct the file; `lakelands init` writes a valid one to start from",
            ),
        })?;
        if let Some(server) = &config.server {
            server.check(&config.principals).map_err(|why| {
                Failure::new(
                    format!("{}: {why}", show(&file)),
                    "fix the server section of the configuration: give each host keys of its \
                     own",
                )
            })?;
        }
        if let Some(backings) = &config.backings {
            backings.check().map_err(|why| {
                Failure::new(
                    format!("{}: {why}", show(&file)),
                    "fix the backings section of the configuration",
                )
            })?;
        }
        if let Some(aging) = &config.aging {
            aging.check().map_err(|why| {
                Failure::new(
                    format!("{}: {why}", show(&file)),
                    "fix the aging section of the configuration",
                )
            })?;
        }
        if let Some(mirror) = &config.mirror {
            mirror.check().map_err(|why| {
                Failure::new(
                    format!("{}: {why}", show(&file)),
                    "fix the mirror section of the configuration",
                )
            })?;
        }
        if let Some(deliver) = &config.deliver {
            deliver.check().map_err(|why| {
                Failure::new(
                    format!("{}: {why}", show(&file)),
                    "fix the deliver section of the configuration",
                )
            })?;
        }
        // The client is built now, reading its key file, so a key that
        // cannot be read stops the command before it serves anything.
        // Its paths are the root's, whatever the working directory.
        let embed = match &config.embed {
            None => None,
            Some(c) => {
                let client = lakelands_backings::Embed::new(c.clone(), dir).map_err(|why| {
                    Failure::new(
                        format!("{}: {why}", show(&file)),
                        "fix the embed section of the configuration, or remove it to search \
                         lexically",
                    )
                })?;
                Some(Arc::new(client) as Arc<dyn EmbedBackend>)
            }
        };
        Ok(Root {
            dir: dir.to_owned(),
            config,
            embed,
        })
    }

    fn lake_file(&self, lake: &str) -> PathBuf {
        self.dir.join("lakes").join(format!("{lake}.json"))
    }

    /// Write a new lake's location, starting it in `zone` where one is
    /// given (101). Refuses to overwrite one, and a zone the database does
    /// not name.
    pub fn new_lake(
        &self,
        id: &str,
        engine: &str,
        pg: &PgNew,
        zone: Option<String>,
    ) -> Result<Location, Failure> {
        let valid = lakelands_core::names::is_lake_id(id);
        if !valid {
            return Err(Failure::new(
                format!("`{id}` cannot name a lake"),
                "use up to 63 lower-case letters, digits, `-` and `_`, starting with a letter or a digit",
            ));
        }
        let file = self.lake_file(id);
        if file.exists() {
            return Err(Failure::new(
                format!(
                    "lake `{id}` exists already in {}; nothing was changed",
                    show(&self.dir)
                ),
                "choose another name, or keep working with the lake that is there",
            ));
        }
        if engine != "postgres" && pg.given() {
            return Err(Failure::new(
                format!(
                    "`--url`, `--schema`, `--no-tls` and `--ca-file` are for `postgres`, not `{engine}`"
                ),
                "leave them out, or choose `--engine postgres`",
            ));
        }
        if let Some(zone) = zone
            .as_deref()
            .filter(|z| !lakelands_api::expr::zone::known(z))
        {
            return Err(Failure::new(
                format!("`{zone}` is not a time zone the IANA time-zone database names"),
                "name one as the database does, as `Europe/Berlin` or `America/New_York`, or \
                 leave `--zone` out for UTC",
            ));
        }
        let mut location = match engine {
            "sqlite" => {
                let lakes = self.config.lakes_dir.as_deref();
                Location::sqlite(id, lakes.unwrap_or(Path::new("lakes")).join(id))
            }
            "memory" => Location::memory(id),
            "postgres" => pg.location(id)?,
            other => {
                return Err(Failure::new(
                    format!("there is no engine `{other}`"),
                    "choose `sqlite` (kept on disk), `postgres` (in a database) or `memory` (gone when the process ends)",
                ));
            }
        };
        location.zone = zone;
        fs::create_dir_all(self.dir.join("lakes")).map_err(|e| io(&self.dir, e))?;
        write_new(&file, &location)?;
        Ok(location)
    }

    /// Refuse a `deliver` endpoint naming a lake the root does not hold:
    /// a misspelt name would otherwise deliver nothing without a word.
    fn deliver_to_held_lakes(&self) -> Result<(), Failure> {
        let Some(deliver) = &self.config.deliver else {
            return Ok(());
        };
        let held = self.lakes();
        for e in &deliver.endpoints {
            if let Some(lake) = e.lakes.iter().find(|l| !held.contains(l)) {
                return Err(Failure::new(
                    format!(
                        "{}: the endpoint `{}` names the lake `{lake}`, which this root does \
                         not hold",
                        show(&self.dir.join(CONFIG)),
                        e.name
                    ),
                    "fix the deliver section of the configuration, or create the lake with \
                     `lakelands lake new`",
                ));
            }
        }
        Ok(())
    }

    /// Refuse a mirror connection naming a lake the root does not hold or
    /// a principal it does not list: either would mirror nothing without a
    /// word.
    fn mirror_held_lakes(&self) -> Result<(), Failure> {
        let Some(mirror) = &self.config.mirror else {
            return Ok(());
        };
        let held = self.lakes();
        let fix = "fix the mirror section of the configuration, or create the lake with \
                   `lakelands lake new`";
        for c in &mirror.connections {
            for lake in [&c.source, &c.target] {
                if !held.contains(lake) {
                    return Err(Failure::new(
                        format!(
                            "{}: the connection `{}` names the lake `{lake}`, which this root \
                             does not hold",
                            show(&self.dir.join(CONFIG)),
                            c.name
                        ),
                        fix,
                    ));
                }
            }
            let entry = self
                .config
                .principals
                .iter()
                .find(|p| p.name == c.principal);
            if let Some(entry) = entry {
                crate::mirror::may_keep_position(&entry.grants).map_err(|why| {
                    Failure::new(
                        format!(
                            "{}: the connection `{}` reads as `{}`: {why}",
                            show(&self.dir.join(CONFIG)),
                            c.name,
                            c.principal
                        ),
                        "grant the principal write on `sys.mirror` in the configuration",
                    )
                })?;
            }
            if entry.is_none() {
                return Err(Failure::new(
                    format!(
                        "{}: the connection `{}` reads as `{}`, which is not one of the root's \
                         principals",
                        show(&self.dir.join(CONFIG)),
                        c.name,
                        c.principal
                    ),
                    "add the principal to the configuration, with the grants the mirror needs \
                     in both lakes",
                ));
            }
        }
        Ok(())
    }

    /// Tell, on standard error, each type a grant names that none of the
    /// `held` lakes its principal addresses declares, for the principal
    /// `only` names or for every one. A grant may be written before its type
    /// is declared and stands under a renamed type's old name, so this is no
    /// refusal; each is told at every start until a lake declares the name
    /// (`006 § A grant that is not understood stops the root`).
    pub async fn tell_undeclared(
        &self,
        held: &[Arc<dyn lakelands_api::LakeStore>],
        only: Option<&str>,
    ) {
        let named = |e: &&Entry| only.is_none_or(|name| name == e.name);
        let whom: Vec<&Entry> = self.config.principals.iter().filter(named).collect();
        if whom.iter().all(|e| e.grants.types.is_empty()) {
            return;
        }
        let mut declared = Vec::new();
        for store in held {
            let lake = store.lake();
            let catalog = store.catalog(WriteContext::default());
            match catalog
                .describe(&self.owner(lake), Default::default())
                .await
            {
                Ok(told) => {
                    let types: BTreeMap<_, BTreeSet<_>> = told
                        .data
                        .types
                        .into_iter()
                        .map(|t| (t.name, t.fields.into_iter().map(|f| f.name).collect()))
                        .collect();
                    declared.push((lake, types));
                }
                Err(e) => eprintln!("lakelands: the grants were not checked against `{lake}`: {e}"),
            }
        }
        for entry in whom {
            let lakes = || declared.iter().filter(|d| entry.addresses(d.0));
            let list = lakes().map(|d| format!("`{}`", d.0)).collect::<Vec<_>>();
            for (ty, grant) in &entry.grants.types {
                if !list.is_empty() && !lakes().any(|d| d.1.contains_key(ty)) {
                    eprintln!(
                        "lakelands: the grant of principal `{}` on `{ty}` names a type none of \
                         these lakes declares: {}. It has no effect until one does, unless the \
                         name is a renamed type's old one",
                        entry.name,
                        list.join(", ")
                    );
                    continue;
                }
                let hidden = grant.hide_where.iter().flat_map(|h| h.fields.keys());
                for field in grant.fields.keys().chain(hidden).collect::<BTreeSet<_>>() {
                    if !list.is_empty()
                        && !lakes().any(|d| d.1.get(ty).is_some_and(|f| f.contains(field)))
                    {
                        eprintln!(
                            "lakelands: the grant of principal `{}` on `{ty}` names a field `{field}` \
                             that the type declares in none of these lakes: {}. It has no effect \
                             until one does, unless the name is a renamed field's old one",
                            entry.name,
                            list.join(", ")
                        );
                    }
                }
            }
        }
    }

    /// Start a mirror for every connection whose target lake is among
    /// `lakes`, opening its source lake to read when this process does not
    /// hold it yet. Each runs until the process ends. A connection whose
    /// target is held here but not as its writer, or that cannot start
    /// (see `Mirror::new`), stops the command before it serves anything.
    pub async fn mirror(
        &self,
        lakes: &[Arc<dyn lakelands_api::LakeStore>],
        open: &crate::Opener<'_>,
    ) -> Result<(), Failure> {
        let Some(config) = &self.config.mirror else {
            return Ok(());
        };
        let fix = "fix the mirror section of the configuration, the principal's grants or the \
                   target type's declaration, or stop the other process";
        for c in &config.connections {
            let Some(target) = lakes.iter().find(|s| s.lake().as_str() == c.target) else {
                continue;
            };
            let source = match lakes.iter().find(|s| s.lake().as_str() == c.source) {
                Some(s) => s.clone(),
                None => {
                    let location = self.location(Some(&c.source))?;
                    open(location, OpenMode::Read, self.seams())
                        .await
                        .map_err(|e| {
                            Failure::new(
                                format!(
                                    "the connection `{}` cannot open its source lake `{}`: {e}",
                                    c.name, c.source
                                ),
                                "check the lake's location",
                            )
                        })?
                }
            };
            let reader = self.principal(source.lake(), Some(&c.principal)).await?;
            let writer = self.principal(target.lake(), Some(&c.principal)).await?;
            let mirror = crate::mirror::Mirror::new(
                config,
                c,
                &self.dir,
                source,
                target.clone(),
                reader,
                writer,
            )
            .await
            .map_err(|why| Failure::new(format!("{}: {why}", show(&self.dir.join(CONFIG))), fix))?;
            tokio::spawn(mirror.run());
        }
        Ok(())
    }

    /// Start a deliverer for every endpoint of the `deliver` section that
    /// names a lake in `lakes`, for each lake this process holds as its
    /// writer. Each runs until the process ends. A deliverer that cannot
    /// start (a secret it cannot read, a position file another process
    /// holds) stops the command before it serves anything.
    pub fn deliver(&self, lakes: &[Arc<dyn lakelands_api::LakeStore>]) -> Result<(), Failure> {
        let Some(config) = &self.config.deliver else {
            return Ok(());
        };
        let mut started = std::collections::BTreeSet::new();
        for store in lakes.iter().filter(|s| s.is_writer()) {
            if !started.insert(store.lake().clone()) {
                continue;
            }
            let deliverers = lakelands_backings::deliver::deliverers(
                config,
                &self.dir,
                store.lake(),
            )
            .map_err(|why| {
                Failure::new(
                    format!("{}: {why}", show(&self.dir.join(CONFIG))),
                    "fix the deliver section of the configuration, or stop the other process",
                )
            })?;
            for d in deliverers {
                tokio::spawn(d.run(store.clone()));
            }
        }
        Ok(())
    }

    /// The lakes this root holds, by name.
    pub fn lakes(&self) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(self.dir.join("lakes"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                name.strip_suffix(".json").map(str::to_owned)
            })
            .collect();
        out.sort();
        out
    }

    /// The location of the lake named, or of the only lake there is.
    /// A relative directory in it is taken relative to the root.
    pub fn location(&self, lake: Option<&str>) -> Result<Location, Failure> {
        let lake = match lake {
            Some(l) => l.to_owned(),
            None => {
                let lakes = self.lakes();
                match lakes.as_slice() {
                    [one] => one.clone(),
                    [] => {
                        return Err(Failure::new(
                            format!("{} holds no lake yet", show(&self.dir)),
                            "create one with `lakelands lake new <id>`",
                        ));
                    }
                    many => {
                        return Err(Failure::new(
                            format!("{} holds several lakes", show(&self.dir)),
                            format!("name one with --lake: {}", many.join(", ")),
                        ));
                    }
                }
            }
        };
        let file = self.lake_file(&lake);
        let text = fs::read_to_string(&file).map_err(|e| match e.kind() {
            ErrorKind::NotFound => Failure::new(
                format!("there is no lake `{lake}` in {}", show(&self.dir)),
                "check the name, or create the lake with `lakelands lake new`",
            ),
            _ => io(&file, e),
        })?;
        let mut location: Location = lakelands_api::strict::from_str(&text).map_err(|e| {
            Failure::new(
                format!("{} is not a valid location: {e}", show(&file)),
                "correct the file, or remove it and run `lakelands lake new` again",
            )
        })?;
        if let EngineConfig::Sqlite {
            dir,
            projection_dir,
            ..
        } = &mut location.engine
        {
            for dir in std::iter::once(dir).chain(projection_dir) {
                *dir = self.dir.join(&*dir);
            }
        }
        Ok(location)
    }

    /// The root's owner, as a principal of `lake`.
    fn owner(&self, lake: &LakeId) -> Principal {
        Principal {
            kind: PrincipalKind::Human,
            id: self.config.owner.clone(),
            lake: lake.clone(),
            grants: Grants::owner(),
        }
    }

    /// The CLI's caller as any lake of the root resolves it: the owner, or
    /// the entry `act_as` names.
    pub fn acting(&self, act_as: Option<&str>) -> Arc<dyn PrincipalResolver> {
        Arc::new(Acting {
            owner: act_as.is_none().then(|| self.config.owner.clone()),
            entries: StaticResolver::new(self.config.principals.clone()),
        })
    }

    /// The principal the CLI acts as in a lake: the owner, or the entry
    /// `--as` names, resolved by the default resolver.
    pub async fn principal(
        &self,
        lake: &LakeId,
        act_as: Option<&str>,
    ) -> Result<Principal, Failure> {
        let Some(name) = act_as else {
            return Ok(self.owner(lake));
        };
        StaticResolver::new(self.config.principals.clone())
            .resolve(lake, &Credential::LocalUser(name.to_owned()))
            .await
            .map_err(|_| {
                Failure::new(
                    format!("no principal named `{name}` may address lake `{lake}`"),
                    format!(
                        "add an entry for it to {CONFIG}, or leave out --as to act as the owner"
                    ),
                )
            })
    }
}

/// The CLI's caller in a lake: the root's owner, or else the entry the
/// credential names.
struct Acting {
    owner: Option<String>,
    entries: StaticResolver,
}

#[async_trait::async_trait]
impl PrincipalResolver for Acting {
    async fn resolve(
        &self,
        lake: &LakeId,
        credential: &Credential,
    ) -> lakelands_api::Result<Principal> {
        match &self.owner {
            Some(id) => Ok(Principal {
                kind: PrincipalKind::Human,
                id: id.clone(),
                lake: lake.clone(),
                grants: Grants::owner(),
            }),
            None => self.entries.resolve(lake, credential).await,
        }
    }
}
