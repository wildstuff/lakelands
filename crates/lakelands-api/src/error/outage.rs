//! Why a lake cannot answer now, and which seam a call needs: closed sets
//! of cases with their parameters as data. A case's sentence is its
//! template (`catalog!`, in `case.rs`), and a plain name's is written
//! beside its name (`named!`, which also takes a name with parameters);
//! neither is built elsewhere. A host
//! renders the case in its users' language, and the sentence is the
//! fallback and what is logged
//! (`docs/decisions/015-errors-are-a-closed-set-writes-answer-an-outcome.md`,
//! extended).
//!
//! On the wire a case is an object: `code`, its parameters, and the
//! `message` its sentence makes. A code this build does not know is read
//! as [`Unknown`], keeping the code, its parameters and its message.

use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use super::{Error, Param, SendAgain, Written, catalog, render};
use crate::id::{KeyId, Position, ProposalId, RecordKey, SourceId, TypeName};
use crate::time::Timestamp;
use crate::tools::NameProblem;

/// A case read from a newer lake, whose code this build does not know.
/// Only the wire's reader makes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unknown {
    code: String,
    params: Map<String, Value>,
    message: String,
}

/// A case this build does not know is made by the wire's reader, which
/// keeps what it cannot name; it is never read from a value.
impl<'de> Deserialize<'de> for Unknown {
    fn deserialize<D: Deserializer<'de>>(_d: D) -> Result<Unknown, D::Error> {
        Err(serde::de::Error::custom(
            "a case this build does not know is read from the wire, not from a value",
        ))
    }
}

impl Unknown {
    /// The case's code.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// Its parameters, as the wire carried them.
    pub fn params(&self) -> &Map<String, Value> {
        &self.params
    }

    /// The sentence the lake sent with it.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// A case of `code` with no parameter, said by `message`: what a
    /// reader not shown a refusal's names is told of it (085).
    pub(crate) fn bare(code: &str, message: String) -> Unknown {
        Unknown {
            code: code.into(),
            params: Map::new(),
            message,
        }
    }

    /// Kept with the sentence of the error that carried it, for a set
    /// whose cases carry no sentence of their own.
    pub(super) fn says(&mut self, message: String) {
        self.message = message;
    }
}

/// Text a foreign library wrote about a failure (an operating system, a
/// database, TLS, an HTTP client, a JSON parser), kept only as one of its
/// constructors scrubs it: never a record's key or values, and never a
/// path on the host. Its constructors are called only where a gate
/// allows (`scripts/gates/detail-sources.sh`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Detail(String);

impl Detail {
    /// An operating system's failure: its kind and its own text, which
    /// name no path (a path is in the `io::Error`'s context, not here).
    pub fn io(e: &std::io::Error) -> Detail {
        let os = e.raw_os_error().map(|_| e.to_string());
        Detail(os.unwrap_or_else(|| e.kind().to_string()))
    }

    /// A JSON parser's failure: what kind it is and where, never the text
    /// it quotes, which may be a record's value.
    pub fn json(e: &serde_json::Error) -> Detail {
        let kind = match e.classify() {
            serde_json::error::Category::Io => "an I/O failure",
            serde_json::error::Category::Syntax => "not JSON",
            serde_json::error::Category::Data => "not of the expected shape",
            serde_json::error::Category::Eof => "cut short",
        };
        Detail(format!(
            "{kind}, at line {} column {}",
            e.line(),
            e.column()
        ))
    }

    /// A value that is not of the shape its type takes, as `strict`
    /// refused it: the members the form takes when it names them, and
    /// otherwise only that the shape is not the expected one — never the
    /// value's own text, which may be a key.
    pub fn shape(e: &crate::strict::Fault) -> Detail {
        match e {
            crate::strict::Fault::Positional { .. } => Detail(e.to_string()),
            _ => Detail("not of the expected shape".into()),
        }
    }

    /// A database's or a library's own words for a failure, as its caller
    /// scrubbed them: an error's code and primary message, never its
    /// detail lines.
    pub fn scrubbed(said: impl fmt::Display) -> Detail {
        Detail(said.to_string())
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A count of requests, said with its noun: "1 request", "2 requests". On
/// the wire it is the number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Requests(pub u64);

impl fmt::Display for Requests {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            1 => f.write_str("1 request"),
            n => write!(f, "{n} requests"),
        }
    }
}

impl fmt::Display for Detail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A closed set of cases with a fallback for a code this build does not
/// know: its derived serde form is internally tagged by [`Closed::TAG`],
/// and the fallback is skipped by it.
pub trait Closed: Sized + Serialize + DeserializeOwned + fmt::Display {
    /// The member that names the case.
    const TAG: &'static str = "code";

    /// Whether a case carries its sentence as `message`. A set whose cases
    /// do not is said by the error that carries it.
    const SAYS: bool = true;

    /// The fallback, holding what the wire carried.
    fn unknown(unknown: Unknown) -> Self;

    /// The fallback, if this is it.
    fn as_unknown(&self) -> Option<&Unknown>;
}

/// The codes a derived, internally tagged serde form knows, as serde
/// itself lists them when it meets a code it does not know.
fn codes<T: DeserializeOwned>(tag: &str) -> &'static [&'static str] {
    #[derive(Debug)]
    struct Codes(&'static [&'static str]);
    impl fmt::Display for Codes {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{:?}", self.0)
        }
    }
    impl std::error::Error for Codes {}
    impl serde::de::Error for Codes {
        fn custom<M: fmt::Display>(_: M) -> Codes {
            Codes(&[])
        }
        fn unknown_variant(_: &str, expected: &'static [&'static str]) -> Codes {
            Codes(expected)
        }
    }
    // No code is the empty name.
    let probe = serde::de::value::MapDeserializer::<_, Codes>::new(std::iter::once((tag, "")));
    T::deserialize(probe).err().map_or(&[], |Codes(c)| c)
}

/// The serde form of a [`Closed`] value: its derived form plus `message`,
/// and an unknown code read as the fallback.
pub mod closed {
    use super::*;

    /// Write the case, its parameters and its sentence.
    pub fn serialize<T: Closed, S: Serializer>(v: &T, s: S) -> Result<S::Ok, S::Error> {
        let mut map = match v.as_unknown() {
            Some(u) => {
                let mut map = u.params.clone();
                map.insert(T::TAG.into(), Value::String(u.code.clone()));
                map
            }
            None => match serde_json::to_value(v).map_err(serde::ser::Error::custom)? {
                Value::Object(map) => map,
                other => return Err(serde::ser::Error::custom(format!("{other} is no case"))),
            },
        };
        if T::SAYS {
            map.insert("message".into(), Value::String(v.to_string()));
        }
        map.serialize(s)
    }

    /// Read a case. A code this build does not know is the fallback, and
    /// so is a known code whose parameters it cannot read (one a newer lake
    /// changed or added), so that the error around it still reads.
    pub fn deserialize<'de, T: Closed, D: Deserializer<'de>>(d: D) -> Result<T, D::Error> {
        let Value::Object(mut map) = Value::deserialize(d)? else {
            return Err(serde::de::Error::custom("a case is an object"));
        };
        let message = match T::SAYS.then(|| map.remove("message")).flatten() {
            Some(Value::String(m)) => m,
            _ => String::new(),
        };
        let code = match map.get(T::TAG) {
            Some(Value::String(c)) => c.clone(),
            _ => return Err(serde::de::Error::missing_field(T::TAG)),
        };
        if codes::<T>(T::TAG).contains(&code.as_str())
            && let Ok(known) = T::deserialize(Value::Object(map.clone()))
        {
            return Ok(known);
        }
        map.remove(T::TAG);
        let params = map;
        Ok(T::unknown(Unknown {
            code,
            params,
            message,
        }))
    }

