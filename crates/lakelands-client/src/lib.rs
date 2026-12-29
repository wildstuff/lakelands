//! A lake another process serves, over its REST door (`docs/rest.md`):
//! the contract's [`LakeStore`], [`Catalog`] and [`ChangeFeed`] for a
//! caller that does not hold the lake itself.
//!
//! One contract, a second implementation beside the store:
//! the door checks run unchanged against it, behind `serve_http` over a
//! store. Each door is its REST route and nothing more; the client adds
//! no semantics of its own.
//!
//! - **Who acts.** Over REST the principal is what the server resolves
//!   from the key. The client holds one API key per principal id it may
//!   act as; a call as `who` sends the key of `who.id`. The grants inside
//!   `who` are neither sent nor trusted, so the server's answer is the
//!   one that holds. A `who` with no key, or of another lake, is refused
//!   as `not_granted` before anything is sent.
//! - **Keys** are given as values: the crate reads no file and nothing
//!   from the environment, and a key never appears in `Debug`, in an
//!   error or in a message.
//! - **Errors.** A refusal comes back as the contract's own [`Error`];
//!   a failure below it (connecting, TLS, no answer in time, a reply that
//!   is not the contract's) is `Unavailable`, naming the lake's REST door
//!   and what failed, never its address.
//! - **Unbound operations.** The host's own [`LakeStore`] operations are
//!   no network door's: `verify`, `rebuild`, `restrict`, `unrestrict`,
//!   `checkpoint`, `age`, `zone`, `purge_source`, `purge_preflight`,
//!   `upsert_preflight`, `forget_source`, `forget_preflight`,
//!   `forget_sources`, `forget_sources_preflight`, `remove_values`,
//!   `remove_values_preflight`, `erase_values`, `thin_values`,
//!   `position_at`, `vector_coverage`, `compact`, `bind_embed`,
//!   `bind_rerank` and `lay_own_marks_again`. Of [`Catalog`], this client
//!   does not carry `thin`, `judge` or `may_read`. Each is `Unbound`,
//!   naming the operation. The preflights and coverage a principal asks
//!   are [`Catalog`]'s, which the client does carry.
//! - **The feed** is read as its reader, with that principal's key, and
//!   judged by the server; a reader that reads everything and has no key
//!   of its own reads with the configured `feed_key`
//!   (`docs/decisions/037-the-feed-over-a-network-door.md`).
//! - **A forwarding handle** ([`ForwardingLake`]) is the other way to
//!   hold a lake another process writes: it reads the lake's engine
//!   itself and forwards its writes to the writer as a host, configured by
//!   [`ForwardConfig`].

#![forbid(unsafe_code)]

mod connect;
mod doors;
mod feed;
mod forward;
mod wire;

pub use forward::{ForwardConfig, ForwardingLake};

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use lakelands_api::catalog::Resolved;
use lakelands_api::error::{Case, Error, Result};
use lakelands_api::expr::Condition;
use lakelands_api::id::{Cursor, LakeId, Position, RecordKey, SourceId, TypeName};
use lakelands_api::location::Limits;
use lakelands_api::query::{Hits, Search, StatementAnswer};
use lakelands_api::read::{Find, Found, Get, Reply};
use lakelands_api::record::Record;
use lakelands_api::seam::ChangeFeed;
use lakelands_api::time::Timestamp;
use lakelands_api::write::{
    AgeReport, CompactReport, ForgetReport, PurgeReport, RemoveReport, Selection,
};
use lakelands_api::{Catalog, LakeStore, Params, Principal, ReadAt, Verification, WriteContext};

use crate::wire::Wire;

/// How long a feed stream may stay silent before it is taken for dead:
/// two of the server's fifteen-second keep-alives.
const SILENCE: Duration = Duration::from_secs(30);

/// A cap on one answer that holds any page the server's default limits
/// answer: 64 MiB.
pub const DEFAULT_MAX_ANSWER_BYTES: usize = 64 << 20;

