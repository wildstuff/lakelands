//! The `borrowed` door: a type this lake borrows, read in the lake that
//! lends it (`docs/decisions/123-a-lake-may-borrow-a-type-of-another-lake-and-that-lake-answers-it.md`).
//!
//! The server opens the lender by its id, read-only where it does not
//! serve it, and resolves the caller's own credential there: a key, the
//! principal a host forwards for, or the local user. What the lender
//! answers passes through unchanged; the one thing said only here is why
//! the lender could not be opened, which goes to the log and never to the
//! caller.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use lakelands_api::catalog::Catalog;
use lakelands_api::error::Situation;
use lakelands_api::id::{LakeId, Position, RecordKey};
use lakelands_api::query::Search;
use lakelands_api::read::{Find, Get};
use lakelands_api::seam::{Credential, PrincipalResolver};
use lakelands_api::write::BorrowDecl;
use lakelands_api::{Error, LakeStore, Missing, Principal, Refusal, Result, TypeName};
use lakelands_core::borrow::Lender;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::doors::{Fault, args, to_json};
use crate::http::LakeOpener;
use crate::resolver::HostEntry;

/// How one caller's borrowed reads reach their lenders: the opener that
/// finds a lender by its id, the resolver that says who the caller is
/// there, and the caller's credential.
#[derive(Clone)]
pub struct Lending {
    open: Arc<LenderOpener>,
    resolver: Arc<dyn PrincipalResolver>,
    credential: Credential,
}

/// A lender being opened, for one borrowed read.
pub type LenderOpening = Pin<Box<dyn Future<Output = Result<Arc<dyn LakeStore>>> + Send>>;

/// Opens a lender by its id, for one borrowed read: what it opens is held
/// for that read only, so each read sees the lender as it is then.
pub type LenderOpener = dyn Fn(&LakeId) -> LenderOpening + Send + Sync;

impl Lending {
    /// Lending through `open`, the lakes a server holds open, the caller
    /// resolved by `resolver` from `credential` in each lender.
    pub fn new(
        open: Arc<LakeOpener>,
        resolver: Arc<dyn PrincipalResolver>,
        credential: Credential,
    ) -> Lending {
        let open =
            move |lake: &LakeId| -> LenderOpening { Box::pin(std::future::ready(open(lake))) };
        Lending::opening(Arc::new(open), resolver, credential)
    }

    /// Lending through `open`, which opens each lender anew for each read.
    pub fn opening(
        open: Arc<LenderOpener>,
        resolver: Arc<dyn PrincipalResolver>,
        credential: Credential,
    ) -> Lending {
        Lending {
            open,
            resolver,
            credential,
        }
    }

    /// The same lending, for a call `host` forwards: a lender the host
    /// may not forward to for the principal does not show it the type,
    /// as the lake the call names would not have taken it.
    pub(crate) fn through(self, host: &HostEntry) -> Lending {
        let resolver = Arc::new(HostGate {
            host: host.clone(),
            inner: self.resolver,
        });
        Lending { resolver, ..self }
    }

    /// One read of the `borrowed` door, as `who` in the borrowing lake
    /// `c`: `type` names the borrowed type, `read` the read, the rest
    /// are that read's own arguments; `label` names the tool in a fault.
    pub(crate) async fn read(
        &self,
        c: &dyn Catalog,
        who: &Principal,
        label: &str,
        a: Map<String, Value>,
    ) -> Result<Value, Fault> {
        let (decl, read, a) = borrowed(c, who, label, a).await?;
        let store = (self.open)(&decl.lender)
            .await
            .inspect_err(|e| {
                eprintln!(
                    "lakelands: the lender `{}` of `{}` could not be opened: {e}",
                    decl.lender, decl.name
                );
            })
            .ok();
        let lender = Lender {
            store: store.as_deref(),
            principals: self.resolver.as_ref(),
            credential: &self.credential,
            borrow: &decl,
        };
        dispatch(&lender, label, &read, a).await
    }
}

/// A `borrowed` read where the session has no way to reach a lender:
/// the type is checked as any read checks it, then the lender cannot
/// answer.
pub(crate) async fn unlent(
    c: &dyn Catalog,
    who: &Principal,
    label: &str,
    a: Map<String, Value>,
) -> Result<Value, Fault> {
    let (decl, _, _) = borrowed(c, who, label, a).await?;
    let (lake, ty) = (decl.lender.to_string(), decl.name);
    Err(Error::unavailable(Situation::LenderUnreachable { lake, ty }).into())
}

/// The door's own arguments: the type, and which read.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    #[serde(rename = "type")]
    ty: TypeName,
    read: Read,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Read {
    Get,
    Find,
    Search,
    Resolve,
}

/// The declaration `type` names among the lake's borrows, the read, and
/// the read's own arguments.
async fn borrowed(
    c: &dyn Catalog,
    who: &Principal,
    label: &str,
    mut a: Map<String, Value>,
) -> Result<(BorrowDecl, Read, Map<String, Value>), Fault> {
    let head: Map<String, Value> = ["type", "read"]
        .into_iter()
        .filter_map(|k| a.remove_entry(k))
        .collect();
    let Head { ty: name, read } = args(label, &head)?;
    let lake = c.describe(who, Default::default()).await?.data;
    let decl = lake.borrows.into_iter().find(|b| b.name == name);
    let decl = decl.ok_or(Error::NotFound {
        missing: Missing::Type { name },
    })?;
    Ok((decl, read, a))
}

async fn dispatch(
    lender: &Lender<'_>,
    label: &str,
    read: &Read,
    mut a: Map<String, Value>,
) -> Result<Value, Fault> {
    Ok(match read {
        Read::Get => to_json(&lender.get(args::<Get>(label, &a)?).await?),
        Read::Find => to_json(&lender.find(args::<Find>(label, &a)?).await?),
        Read::Search => {
            // The type searched is the borrowed one, the lender's own.
            let ty = Value::String(lender.borrow.name.to_string());
            a.insert("type".into(), ty);
            to_json(&lender.search(args::<Search>(label, &a)?).await?)
        }
        Read::Resolve => {
            let r = args::<Resolve>(label, &a)?;
            to_json(&lender.resolve(&r.keys, r.as_of).await?)
        }
    })
}

/// The arguments of a `resolve`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resolve {
    keys: Vec<RecordKey>,
    #[serde(default)]
    as_of: Option<Position>,
}

/// A forwarded caller's resolver in a lender: only where the host may
/// forward for the principal there.
struct HostGate {
    host: HostEntry,
    inner: Arc<dyn PrincipalResolver>,
}

#[async_trait]
impl PrincipalResolver for HostGate {
    async fn resolve(&self, lake: &LakeId, credential: &Credential) -> Result<Principal> {
        match credential {
            Credential::Forwarded { principal, .. } if !self.host.may(lake, principal) => {
                Err(Error::refused(None, Refusal::NotGranted))
            }
            _ => self.inner.resolve(lake, credential).await,
        }
    }
}