    /// A case that may not be there, in the serde form of a [`Closed`]
    /// value when it is.
    pub mod option {
        use super::*;

        /// Write the case, if one.
        pub fn serialize<T: Closed, S: Serializer>(v: &Option<T>, s: S) -> Result<S::Ok, S::Error> {
            match v {
                Some(v) => super::serialize(v, s),
                None => s.serialize_none(),
            }
        }

        /// Read the case, if one.
        pub fn deserialize<'de, T: Closed, D: Deserializer<'de>>(
            d: D,
        ) -> Result<Option<T>, D::Error> {
            match Option::<Value>::deserialize(d)? {
                None | Some(Value::Null) => Ok(None),
                Some(v) => super::deserialize(v)
                    .map(Some)
                    .map_err(serde::de::Error::custom),
            }
        }
    }

    /// A list of cases, each in the serde form of a [`Closed`] value.
    pub mod list {
        use super::*;

        /// Write each case.
        pub fn serialize<T: Closed, S: Serializer>(v: &[T], s: S) -> Result<S::Ok, S::Error> {
            let each = v
                .iter()
                .map(|c| super::serialize(c, serde_json::value::Serializer));
            let each = each.collect::<Result<Vec<_>, _>>();
            each.map_err(serde::ser::Error::custom)?.serialize(s)
        }

        /// Read each case.
        pub fn deserialize<'de, T: Closed, D: Deserializer<'de>>(d: D) -> Result<Vec<T>, D::Error> {
            let each = Vec::<Value>::deserialize(d)?
                .into_iter()
                .map(super::deserialize);
            each.collect::<Result<_, _>>()
                .map_err(serde::de::Error::custom)
        }
    }
}

impl<T: Closed> Closed for Box<T> {
    const TAG: &'static str = T::TAG;
    const SAYS: bool = T::SAYS;

    fn unknown(unknown: Unknown) -> Self {
        Box::new(T::unknown(unknown))
    }

    fn as_unknown(&self) -> Option<&Unknown> {
        T::as_unknown(self)
    }
}

/// A closed set of plain names, written as its name and said as its
/// sentence. A case that takes parameters is written as an object naming
/// its code and them; a plain one stays its name. A name this build does
/// not know is kept, written back as it came, and said as itself in
/// backticks, a backtick or a backslash in it escaped by a backslash,
/// which no known name's sentence is.
macro_rules! named {
    (
        $(#[$meta:meta])*
        pub enum $set:ident {
            $( $(#[$doc:meta])* $case:ident $( { $( $field:ident : $fty:ty ),* $(,)? } )? = $name:literal => $sentence:literal, )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        #[allow(missing_docs)]
        pub enum $set {
            $( $(#[$doc])* $case $( { $( $field: $fty ),* } )?, )*
            /// A name this build does not know.
            Unknown(String),
        }

        impl $set {
            /// Its name on the wire.
            pub fn name(&self) -> &str {
                match self {
                    $( $set::$case $( { $( $field : _ ),* } )? => $name, )*
                    $set::Unknown(n) => n,
                }
            }

            /// The case an object's members name, its parameters read
            /// strictly.
            #[doc(hidden)]
            #[allow(dead_code)]
            fn from_members<E: ::serde::de::Error>(
                mut members: ::serde_json::Map<String, ::serde_json::Value>,
            ) -> Result<$set, E> {
                let code = $crate::strict::code::<E>(&mut members, "code")?;
                Ok(match code.as_str() {
                    $(
                        $name => {
                            $(
                                $(
                                    let $field: $fty = $crate::strict::value::<$fty, E>(
                                        members.remove(stringify!($field)).ok_or_else(|| {
                                            <E as ::serde::de::Error>::custom(format!(
                                                "an object that takes `{}` names `{}`",
                                                $name,
                                                stringify!($field)
                                            ))
                                        })?,
                                    )?;
                                )*
                            )?
                            $set::$case $( { $( $field ),* } )?
                        }
                    )*
                    _ => $set::Unknown(code),
                })
            }
        }

        impl fmt::Display for $set {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self {
                    $( $set::$case $( { $( $field ),* } )? => {
                        write!(f, $sentence $(, $( $field = $field ),* )?)
                    } )*
                    $set::Unknown(n) => {
                        let n = n.replace('\\', "\\\\").replace('`', "\\`");
                        write!(f, "`{n}`")
                    }
                }
            }
        }

        impl Param for $set {
            fn said(&self) -> Option<String> {
                Some(self.to_string())
            }

            fn names(&self, _: &mut super::Named) {}
        }

        impl Serialize for $set {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                match self {
                    $( $set::$case $( { $( $field ),* } )? => {
                        let named = !stringify!($( $($field)* )?).is_empty();
                        if named {
                            use ::serde::ser::SerializeMap as _;
                            let mut map = s.serialize_map(None)?;
                            map.serialize_entry("code", $name)?;
                            $( $( map.serialize_entry(stringify!($field), $field)?; )* )?
                            map.end()
                        } else {
                            s.serialize_str($name)
                        }
                    } )*
                    $set::Unknown(n) => s.serialize_str(n),
                }
            }
        }

        impl<'de> Deserialize<'de> for $set {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<$set, D::Error> {
                let members = match <Value as Deserialize>::deserialize(d)? {
                    Value::String(name) => {
                        Map::from_iter([("code".to_owned(), Value::String(name))])
                    }
                    Value::Object(members) => members,
                    _ => {
                        return Err(<D::Error as ::serde::de::Error>::custom(
                            "a name, or an object naming it and its parameters",
                        ))
                    }
                };
                $set::from_members::<D::Error>(members)
            }
        }
    };
}

pub(crate) use named;

catalog! {
    /// A seam the call needs and the host has not bound.
    pub enum Seam {
        /// A verb's executor, by the name the verb declares.
        Executor { name: String } => "the verb executor `{name}`",
        /// An embedding backend for a field's model: none is bound, or one of another model or length.
        Embedding {
            model: String,
            dimensions: u32,
            #[serde(rename = "type")]
            ty: TypeName,
            field: String,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            bound: Option<Bound>,
        } => "the embedding model `{model}` with {dimensions} dimensions, for `{ty}.{field}` [(the bound one is {bound})|(none is bound)]",
        /// A function backing of a kind.
        FunctionBacking { kind: String } => "the `{kind}` function backing (the host bound none of that kind)",
        /// A key store, which seals a source's values of an erasable field.
        KeyStore => "a key store, which seals a source's values of an erasable field (the host bound none)",
        /// A key store that destroys a version of a source's key with those before it.
        KeyVersions => "a key store that destroys a version of a source's key with every older one (the bound one destroys only a whole source's)",
        /// A key store that makes a source a key of its own for one delivery.
        KeyApart => "a key store that makes a key of a source outside its versions, for a delivery sealed apart (the bound one makes none)",
        /// A reranker, the second stage of a search.
        Rerank => "a reranker, the second stage of a search (the host bound none)",
        /// A vector index, which this engine keeps none of.
        VectorIndex => "a vector index (this engine keeps none)",
        /// An engine, whose opener was not passed in.
        Engine { name: String } => "the engine `{name}` (no opener for it was passed in)",
        /// An operation of the host's that this door does not offer.
        Operation { op: String } => "the host operation `{op}`, which this door does not offer",
    }
}

/// An embedding backend bound for a model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bound {
    /// Its model.
    pub model: String,
    /// Its length.
    pub dimensions: u32,
}

/// Said inside [`Seam::Embedding`]'s template, by a template of its own.
impl Param for Bound {
    fn said(&self) -> Option<String> {
        struct Said<'a>(&'a Bound);
        impl fmt::Display for Said<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let Bound { model, dimensions } = self.0;
                let params = [("model", model.said()), ("dimensions", dimensions.said())];
                render(f, "`{model}` with {dimensions}", &params)
            }
        }
        Some(Said(self).to_string())
    }
}