/// An API key. Its `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    /// The key, for the one header that carries it.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl From<String> for ApiKey {
    fn from(k: String) -> ApiKey {
        ApiKey(k)
    }
}

impl From<&str> for ApiKey {
    fn from(k: &str) -> ApiKey {
        ApiKey(k.to_owned())
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(…)")
    }
}

/// Where the lake is served, and who may act on it through this client.
#[derive(Clone, Debug)]
pub struct RemoteConfig {
    /// The server's base URL, `http` or `https`, without user-info; the
    /// lakes are under `<url>/lakes/`.
    pub url: String,
    /// The lake.
    pub lake: LakeId,
    /// One API key per principal id the caller may act as.
    pub keys: BTreeMap<String, ApiKey>,
    /// The principal id whose key reads the head, and the feed for a
    /// reader that reads everything and has none; one that reads
    /// everything.
    pub feed_key: Option<String>,
    /// The certificate authorities an `https` server is verified
    /// against; the first system bundle at a well-known path when absent.
    pub ca_file: Option<PathBuf>,
    /// How long one exchange may take, from connecting to the whole
    /// answer (for a stream, to its head).
    pub timeout_secs: u64,
    /// The most bytes one answer may hold, and one line of an ingest's
    /// answer or one event of the feed; past it the answer is
    /// `Unavailable`, and no more of it is read. A page of records or an
    /// event is as large as the records in it, so this is the caller's
    /// to size; [`DEFAULT_MAX_ANSWER_BYTES`] suits most lakes.
    pub max_answer_bytes: usize,
    /// What [`LakeStore::limits`] answers. They are the caller's, not
    /// the server's: the server holds its own and its refusals win.
    pub limits: Limits,
}

/// Why a configuration cannot make a client. It never holds a key. It is
/// the host's own configuration, said to the host when the client is
/// made, never a lake's answer to a call, so it is not a case of the
/// refusal catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

/// One lake, served by another process.
pub struct RemoteLake {
    wire: Arc<Wire>,
    limits: Limits,
}

impl fmt::Debug for RemoteLake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteLake")
            .field("lake", &self.wire.lake)
            .field("at", &self.wire.place)
            .finish_non_exhaustive()
    }
}

impl RemoteLake {
    /// A client for the lake the configuration names. Nothing is sent
    /// yet; the URL, the keys and the TLS trust are checked here.
    pub fn connect(config: RemoteConfig) -> std::result::Result<RemoteLake, ConfigError> {
        let wire = Wire::new(&config, SILENCE)?;
        Ok(RemoteLake {
            wire: Arc::new(wire),
            limits: config.limits,
        })
    }

    /// A statement of the openCypher subset, as `who`, over the REST door
    /// (`POST …/cypher`): translated there into one pattern and read as
    /// [`Catalog::query`] reads it, at `at` and from `cursor`, or, for a
    /// statement that begins with `EXPLAIN`, answered with that pattern;
    /// a write is the one door call it translates into, a `MATCH … SET`,
    /// `REMOVE` or `DELETE` answered with its plan. Its parameters travel
    /// beside it, never in its text.
    pub async fn cypher(
        &self,
        who: &Principal,
        statement: &str,
        params: &Params,
        at: ReadAt,
        cursor: Option<&Cursor>,
    ) -> Result<StatementAnswer> {
        let doors = doors::RemoteCatalog::new(self.wire.clone());
        doors.cypher(who, statement, params, at, cursor, None).await
    }

    /// A `MATCH … SET`, `REMOVE` or `DELETE` of the openCypher subset, as
    /// `who`, over the same door, made only against the plan `plan_id`:
    /// the statement sent through [`cypher`](RemoteLake::cypher) answers
    /// that plan, and this enacts it, refused `plan_stale` where it moved.
    pub async fn cypher_enact(
        &self,
        who: &Principal,
        statement: &str,
        params: &Params,
        plan_id: &str,
    ) -> Result<StatementAnswer> {
        let doors = doors::RemoteCatalog::new(self.wire.clone());
        let at = ReadAt::default();
        doors
            .cypher(who, statement, params, at, None, Some(plan_id))
            .await
    }

