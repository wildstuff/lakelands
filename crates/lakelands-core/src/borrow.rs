//! Resolving keys of a borrowed type in its lender
//! (`docs/decisions/123-a-lake-may-borrow-a-type-of-another-lake-and-that-lake-answers-it.md`).
//!
//! A borrowing lake holds addresses: keys of a type another lake keeps.
//! [`resolve`] reads the records at those keys from the lender alone,
//! through the lender's own catalog door and under the lender's rules, as
//! an export reads a lake from beside it: no method on the engine seam or
//! the store facade, and the borrowing lake's engine reads nothing of the
//! lender.
//!
//! The caller's credential is resolved once in the lender, and the keys
//! are read with one `find` there: `in` over a key of one field, an `or`
//! of `eq` per key otherwise. Nothing of the lender's declaration is read,
//! since the lender shows its declarations only to a principal and judges
//! that read as any other. A re-key is found in the lender's own answer
//! instead: the lender refuses the filter when a key field is gone or of
//! another kind, and a record answered under a key that was not asked
//! says the fields are no longer the key. Either refuses the whole call,
//! and only a caller the lender shows the type reaches it.
//!
//! Every other outcome is one entry per key asked, in the order asked:
//!
//! - the record, as the lender's reader sees it;
//! - `borrowed_not_shown`, for every key, when the caller holds nothing in
//!   the lender or is not shown the type, whether the type is secret or
//!   kept by name: the lender's two answers to such a caller read alike
//!   here;
//! - `borrowed_gone` where the lender shows no record at the key: retired,
//!   forgotten or outside the caller's `only` alike, as the lender's own
//!   `get` does not tell them apart.
//!
//! A lender the host could not open, or that cannot answer now, is
//! `lender_unreachable` for the whole call. It names the lake and the type
//! and never wraps the lender's own situation, which stays with the host
//! that opened it. The answer carries the lender's position, at `as_of`
//! where one is given; it has no cursor, as its keys are bounded by the
//! lender's `max_limit` and a set past it is refused `too_large`, never
//! cut.

use lakelands_api::catalog::{LakeStore, Resolved};
use lakelands_api::error::{Case, Said, Situation};
use lakelands_api::expr::{CmpOp, Condition, Expr, Literal};
use lakelands_api::id::{Position, RecordKey};
use lakelands_api::key::{key_component, key_components};
use lakelands_api::ontology::StorageKind;
use lakelands_api::read::{Find, Found, ReadAt, Reply};
use lakelands_api::seam::{Credential, PrincipalResolver};
use lakelands_api::write::{BorrowDecl, BorrowedKeyField};
use lakelands_api::{Error, Missing, Principal, Refusal, Result, Value, WriteContext};

/// The records of `borrow` at `keys`, read from its lender by the
/// principal `credential` stands for there.
///
/// `lender` is the lender's store, as the host holds it or opened it
/// read-only by its `Location`; `None` where the host could not open it,
/// which answers `lender_unreachable` and leaves the open's own error to
/// the host. `principals` resolves the credential in the lender.
pub async fn resolve(
    lender: Option<&dyn LakeStore>,
    principals: &dyn PrincipalResolver,
    credential: &Credential,
    borrow: &BorrowDecl,
    keys: &[RecordKey],
    as_of: Option<Position>,
) -> Result<Reply<Vec<Resolved>>> {
    let Some(lender) = lender else {
        return Err(unreachable(borrow));
    };
    let max = lender.limits().max_limit;
    if keys.len() > max as usize {
        return Err(Error::refused(None, Refusal::TooLarge { max }));
    }
    let who = match principals.resolve(lender.lake(), credential).await {
        Ok(who) => who,
        Err(e) if not_shown(&e) => return not_shown_all(lender, borrow, keys, as_of).await,
        Err(Error::Unavailable { .. }) => return Err(unreachable(borrow)),
        Err(e) => return Err(e),
    };
    let asked: Vec<Option<Vec<String>>> = keys.iter().map(|k| components(borrow, k)).collect();
    let mut wanted: Vec<&Vec<String>> = asked.iter().flatten().collect();
    wanted.sort();
    wanted.dedup();
    let rows = match read(lender, &who, borrow, &wanted, as_of).await {
        Ok(Reply { position, data }) => (position, data),
        Err(e) if not_shown(&e) => return not_shown_all(lender, borrow, keys, as_of).await,
        Err(Error::Refused {
            reason: Refusal::Invalid(_),
            ..
        }) => return Err(rekeyed(borrow)),
        Err(Error::Unavailable { .. }) => return Err(unreachable(borrow)),
        Err(e) => return Err(e),
    };
    let (position, rows) = rows;
    let mut found: Vec<(Vec<String>, Box<_>)> = Vec::with_capacity(rows.len());
    for row in rows {
        let at = key_components(&row.key);
        if wanted.binary_search(&&at).is_err() {
            return Err(rekeyed(borrow));
        }
        found.push((at, Box::new(row)));
    }
    let data = keys
        .iter()
        .zip(&asked)
        .map(|(key, at)| {
            let row = at
                .as_ref()
                .and_then(|at| found.iter().find(|(k, _)| k == at));
            match row {
                Some((_, row)) => Resolved::Record(row.clone()),
                None => Resolved::Unresolved(Said::from(Case::BorrowedGone {
                    lake: Box::new(borrow.lender.clone()),
                    ty: borrow.name.clone(),
                    key: key.clone(),
                })),
            }
        })
        .collect();
    Ok(Reply { position, data })
}