named! {
    /// What a write left undone where its lease did not hold.
    pub enum Act {
        /// Nothing was appended.
        Appended = "appended" => "nothing was appended",
        /// Nothing was imported.
        Imported = "imported" => "nothing was imported",
        /// Nothing was sealed.
        Sealed = "sealed" => "nothing was sealed",
    }
}

named! {
    /// A part of a lake's storage, or of what is read into one.
    pub enum Part {
        /// The log.
        Log = "log" => "the log",
        /// An index of the log's segment files.
        LogIndex = "log_index" => "the log index",
        /// A segment of the log.
        Segment = "segment" => "a segment of the log",
        /// A checkpoint in the log.
        Checkpoint = "checkpoint" => "a checkpoint",
        /// The file that records the writer lease.
        LeaseFile = "lease_file" => "the lease file",
        /// The projection.
        Projection = "projection" => "the projection",
        /// The key store.
        KeyStore = "key_store" => "the key store",
        /// The place that holds a lake's name.
        Name = "name" => "the lake's name",
        /// An export's files.
        Export = "export" => "the export",
        /// A change feed being read.
        Feed = "feed" => "the feed",
        /// A file.
        File = "file" => "a file",
    }
}

named! {
    /// Why a vector gives a search no direction to rank along.
    pub enum Aimless {
        /// A component is not a finite number.
        NotFinite = "not_finite" => "has a component that is not a finite number",
        /// Every component is 0.
        Zero = "zero" => "has no direction: every component is 0",
    }
}

named! {
    /// What the storage was doing when it failed.
    pub enum Doing {
        /// Running a statement.
        Query = "query" => "running a statement on",
        /// Creating.
        Create = "create" => "creating",
        /// Opening.
        Open = "open" => "opening",
        /// Reading.
        Read = "read" => "reading",
        /// Writing.
        Write = "write" => "writing",
        /// Syncing.
        Sync = "sync" => "syncing",
        /// Renaming.
        Rename = "rename" => "renaming",
        /// Truncating.
        Truncate = "truncate" => "truncating",
        /// Locking.
        Lock = "lock" => "locking",
        /// Unlocking.
        Unlock = "unlock" => "unlocking",
        /// Measuring.
        Measure = "measure" => "measuring",
        /// Compacting.
        Compact = "compact" => "compacting",
    }
}

named! {
    /// What a failed append left in the log's files.
    pub enum Left {
        /// Nothing.
        Nothing = "nothing" => "it left nothing in the log's files",
        /// Its events, whose sync failed: every handle reads them, and the outcome is not known.
        Unsure = "unsure" => "its events are in the log's files and their sync failed: every handle reads them, and the outcome is not known",
        /// What it wrote may lie past the committed end: the next append or seal cuts it before it writes, or is refused.
        Uncut = "uncut" => "what it wrote may still lie past the committed end, and the next append or seal cuts it before it writes, or is refused",
    }
}

named! {
    /// How a call of a verb that reaches outside the lake, not handed to its executor, is sent again.
    pub enum Retry {
        /// Call the verb again.
        Call = "call" => "call the verb again",
        /// Call it again under another key or with none: its key answers what is recorded.
        OtherKey = "other_key" => "sending it again under its key will not run it: call the verb again under another key or with none",
        /// Propose the call again: the proposal is decided.
        Propose = "propose" => "the proposal is decided, so accepting it again will not run it: propose the call again",
    }
}

impl Retry {
    /// What sending the call again answers where its executor's answer is
    /// held: nothing for a call with no key, which runs anew.
    pub fn resent(self) -> Option<Resent> {
        match self {
            Retry::Call => None,
            Retry::OtherKey => Some(Resent::OtherKey),
            Retry::Propose => Some(Resent::Propose),
            Retry::Unknown(n) => Some(Resent::Unknown(n)),
        }
    }
}

named! {
    /// How a call of a verb that reaches outside the lake, whose executor's answer is held, is answered when it is sent again.
    pub enum Resent {
        /// Sent again under its key, the call is answered.
        OtherKey = "other_key" => "sent again under its key, the call answers it",
        /// Accepted again, the proposal is answered.
        Propose = "propose" => "accepted again, the proposal answers it",
    }
}

named! {
    /// What a bound on the requests of a network door counts by.
    pub enum Per {
        /// One connection.
        Connection = "connection" => "connection",
        /// One principal.
        Principal = "principal" => "principal",
    }
}

named! {
    /// A TLS setup that failed, on the side of the lake's own connection.
    pub enum Tls {
        /// The certificate authority file cannot be read.
        CaUnreadable = "ca_unreadable" => "the location's `tls.ca_file` cannot be read",
        /// The certificate authority file holds no certificate.
        CaEmpty = "ca_empty" => "the location's `tls.ca_file` holds no certificate",
        /// No certificate bundle is at a well-known path.
        NoBundle = "no_bundle" => "no certificate bundle was found at a well-known path; name one as the location's `tls.ca_file`, or set `tls.mode` to `disable` for a server you reach without TLS",
        /// TLS cannot be set up with what was given.
        Setup = "setup" => "the library refused the setup",
        /// The client key cannot be read.
        KeyUnreadable = "key_unreadable" => "the location's `tls.client_key` cannot be read",
        /// The client certificate file cannot be read.
        CertUnreadable = "cert_unreadable" => "the location's `tls.client_cert` cannot be read",
        /// The client certificate file holds no certificate.
        CertEmpty = "cert_empty" => "the location's `tls.client_cert` holds no certificate",
        /// The client certificate cannot be used.
        CertUnusable = "cert_unusable" => "the client certificate cannot be used",
    }
}

catalog! {
    /// A remote end a call reaches: an embedding backend, a function's backing, a REST door.
    pub enum Remote {
        /// The embedding backend of a model.
        Embedding { model: String } => "the embedding backend `{model}`",
        /// The reranker of a lake.
        Reranker { model: String } => "the reranker `{model}`",
        /// A verb's executor.
        Executor { name: String } => "the verb executor `{name}`",
        /// A function's backing.
        Function { function: String } => "function `{function}`",
        /// A lake's REST door.
        Door { lake: String } => "the REST door of lake `{lake}`",
    }
}