    /// The record `get.key` of the borrowed type `ty`, as `who`, read in
    /// its lender (`GET …/borrowed/<ty>/records/<key>`) and answered at the
    /// lender's position; no version is sent to write against.
    pub async fn borrowed_get(
        &self,
        who: &Principal,
        ty: &TypeName,
        get: Get,
    ) -> Result<Reply<Record>> {
        let path = doors::key_path(&get.key)?;
        let query = doors::members(&get, &["key"]);
        let doors = doors::RemoteCatalog::new(self.wire.clone());
        let at = (hyper::Method::GET, path.as_str());
        doors.borrowed(who, ty, at, Some(query), None).await
    }

    /// A page of the borrowed type `ty`, as `who`, found in its lender
    /// (`GET …/borrowed/<ty>/records`), with the arguments of a find.
    pub async fn borrowed_find(
        &self,
        who: &Principal,
        ty: &TypeName,
        find: Find,
    ) -> Result<Reply<Found>> {
        if let Some(Condition::Expr(_)) = find.filter {
            return Err(Error::invalid(Case::FindWhereText));
        }
        let query = doors::members(&find, &[]);
        let doors = doors::RemoteCatalog::new(self.wire.clone());
        let at = (hyper::Method::GET, "records");
        doors.borrowed(who, ty, at, Some(query), None).await
    }

    /// A search of the borrowed type `ty`, as `who`, run in its lender
    /// (`POST …/borrowed/<ty>/search`); the search's own type is the
    /// borrowed one, whatever it names.
    pub async fn borrowed_search(
        &self,
        who: &Principal,
        ty: &TypeName,
        mut search: Search,
    ) -> Result<Reply<Hits>> {
        search.ty = ty.clone();
        let body = doors::members(&search, &["type"]);
        let doors = doors::RemoteCatalog::new(self.wire.clone());
        let at = (hyper::Method::POST, "search");
        doors.borrowed(who, ty, at, None, Some(body)).await
    }

    /// The records `keys` of the borrowed type `ty`, as `who`, resolved in
    /// its lender at `as_of`, a position of the lender's
    /// (`POST …/borrowed/<ty>/resolve`): one entry per key, in order, each
    /// the record or why it is not there. A type the lender does not show
    /// `who` is answered so for every key, not refused.
    pub async fn borrowed_resolve(
        &self,
        who: &Principal,
        ty: &TypeName,
        keys: &[RecordKey],
        as_of: Option<Position>,
    ) -> Result<Reply<Vec<Resolved>>> {
        let mut body = serde_json::json!({ "keys": keys });
        if let Some(p) = as_of {
            body["as_of"] = serde_json::json!(p);
        }
        let doors = doors::RemoteCatalog::new(self.wire.clone());
        let at = (hyper::Method::POST, "resolve");
        doors.borrowed(who, ty, at, None, Some(body)).await
    }

    /// As [`connect`](RemoteLake::connect), with another silence bound
    /// for the feed, so a test need not wait for the real one.
    #[cfg(test)]
    pub(crate) fn connect_with_silence(
        config: RemoteConfig,
        silence: Duration,
    ) -> std::result::Result<RemoteLake, ConfigError> {
        let wire = Wire::new(&config, silence)?;
        Ok(RemoteLake {
            wire: Arc::new(wire),
            limits: config.limits,
        })
    }

    /// As [`connect_with_silence`](RemoteLake::connect_with_silence),
    /// over a connection the test holds the server's end of, so a test
    /// on a paused clock measures the bound exactly.
    #[cfg(test)]
    pub(crate) fn connect_over(
        config: RemoteConfig,
        silence: Duration,
        conn: tokio::io::DuplexStream,
    ) -> std::result::Result<RemoteLake, ConfigError> {
        let wire = Wire::new(&config, silence)?.over(conn);
        Ok(RemoteLake {
            wire: Arc::new(wire),
            limits: config.limits,
        })
    }
}

/// A host operation, which no network door offers.
fn host_only(op: &str) -> Error {
    Error::unbound(lakelands_api::error::Seam::Operation { op: op.to_owned() })
}