/// The lender's one `find` over the keys that fit the borrowed key's
/// shape. With none, it still asks the lender, for at most one record it
/// discards, so a caller not shown the type is told so and nothing else.
async fn read(
    lender: &dyn LakeStore,
    who: &Principal,
    borrow: &BorrowDecl,
    wanted: &[&Vec<String>],
    as_of: Option<Position>,
) -> Result<Reply<Vec<lakelands_api::Record>>> {
    let (filter, limit) = match wanted.len() {
        0 => (None, 1),
        n => (Some(filter(&borrow.key, wanted)), n as u32),
    };
    let find = Find {
        filter,
        limit: Some(limit),
        at: ReadAt {
            as_of,
            ..ReadAt::default()
        },
        ..Find::default()
    };
    let catalog = lender.catalog(WriteContext::default());
    let Reply { position, data } = catalog.find(who, &borrow.name, find).await?;
    let rows = match data {
        Found::Records { rows, .. } if !wanted.is_empty() => rows,
        _ => Vec::new(),
    };
    Ok(Reply {
        position,
        data: rows,
    })
}

/// `in` over a key of one field; an `or` of an `and` of `eq` per key
/// otherwise. Each value is a literal of the field's declared kind.
fn filter(key: &[BorrowedKeyField], wanted: &[&Vec<String>]) -> Condition {
    let path = |f: &BorrowedKeyField| {
        Box::new(Expr::Path {
            path: vec![f.name.clone()],
        })
    };
    let lit = |f: &BorrowedKeyField, c: &str| Expr::Lit {
        value: literal(f.kind, c),
    };
    if let [only] = key {
        let list = wanted.iter().map(|k| lit(only, &k[0])).collect();
        return Expr::In {
            arg: path(only),
            list,
        }
        .into();
    }
    let each = wanted.iter().map(|k| {
        let eq = key.iter().zip(k.iter());
        let args = eq.map(|(f, c)| Expr::Cmp {
            cmp: CmpOp::Eq,
            lhs: path(f),
            rhs: Box::new(lit(f, c)),
        });
        Expr::And {
            args: args.collect(),
        }
    });
    Expr::Or {
        args: each.collect(),
    }
    .into()
}

fn literal(kind: StorageKind, component: &str) -> Literal {
    match kind {
        StorageKind::Number | StorageKind::Decimal => Literal::Number(component.to_owned()),
        StorageKind::Boolean => Literal::Bool(component == "true"),
        _ => Literal::Text(component.to_owned()),
    }
}

/// A key's components as the lender writes them, or `None` where the key
/// cannot be one of the borrowed type's: another count of components, or
/// a component its field's kind cannot hold. A number is written in its
/// canonical form, as a key is.
fn components(borrow: &BorrowDecl, key: &RecordKey) -> Option<Vec<String>> {
    let parts = key_components(key);
    if parts.len() != borrow.key.len() {
        return None;
    }
    let fit = |(f, c): (&BorrowedKeyField, String)| match f.kind {
        StorageKind::Number | StorageKind::Decimal => {
            let n = c.parse::<serde_json::Number>().ok()?;
            key_component(&Value::Number(n))
        }
        StorageKind::Boolean => (c == "true" || c == "false").then_some(c),
        _ => (!c.is_empty()).then_some(c),
    };
    borrow.key.iter().zip(parts).map(fit).collect()
}

/// Whether the lender's answer is the one it gives any caller not shown
/// the type, or holding nothing there: the type unknown to the caller, or
/// no grant.
fn not_shown(e: &Error) -> bool {
    matches!(
        e,
        Error::Refused {
            reason: Refusal::NotGranted,
            ..
        } | Error::NotFound {
            missing: Missing::Type { .. }
        }
    )
}

/// Every key's entry `borrowed_not_shown`, at `as_of` or the lender's
/// head.
async fn not_shown_all(
    lender: &dyn LakeStore,
    borrow: &BorrowDecl,
    keys: &[RecordKey],
    as_of: Option<Position>,
) -> Result<Reply<Vec<Resolved>>> {
    let position = match as_of {
        Some(at) => at,
        None => lender.head().await.map_err(|_| unreachable(borrow))?,
    };
    let lake = Box::new(borrow.lender.clone());
    let entry = || Resolved::Unresolved(Said::from(Case::BorrowedNotShown { lake: lake.clone() }));
    Ok(Reply {
        position,
        data: keys.iter().map(|_| entry()).collect(),
    })
}

fn unreachable(borrow: &BorrowDecl) -> Error {
    let (lake, ty) = (borrow.lender.to_string(), borrow.name.clone());
    Error::unavailable(Situation::LenderUnreachable { lake, ty })
}

fn rekeyed(borrow: &BorrowDecl) -> Error {
    let (lake, ty) = (Box::new(borrow.lender.clone()), borrow.name.clone());
    Error::invalid(Case::BorrowedRekeyed { lake, ty })
}

#[cfg(test)]
mod tests;