catalog! {
    /// What went wrong in an exchange with a remote end.
    pub enum Exchange {
        /// The request cannot be made as configured.
        CannotRequest { detail: Detail } => "cannot be requested: {detail}",
        /// Its host is not a name TLS can verify.
        NotVerifiable { detail: Detail } => "its host is not a name TLS can verify: {detail}",
        /// No connection was made.
        CannotConnect { detail: Detail } => "cannot be connected to: {detail}",
        /// TLS with it failed.
        TlsFailed { detail: Detail } => "TLS with it failed: {detail}",
        /// TLS cannot be set up: no usable certificate bundle.
        NoBundle => "TLS cannot be set up: no usable certificate bundle; the operator names one as `ca_file`",
        /// HTTP failed.
        Http { detail: Detail } => "HTTP failed: {detail}",
        /// The answer's body could not be read.
        Body { detail: Detail } => "its body could not be read: {detail}",
        /// The body was larger than the limit, in bytes.
        TooLarge { cap: u64 } => "answered more than {cap} bytes at once; raise `max_answer_bytes` if the lake's records are that large",
        /// It answered a status it was not asked for.
        Status { status: u16 } => "answered {status}",
        /// It answered nothing within the time allowed.
        TimedOut { secs: u64 } => "gave no answer within {secs} seconds",
        /// It answered with a body that is not the contract's, under a status if the body is its.
        NotTheContract {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            status: Option<u16>,
        } => "answered [{status} ]with a body that is not the contract's",
        /// It sent a line or a block that is not the contract's.
        LineNotTheContract => "sent a line that is not the contract's",
        /// It answered the feed without the position.
        NoPosition => "answered the feed without its position",
        /// It sent nothing, not even a keep-alive.
        Silent { secs: u64 } => "sent nothing for {secs} seconds, not even a keep-alive",
        /// It took nothing and answered nothing while records were being sent.
        Stalled { secs: u64 } => "took nothing and answered nothing for {secs} seconds while records were being sent",
        /// It sent nothing after the records ended.
        SilentAfter { secs: u64 } => "sent nothing for {secs} seconds after the records ended",
        /// It ended the stream.
        Ended => "ended its stream",
        /// It cut its answer off.
        CutOff { detail: Detail } => "cut its answer off: {detail}",
        /// The request cannot be sent its key.
        KeyNotSent => "cannot be sent its key",
        /// The request cannot be built.
        NotSent => "cannot be sent this request",
        /// It answered other vectors than texts asked.
        Vectors { answered: u64, asked: u64 } => "answered {answered} vectors for {asked} texts",
        /// It answered other scores than candidates asked.
        Scores { answered: u64, asked: u64 } => "answered {answered} scores for {asked} candidates",
        /// It answered a score that is not a number.
        ScoreNotFinite => "answered a score that is not a finite number",
        /// It answered a vector with no direction to rank along.
        NoDirection { why: Aimless } => "answered a vector that {why}",
        /// It answered what is not JSON.
        NotJson { detail: Detail } => "answered what is not JSON: {detail}",
        /// It refused the connection.
        ConnectionRefused => "refused the connection",
        /// TLS with it failed, in the library's words if it gave any.
        TlsBroke {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            detail: Option<Detail>,
        } => "failed TLS[: {detail}]",
        /// It cannot be reached, in the operating system's words if it gave any.
        Unreachable {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            detail: Option<Detail>,
        } => "cannot be reached[: {detail}]",
        /// It closed the connection.
        Closed => "closed the connection",
        /// It gave no whole answer within the time allowed.
        NoWholeAnswer { secs: u64 } => "gave no whole answer within {secs} seconds",
        /// It answered a status that is not the contract's.
        UnexpectedStatus { status: u16 } => "answered {status}, which is not the contract's",
        /// It answered a redirect, which is not followed.
        Redirect { status: u16 } => "answered a redirect ({status}), which is not followed",
        /// It answered an index out of the texts' range.
        IndexOut { index: u64, texts: u64 } => "answered the index {index} for {texts} texts",
        /// It answered an index twice.
        IndexTwice { index: u64 } => "answered the index {index} twice",
        /// It answered a vector of another length than the one asked for.
        Dimensions { answered: u64, want: u64 } => "answered a vector of {answered} dimensions, not {want}",
        /// It answered a vector with a value that is not finite.
        NotFinite => "answered a vector with a value that is not finite",
        /// A command did not start.
        DidNotStart { command: String, detail: Detail } => "ran the command `{command}`, which did not start: {detail}",
        /// A command's output could not be read.
        OutputUnread { command: String } => "ran the command `{command}`, whose output could not be read",
        /// A command wrote more than the limit, in bytes.
        OutputTooLarge { command: String, cap: u64 } => "ran the command `{command}`, which wrote more than {cap} bytes",
        /// A command could not be waited for.
        NotWaited { command: String } => "ran the command `{command}`, which could not be waited for",
        /// A command took longer than allowed and was stopped.
        TookTooLong { command: String, secs: u64 } => "ran the command `{command}`, which took longer than {secs}s and was stopped",
        /// A command failed with an exit status, or (none) was stopped by a signal.
        Exited {
            command: String,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            exit_status: Option<i32>,
        } => "ran the command `{command}`, which [failed with exit status {exit_status}|was stopped by a signal]",
        /// It failed with an error of the contract.
        Failed { cause: Box<Error> } => "failed: {cause}",
    }
}