#[async_trait]
impl LakeStore for RemoteLake {
    fn lake(&self) -> &LakeId {
        &self.wire.lake
    }

    /// Always `true`, without asking the server: one that holds the lake
    /// without the writer's lease refuses the writes, which this does not
    /// tell.
    fn is_writer(&self) -> bool {
        true
    }

    fn limits(&self) -> Limits {
        self.limits
    }

    async fn head(&self) -> Result<Position> {
        self.wire.head().await
    }

    /// The doors. The write context is the serving host's, never a
    /// caller's, so `context` is not sent.
    fn catalog(&self, _context: WriteContext) -> Arc<dyn Catalog> {
        Arc::new(doors::RemoteCatalog::new(self.wire.clone()))
    }

    fn feed(&self) -> Arc<dyn ChangeFeed> {
        Arc::new(feed::RemoteFeed::new(self.wire.clone()))
    }

    async fn verify(
        &self,
        _from: Option<Position>,
        _through: Option<Position>,
    ) -> Result<Verification> {
        Err(host_only("verify"))
    }

    async fn rebuild(&self) -> Result<Position> {
        Err(host_only("rebuild"))
    }

    async fn restrict(&self, _: &TypeName, _: &RecordKey, _: String) -> Result<Position> {
        Err(host_only("restrict"))
    }

    async fn unrestrict(&self, _: &TypeName, _: &RecordKey) -> Result<Position> {
        Err(host_only("unrestrict"))
    }

    async fn checkpoint(&self) -> Result<Position> {
        Err(host_only("checkpoint"))
    }

    async fn age(&self, _today: Timestamp) -> Result<AgeReport> {
        Err(host_only("age"))
    }

    async fn zone(&self) -> Result<String> {
        Err(host_only("zone()"))
    }

    async fn purge_source(
        &self,
        _source: &SourceId,
        _ty: Option<&TypeName>,
        _id: Option<&str>,
    ) -> Result<PurgeReport> {
        Err(host_only("purge_source"))
    }

    async fn purge_preflight(
        &self,
        _source: &SourceId,
        _ty: Option<&TypeName>,
    ) -> Result<PurgeReport> {
        Err(host_only("purge_preflight"))
    }

    async fn forget_source(&self, _source: &SourceId, _id: Option<&str>) -> Result<ForgetReport> {
        Err(host_only("forget_source"))
    }

    async fn forget_preflight(&self, _source: &SourceId) -> Result<ForgetReport> {
        Err(host_only("forget_preflight"))
    }

    async fn remove_values(
        &self,
        _source: &SourceId,
        _selection: &Selection,
        _shredded: bool,
        _id: Option<&str>,
    ) -> Result<RemoveReport> {
        Err(host_only("remove_values"))
    }

    async fn remove_values_preflight(
        &self,
        _source: &SourceId,
        _selection: &Selection,
    ) -> Result<RemoveReport> {
        Err(host_only("remove_values_preflight"))
    }

    async fn erase_values(
        &self,
        _selection: &Selection,
        _shredded: bool,
        _id: Option<&str>,
        _preflight: bool,
    ) -> Result<lakelands_api::write::EraseReport> {
        Err(host_only("erase_values"))
    }

    async fn position_at(&self, _known_at: Timestamp) -> Result<Option<Position>> {
        Err(host_only("position_at"))
    }

    async fn vector_coverage(
        &self,
        _ty: &TypeName,
    ) -> Result<Vec<lakelands_api::read::VectorCoverage>> {
        Err(host_only("vector_coverage"))
    }

    async fn compact(&self) -> Result<CompactReport> {
        Err(host_only("compact"))
    }

    fn bind_embed(&self, _: Arc<dyn lakelands_api::seam::EmbedBackend>) -> Result<()> {
        Err(host_only("bind_embed"))
    }

    /// Nothing is held but pooled connections, which close with the
    /// last handle.
    async fn close(&self) -> Result<()> {
        Ok(())
    }
}