catalog! {
    /// What is wrong with stored or exported events, a checkpoint, or the files that hold them.
    pub enum Flaw {
        /// A line is not JSON.
        NotJson { detail: Detail } => "a line is not JSON: {detail}",
        /// A line is not an event.
        NotAnEvent { detail: Detail } => "a line is not an event: {detail}",
        /// The bytes are not canonical.
        NotCanonical => "the bytes are not canonical",
        /// A member is not in its one written form.
        NotOneForm => "a member is not in its one written form",
        /// It is written in a log format this release does not read.
        FormatOther { v: u64, reads: u64 } => "written in log format {v}, which this release does not read; it writes format {reads}",
        /// Its `lake_created` says another log format than its own line, or one the release does not read.
        CreatedInAnother { format: u64, reads: u64 } => "its `lake_created` says log format {format}, another than its own line's or one this release does not read; it writes format {reads}",
        /// Its fence is below the fence of the event before it.
        FenceBelow { fence: u64, floor: u64 } => "it carries fence {fence}, below the fence {floor} of the event before it: fences never fall",
        /// Its log format is below the format of an event before it.
        FormatFalls { v: u64, floor: u64 } => "it is written in log format {v}, below the format {floor} of an event before it: a lake's formats never fall",
        /// A body only a later log format has, written in an event of an earlier one.
        KindSince { kind: String, v: u32, since: u32 } => "it is a `{kind}` event, which only log format {since} has, and it is written in log format {v}: no release wrote it",
        /// A `context` member only a later log format has, written in an event of an earlier one.
        MemberSince { member: String, v: u32, since: u32 } => "it carries `{member}`, which only log format {since} has, and it is written in log format {v}: no release wrote it",
        /// `context` carries `cause`, which the envelope carries.
        CauseInContext => "`context` carries `cause`, which the envelope carries",
        /// `context` carries `on_behalf_of`, which the envelope carries.
        OnBehalfOfInContext => "`context` carries `on_behalf_of`, which the envelope carries",
        /// The envelope carries the origin `initial`, a field's alone.
        InitialOrigin => "the envelope carries the origin `initial`, a field's alone",
        /// An event other than `record_ingested` and `output_recorded` carries `sealed`.
        SealedOn { kind: String } => "a `{kind}` event carries `sealed`, which only a `record_ingested` or an `output_recorded` carries",
        /// A `record_ingested` whose `sealed` names another source than its envelope.
        SealsAnother { sealed: SourceId } => "a `record_ingested` carries `sealed` naming the source `{sealed}`, which is not its own: an ingest is sealed under its own source's key",
        /// An event other than a `record_ingested` or a `record_quarantined` carries `delivery`.
        DeliveryOn { kind: String, v: u32 } => "a `{kind}` event of format {v} carries `delivery`, which only a `record_ingested` or a `record_quarantined` carries",
        /// An event other than a `record_ingested` carries `sealed.box`.
        BoxedOn { kind: String, v: u32 } => "a `{kind}` event of format {v} carries `sealed.box`, which only a `record_ingested` carries",
        /// A `record_ingested`'s `sealed` with no box, or a box that names
        /// no member, holds a member the patch holds too, or is not padded
        /// base64 of at least the tag's 16 bytes.
        BoxForm => "a `record_ingested` carries `sealed` with no `box`, or a `sealed.box` names no member in `sealed.fields`, or one the patch holds too, or is not padded base64 of at least 16 bytes",
        /// A `values_removed` whose selection is a record or a quarantined
        /// row, which only a `values_erased` carries.
        RemovedSelection { selection: String } => "a `values_removed` carries a `{selection}` selection, which only a `values_erased` carries: a removal selects by its source",
        /// An event other than `record_ingested` carries `upstream`.
        UpstreamOn { kind: String } => "a `{kind}` event carries `upstream`, which only a `record_ingested` event carries",
        /// The hash does not match the event.
        HashMismatch => "the hash does not match the event",
        /// The engine's record of the event disagrees with its bytes.
        Disagrees => "the engine's record of the event disagrees with its bytes",
        /// Another position stands where one belongs, or none does.
        Position {
            expected: Position,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            found: Option<Position>,
        } => "[position {found} stands where |expected ]position {expected}[{?found} belongs]",
        /// It does not name the hash of the event before it.
        PrevHash => "it does not name the hash of the event before it",
        /// A line holds `events` or `frame` and is no frame.
        NotAFrame => "a line holds `events` or `frame` and is no frame: a frame holds those two and `v` alone, `events` a count from 1, and `frame` an object of the members a frame may hold",
        /// A frame's log format is not its events'.
        FrameOther { frame: u64, v: u64 } => "a frame of log format {frame} covers an event of format {v}: a frame holds its events' format",
        /// A frame covers more events than its segment holds after it.
        FrameShort { events: u64, held: u64 } => "a frame covers {events} events, and its segment holds {held} of them after it",
        /// A frame line stands among the lines a frame covers.
        FrameInFrame => "a frame line stands among the lines a frame covers",
        /// An event's line holds a member its frame holds.
        FramedTwice { member: String } => "its line holds `{member}`, which its frame holds",
        /// A line holds `block` and is no block's first line.
        NotABlock => "a line holds `block` and is no block's first line: it holds `block` and `v` alone, `block` an object of `end`, `events`, `first`, `hash`, `prev`, `raw` and `stored`, `events` a count from 1 and `end` no position before the block's last",
        /// A block's bytes do not inflate to the lines its first line names.
        BlockBytes => "a block's bytes do not inflate by zlib to the `raw` bytes of lines, each ended by a line feed, that its first line names",
        /// An append's blocks end before its last position.
        AppendShort { end: Position } => "an append's blocks end before its last position {end}",
        /// A segment's first event line does not hold its `position` and its `prev`.
        StartUnheld => "it is a segment's first event line, and does not hold both its `position` and its `prev`",
        /// Its `known_at` is before that of the event before it.
        KnownAtBack { known_at: Timestamp, before: Timestamp } => "its known_at {known_at} is before the {before} of the event before it",
        /// It holds a number written as an integer beyond ±(2^53 − 1).
        IntegerTooLarge { n: serde_json::Number } => "the integer {n} in it is beyond ±(2^53 − 1), which not every reader reads exactly",
        /// A segment begins there, and its first event is no checkpoint.
        NoCheckpoint => "a segment begins there, and its first event is no checkpoint",
        /// It ends before a position it should hold.
        EndsBefore { position: Position } => "it ends before position {position}",
        /// It ends inside a set of declarations.
        EndsInsideSet => "it ends inside a set of declarations: the set's last declaration is missing",
        /// It holds no event at the position.
        NoEvent { position: Position } => "it holds no event at position {position}",
        /// A migration moves a key the lake does not hold.
        MovesUnheld {
            #[serde(rename = "type")]
            ty: TypeName,
            key: RecordKey,
        } => "a migration moves `{ty}` `{key}`, which the lake does not hold",
        /// A value type's renames reach other types than those that use it.
        RenamesOtherTypes { value_type: String } => "it renames values of `{value_type}` in other types than those that use it",
        /// An `output_recorded` event carries both `output` and `output_at`, or neither.
        OutputOnce => "an `output_recorded` event carries both `output` and `output_at`, or neither",
        /// It names an output that is not its call's latest.
        NotLatestOutput { at: Position } => "it names the output at position {at}, which is not its call's latest output",
        /// It records under a seam that is the store's own.
        OwnSeam { seam: String } => "it records under `{seam}`: a seam that begins `sys:` is the store's own",
        /// It declares or writes a type whose name is the store's own.
        OwnType {
            #[serde(rename = "type")]
            ty: TypeName,
        } => "it declares or writes the type `{ty}`: a name that begins `sys:` is the store's own, for what it keeps of a view",
        /// It writes a record of a view.
        ViewRecord {
            #[serde(rename = "type")]
            ty: TypeName,
        } => "it writes a record of `{ty}`, a view, whose records are computed",
        /// A checkpoint does not follow the position before it.
        CheckpointFollows { through: Position } => "the checkpoint says it follows position {through}",
        /// A checkpoint's hash is not that of the event before it.
        CheckpointHash => "the checkpoint's hash is not the hash of the event before it",
        /// A checkpoint's segment list has a range out of place.
        CheckpointRange { first: Position, last: Position, next: u64 } => "the checkpoint's segment list has the range {first}..={last} where one starting at {next} belongs",
        /// A checkpoint's segment list does not end where it does.
        CheckpointEnd { through: Position } => "the checkpoint's segment list does not end at position {through}",
        /// A segment differs from what a checkpoint recorded.
        SegmentDiffers { first: Position, at: Position } => "the segment from position {first} differs from what the checkpoint at {at} recorded",
        /// A segment a checkpoint records is missing.
        SegmentMissing { first: Position, at: Position } => "the segment from position {first} is missing; the checkpoint at {at} records it",
        /// A migration cannot convert a record.
        CannotConvert {
            #[serde(rename = "type")]
            ty: TypeName,
            key: RecordKey,
        } => "a migration cannot convert `{ty}` `{key}`",
        /// The log changes a record before any event wrote it.
        ChangedUnwritten {
            #[serde(rename = "type")]
            ty: TypeName,
            key: RecordKey,
        } => "it changes `{ty}` `{key}` before any event wrote it",
        /// A new version of a source's key under an id the log names for
        /// one left behind.
        KeyNamedAgain { source: SourceId, key: KeyId } => "it made the source `{source}` a new version `{key}`, an id the log names for a key left behind: the log would name one version for two keys",
        /// The engine handed records out of key order.
        OutOfKeyOrder {
            #[serde(rename = "type")]
            ty: TypeName,
            key: RecordKey,
            before: RecordKey,
        } => "the engine handed `{ty}` out of key order, `{key}` after `{before}`",
        /// A stored proposal holds no write.
        ProposalWithoutWrite { proposal: ProposalId } => "it holds proposal `{proposal}` without its write",
        /// The projection holds something it cannot read, named as its table names it.
        Unreadable { what: String, detail: Detail } => "it holds {what} it cannot read: {detail}",
        /// A system type has no schema hash.
        NoSchemaHash {
            #[serde(rename = "type")]
            ty: TypeName,
        } => "the system type `{ty}` has no schema hash",
        /// The fold cannot order a type's computed fields.
        CannotOrder {
            #[serde(rename = "type")]
            ty: TypeName,
            cause: Box<Error>,
        } => "the fold cannot order the computed fields of `{ty}`: {cause}",
        /// The fold cannot compute a type's derived fields.
        CannotDerive {
            #[serde(rename = "type")]
            ty: TypeName,
            cause: Box<Error>,
        } => "the fold cannot compute the derived fields of `{ty}`: {cause}",
        /// A line of a kind it does not know.
        UnknownLine => "it holds a line it does not know",
        /// Its last commit line follows no event of its segment.
        CommitWithoutEvent => "its last commit line follows no event of its segment",
        /// A commit line does not hold exactly its group's index lines.
        CommitNotGroup => "the commit line does not hold its group's index lines: each event's position, fence, offset, length, id, prev and hash",
        /// A checkpoint is not the first event of a later file.
        CheckpointNotFirst => "a checkpoint is not the first event of a later file",
        /// A checkpoint does not name the position and hash before it.
        CheckpointPrev => "the checkpoint does not name the position and hash before it",
        /// A checkpoint does not list the files before it.
        CheckpointFiles => "the checkpoint does not list the files before it",
        /// A later file does not start with a checkpoint.
        LaterWithoutCheckpoint => "a later file does not start with a checkpoint",
        /// Another file follows than the one that belongs.
        NextFile { name: String, first: u64 } => "the next file is {name}, starting at {first}",
        /// A file is not named by a first position in 20 digits.
        FileName { name: String } => "the file {name} is not named by a first position in 20 digits",
        /// A file does not end in a line feed.
        NoLineFeed { name: String } => "the file {name} does not end in a line feed",
        /// A file holds no event.
        NoEventIn { name: String } => "the file {name} holds no event",
        /// There is no segment file.
        NoSegmentFile => "there is no segment file under log/",
        /// A segment has no index file beside it.
        IndexMissing { name: String } => "the segment {name} has no index file",
        /// An event's `id` is not 32 lower-case hex digits.
        IdNotOfForm => "its `id` is not 32 lower-case hex digits",
        /// An event carries another fence than its writer's lease had.
        FenceMismatch { carried: u64, lease: u64 } => "an event carries fence {carried}, and its writer's lease had fence {lease}",
        /// The engine and the file digest a segment differently.
        DigestDiffers { engine: String, file: String } => "the engine digests the segment before it as `{engine}`, and the file's is `{file}`",
        /// The engine holds no event of the segment before to seal.
        NothingToSeal => "the engine holds no event of the segment before it to seal",
        /// A file ends before its committed events do.
        Truncated => "it ends before its committed events do",
    }
}

catalog! {
    #[non_exhaustive]
    /// Why the lake cannot answer now. Retrying may help; the sentence says what the operator can do.
    pub enum Situation {
        /// Another writer holds the lake's writer lease.
        LeaseHeld { holder: String, fence: u64 } => "the lake's writer lease is held by `{holder}` (fence {fence}); it must be released before another writer can take it",
        /// The lease's lock is held: by the writer its row names, by a session still ending, or by another schema whose name shares the lock.
        LeaseLocked {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            holder: Option<String>,
            fence: u64,
        } => "the lake's writer lease cannot be taken: its lock is held, and the lease row [names `{holder}` ](fence {fence})[{?holder}| names no holder]. Either that writer holds it, or a writer's session is still ending, or another schema's name hashes to the same lock; retry once the writer is gone, or give this lake another schema",
        /// The caller's lease is stale: another holds the lake's lease now, or no one does.
        LeaseStale {
            fence: u64,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            holder: Option<String>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            current: Option<u64>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            undone: Option<Act>,
        } => "the lease with fence {fence} is stale: [`{holder}` holds the lake's writer lease[ with fence {current}]|[the lease row records fence {current} and no holder|no one holds the lake's writer lease]][; {undone}]",
        /// The caller's lease is not held by this handle.
        LeaseNotHeld {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            fence: Option<u64>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            undone: Option<Act>,
        } => "the lease[ with fence {fence}] is not held by this handle[; {undone}]",
        /// The lake is open read-only here; whether another process holds its writer lease.
        ReadOnly {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            lake: Option<String>,
            #[serde(default)]
            leased_elsewhere: bool,
        } => "[lake `{lake}`|this lake] is open read-only here[{?leased_elsewhere}; another process holds its writer lease|[{?lake}; open it for writing to take the lease]]",
        /// There is no lake where the location says, in the schema looked in where the engine keeps one per lake.
        NoLake {
            lake: String,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            schema: Option<String>,
        } => "there is no lake `{lake}` [in the schema `{schema}`|where its location says]; open it with `create` to make it",
        /// This server serves no lake of the name.
        NotServed { lake: String } => "this server serves no lake `{lake}`",
        /// The host closed the lake for a while; it is served again when the host reopens it. The store never says it: a host says it of a lake it closed.
        Closed { lake: String } => "lake `{lake}` is closed for now; nothing was read or written",
        /// The lake that lends a borrowed type could not be opened or did not answer; its own situation is never in the answer, and `{ty}` is the borrowing lake's name for the type.
        LenderUnreachable { lake: String, #[serde(rename = "type")] ty: TypeName } => "the lake `{lake}` that lends `{ty}` cannot answer now",
        /// A connection or a principal sent more requests in a second than the server's bound on its rate.
        RateBound { per: Per, most: Requests, retry_after: u64 } => "this {per} sent more than its bound of {most} a second; nothing was done: wait {retry_after} s and send it again",
        /// A principal has as many requests being answered as the server's bound lets one have at once.
        InFlightBound { most: Requests } => "the principal has its bound of {most} being answered at once; nothing was done: send it again once one is answered",
        /// A part every lake of this engine has is missing: something else made what is there.
        Unmade { part: Part } => "this engine did not create what is there: {part} is missing",
        /// The lake has no projection yet.
        NoProjection { lake: String } => "lake `{lake}` has no projection yet; open it for writing first",
        /// The lake's projection was laid out by another build: nothing reads it; a writer's open carries an older one up, and a rebuild makes any anew.
        ProjectionLayout {
            lake: String,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            found: Option<u64>,
            wanted: u64,
        } => "lake `{lake}`'s projection [has layout {found}|has no layout number], and this build reads layout {wanted}; nothing was read from it: a writer's open carries an older layout up, and any other is rebuilt from the log with `lakelands rebuild`",
        /// The lake's log is written in the format of another release: nothing reads it and nothing is appended.
        LogFormat { lake: String, found: u64, reads: u64, oldest: Option<u64> } => "lake `{lake}` is written in log format {found}, and this release reads log format[s {oldest} to] {reads} and writes {reads}; nothing was read from it and nothing appended",
        /// The lake holds a type of the host's vocabulary in an older form, one without fields the vocabulary has since added, and only a writer's open declares it again.
        VocabularyUpgradeOwed { lake: String, #[serde(rename = "type")] ty: TypeName } => "lake `{lake}` holds `{ty}` without fields the host vocabulary has since added to it: a writer's open declares it again, so open it once for writing, and it is read; nothing was read from it",
        /// The lake could not be compacted while a reader holds a snapshot.
        Busy { lake: String } => "lake `{lake}` could not be compacted: a reader holds a snapshot of its projection; nothing a read answers has changed, so compact again when the reader is done",
        /// The projection is behind the log and could not catch up; nothing was appended.
        Behind {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            cause: Option<Box<Error>>,
        } => "the lake's projection is behind its log and could not catch up; nothing was appended[ ({cause})]",
        /// A key of a source that the key store does not give, with no act that forgot the source.
        KeyMissing { source: SourceId, key: KeyId } => "the key store does not give the key `{key}` of the source `{source}`, and no act forgot that source; a lost key is never read as an erasure",
        /// A sealed value that does not open under the key its event names.
        Unsealable { position: Position } => "a sealed value of the event at position {position} does not open under the key it names: the key store gives another key under that id, or the event was changed",
        /// A key of a source that the key store gives with other bytes than the ones that sealed the source's values; nothing was read under it and nothing appended.
        KeyOther { source: SourceId, key: KeyId, position: Position } => "the key store gives another key under `{key}` of the source `{source}` than the one that sealed the event at position {position}; nothing was opened or sealed under it and nothing appended: give the lake the key store that holds the key it sealed with",
        /// The write was decided while the projection was behind the log; nothing was appended.
        DecidedBehind => "this write was decided while the lake's projection was behind its log; nothing was appended",
        /// What was appended from a position is in the log and not folded yet.
        NotFolded { from: Position, cause: Box<Error> } => "what was appended is in the log from position {from} and is not folded yet; the next write folds it, and a write is sent again only under its idempotency key ({cause})",
        /// An act of erasure is in the log through a position, and destroying its keys or restating the projection after it failed.
        ActUnfinished { at: Position, cause: Box<Error> } => "the act is in the log through position {at}, and finishing it failed: {cause}; until it is finished its keys may be kept and the projection may hold what it erased, so repeat the act as it was, which appends nothing again, or open the lake for writing: either finishes it",
        /// An act of erasure made in parts is in the log through a position, and its later parts are not.
        ActStopped { at: Position, cause: Box<Error> } => "the act is in the log in part, through position {at}, and it stopped before the rest: {cause}; clear what that names, then repeat the act as it was, which takes it up and appends only the rest",
        /// A write is in the log at a position, and making its answer failed.
        AnsweredNot { at: Position, cause: Box<Error> } => "the write is in the log at position {at}, and making its answer failed: {cause}; a write is sent again only under its idempotency key",
        /// A write is in the log through a position, and destroying the key of the quarantined record it closed failed.
        KeyKept { at: Position, cause: Box<Error> } => "the write is in the log through position {at}, and destroying the key of the quarantined record it closed failed: {cause}; the key is held until the lake is next opened for writing, which destroys it; a write is sent again only under its idempotency key",
        /// The lake's names moved while the write waited; send it again.
        Moved => "the lake's names moved while this write waited; send it again",
        /// The types a write reads, or what its principal is shown of them, moved while the write waited; send it again.
        TypesMoved => "the lake's types moved while this write waited; send it again",
        /// The lake was written faster than a job's view moved: at each try its tail was longer than one turn may read; nothing was appended.
        TailOverran { tries: u32, bound: u32 } => "the lake was written faster than this work's view could move up: the writes past it were still more than one turn reads (`limits.part_tail`, {bound}) after {tries} attempt(s); nothing was appended, so send it again",
        /// A call of a verb that reaches outside the lake failed before its executor was handed it.
        Executor { retry: Retry, cause: Box<Error> } => "the verb's executor was not handed this call ({cause}); {retry}",
        /// A call's executor answered, recording its answer failed, and the answer is held and recorded before the next write; what sending it again answers, unless it has no key.
        AnswerHeld {
            answered: Value,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            retry: Option<Resent>,
            cause: Box<Error>,
        } => "the verb's executor answered this call, and recording its answer, {answered}, failed: {cause}; the answer is held and recorded before the next write[; {retry}]",
        /// A call's executor answered, and recording its answer failed.
        AnswerLost { answered: Value, cause: Box<Error> } => "the verb's executor answered this call with {answered}, and recording its answer failed: {cause}",
        /// The store's work stopped unexpectedly.
        Stopped { detail: Detail } => "the store's work stopped unexpectedly: {detail}",
        /// Stored or exported events, or the files that hold them, are damaged, at a position if one.
        Damaged {
            part: Part,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            position: Option<Position>,
            #[serde(with = "closed")]
            flaw: Flaw,
        } => "{part} is damaged[ at position {position}]: {flaw}",
        /// The storage failed.
        Storage { doing: Doing, part: Part, detail: Detail } => "the storage failed while {doing} {part}: {detail}",
        /// The disk, the volume or the database server written to had no room left: free space there, then repeat what failed, a writer's open by opening the lake again. A writer's open refused with it, and not with it as the cause of `not_folded`, appended nothing.
        NoRoom {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            part: Option<Part>,
            detail: Detail,
        } => "there is no room left to write [{part}|to the lake's storage]: {detail}; free space there, then repeat what failed: for a writer's open, open the lake again",
        /// An append to the log failed; what it left, and why the cut after it failed where it did.
        AppendFailed {
            detail: Detail,
            left: Left,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            cut: Option<Box<Error>>,
        } => "appending to the log failed: {detail}[; {left}][ ({cut})]",
        /// A sync of the log failed on this handle, and writing and syncing its group again failed too: it appends, seals and takes the lease no more until the lake is opened again, whose open checks the group it left.
        Unsynced => "a sync of the log failed on this handle and writing it again failed too, so it writes nothing more: open the lake again, and its open checks what the last append left",
        /// A seal's step was taken and syncing its directory failed: the next segment is in the log's files, and the outcome is not known.
        SealUnsure { detail: Detail } => "syncing the log's directory failed: {detail}; the next segment is in the log's files and its name's sync failed: every handle reads it, and the outcome is not known",
        /// A segment was sealed through a position, and this handle then failed to read on.
        SealedNotRead { last: Position, cause: Box<Error> } => "the segment through position {last} is sealed and the next one is in the log's files, synced; this handle then failed to read on: {cause}",
        /// A compaction failed, and the projection is as it was.
        CompactFailed { lake: String, detail: Detail } => "lake `{lake}` could not be compacted, and its projection is as it was: {detail}",
        /// The lake's projection is being rebuilt: another handle is building it, or it may hold what an act has taken.
        Rebuilding { lake: String } => "lake `{lake}`'s projection is being rebuilt; nothing was changed, so try again once the rebuild has ended",
        /// No projection built beside the lake's is marked built for this lake by this build.
        NoScratch { lake: String } => "no projection built beside lake `{lake}`'s is marked built for this lake and this build's layout; nothing was changed",
        /// The projection built beside the lake's does not reach the log's tip and its hash.
        ScratchBehind {
            lake: String,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            marked: Option<Position>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            tip: Option<Position>,
        } => "the projection built beside lake `{lake}`'s reaches [position {marked}|no position], and the log [ends at position {tip}|is empty] or holds another hash there; nothing was changed: fold the scratch to the log's end and mark it built",
        /// Another handle reads the projection a swap would replace.
        SwapBusy { lake: String } => "lake `{lake}`'s projection is open on another handle, so the one built beside it was not put in its place; nothing was changed, so swap again once that handle is closed",
        /// Every event was imported, and folding the projection failed.
        ImportNotFolded { cause: Box<Error> } => "every event was imported, and folding the projection failed: {cause}; a writer's open folds it again",
        /// An import stopped part way, at the position it reached.
        ImportStopped { reached: Position, lake: String, cause: Box<Error> } => "the import stopped at position {reached}: {cause}; the lake `{lake}` holds the export's events before that position, a true prefix that is not the exported lake, and refuses another import; remove it and import again",
        /// The PostgreSQL server is older than the engine needs.
        ServerTooOld { major: u32, minor: u32 } => "the server is PostgreSQL {major}.{minor}; the engine needs PostgreSQL 18 or newer, and nothing was created",
        /// A transaction-mode connection pooler seems to sit in front of the server.
        Pooler => "the connection does not keep its session; a transaction-mode connection pooler seems to sit in front of the server. The writer lease is a session lock, which such a pooler loses or hands to another client, so the lake was not opened for writing. Connect directly or through a session-mode pooler.",
        /// TLS cannot be set up for the lake's connection, with the library's words if it gave any.
        Tls {
            problem: Tls,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            detail: Option<Detail>,
        } => "TLS cannot be set up: {problem}[: {detail}]",
        /// The lake's names cannot all become tools.
        ToolNames {
            #[serde(with = "closed::list")]
            problems: Vec<NameProblem>,
        } => "the lake's names cannot all become tools[: {problems}]",
        /// No writer door named for the lake took a forwarded call; nothing was written.
        NotForwarded {
            lake: String,
            doors: u32,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            last: Option<Box<Error>>,
        } => "none of the {doors} writer door(s) named for lake `{lake}` took the call: each holds no lease or was not reached before the call was sent, so nothing was written[ (the last: {last})]",
        /// A forwarded call was sent, and the writer was lost before it answered.
        ForwardLost {
            lake: String,
            #[serde(with = "closed")]
            exchange: Exchange,
        } => "the call was sent to the writer of lake `{lake}`, which then {exchange}; whether it landed is not known, and it is not sent again: retry it under its idempotency key, which answers the first call's outcome if it landed, or read the lake to learn it",
        /// The handle has not read the lake through a position its own write answered.
        NotFoldedYet { at: Position, folded: Position } => "this handle has read the lake through position {folded} and not yet through position {at}, which a write through it answered; it answers no read from before its own write, so read again shortly",
        /// An exchange with a remote end failed.
        Remote {
            #[serde(with = "closed")]
            remote: Remote,
            #[serde(with = "closed")]
            exchange: Exchange,
        } => "calling {remote}: {exchange}",
    }
}

impl Situation {
    /// Whether the same call may be sent again, and what the failed call
    /// left in the lake, as this situation's sentence and the places that
    /// raise it decide; `Unknown` where they do not. Every situation is
    /// named and no arm catches the rest: a new one gives both answers, or
    /// does not compile.
    pub(super) fn answers(&self) -> (SendAgain, Written) {
        use SendAgain as S;
        use Situation as T;
        use Written as W;
        match self {
            // Another writer, or how the lake is opened, stands in the way.
            T::LeaseHeld { .. }
            | T::LeaseLocked { .. }
            | T::LeaseStale { .. }
            | T::LeaseNotHeld {
                undone: Some(_), ..
            }
            | T::ReadOnly { .. }
            | T::NoLake { .. }
            | T::NotServed { .. }
            | T::Closed { .. } => (S::AfterChange, W::Nothing),
            // The lease went with a commit on its way: it may have landed.
            T::LeaseNotHeld { undone: None, .. } => (S::UnderKey, W::Unknown),
            // What the lake, its files or its server must first be given.
            T::Unmade { .. }
            | T::NoProjection { .. }
            | T::ProjectionLayout { .. }
            | T::LogFormat { .. }
            | T::VocabularyUpgradeOwed { .. }
            | T::Unsealable { .. }
            | T::Unsynced
            | T::NoScratch { .. }
            | T::ScratchBehind { .. }
            | T::SwapBusy { .. }
            | T::ServerTooOld { .. }
            | T::Pooler
            | T::Tls { .. }
            | T::ToolNames { .. } => (S::AfterChange, W::Nothing),
            // A key refused: raised before a write, and after one whose
            // recording asks for the key again.
            T::KeyMissing { .. } | T::KeyOther { .. } => (S::AfterChange, W::Unknown),
            // What passes by itself, before anything was written.
            T::LenderUnreachable { .. }
            | T::RateBound { .. }
            | T::InFlightBound { .. }
            | T::Busy { .. }
            | T::DecidedBehind
            | T::Moved
            | T::TypesMoved
            | T::Rebuilding { .. }
            | T::NotFoldedYet { .. } => (S::AsIs, W::Nothing),
            // Nothing was written, and no word on sending again.
            T::Behind { .. } | T::CompactFailed { .. } | T::NotForwarded { .. } => {
                (S::Unknown, W::Nothing)
            }
            T::NotFolded { .. } => (S::UnderKey, W::All),
            T::ActUnfinished { .. } => (S::AsIs, W::All),
            T::ActStopped { cause, .. } => match cause.send_again() {
                S::AfterChange => (S::AfterChange, W::Part),
                _ => (S::AsIs, W::Part),
            },
            T::AnsweredNot { .. } | T::KeyKept { .. } => (S::UnderKey, W::All),
            // Raised in a later turn of an act too, after earlier turns
            // appended.
            T::TailOverran { .. } => (S::AsIs, W::Unknown),
            T::Executor { retry, cause } => {
                let send = match retry {
                    Retry::Call => S::AsIs,
                    Retry::OtherKey => S::OtherKey,
                    Retry::Propose => S::Propose,
                    Retry::Unknown(_) => S::Unknown,
                };
                // The call's event is in the log, unless the append itself
                // was refused as decided behind.
                let written = match cause.situation() {
                    Some(T::DecidedBehind) => W::Nothing,
                    _ => W::All,
                };
                (send, written)
            }
            T::AnswerHeld { retry, .. } => {
                let send = match retry {
                    Some(Resent::OtherKey) => S::UnderKey,
                    Some(Resent::Propose) => S::Propose,
                    Some(Resent::Unknown(_)) | None => S::Unknown,
                };
                (send, W::All)
            }
            T::AnswerLost { .. } => (S::Unknown, W::Part),
            T::SealedNotRead { .. } => (S::Unknown, W::All),
            T::ImportNotFolded { .. } => (S::AfterChange, W::All),
            T::ImportStopped { .. } => (S::AfterChange, W::Part),
            T::Damaged { .. } | T::NoRoom { .. } => (S::AfterChange, W::Unknown),
            T::AppendFailed { left, cut, .. } => {
                let unsynced = cut
                    .as_ref()
                    .is_some_and(|c| matches!(c.situation(), Some(T::Unsynced)));
                match left {
                    Left::Nothing if unsynced => (S::AfterChange, W::Nothing),
                    Left::Nothing => (S::AsIs, W::Nothing),
                    // A whole group may still lie in the log, which a later
                    // open keeps; a handle left unsynced writes no more.
                    Left::Uncut if unsynced => (S::AfterChange, W::Unknown),
                    Left::Uncut => (S::UnderKey, W::Unknown),
                    Left::Unsure => (S::UnderKey, W::Unknown),
                    Left::Unknown(_) => (S::Unknown, W::Unknown),
                }
            }
            T::ForwardLost { .. } => (S::UnderKey, W::Unknown),
            T::Stopped { .. }
            | T::Storage { .. }
            | T::SealUnsure { .. }
            | T::Remote { .. }
            | T::Unknown(_) => (S::Unknown, W::Unknown),
        }
    }
}

#[cfg(test)]
mod tests;
