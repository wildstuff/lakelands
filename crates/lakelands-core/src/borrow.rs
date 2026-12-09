//! Reading a borrowed type from its lender
//! (`docs/decisions/123-a-lake-may-borrow-a-type-of-another-lake-and-that-lake-answers-it.md`).
//!
//! A borrowing lake holds addresses: keys of a type another lake keeps.
//! A read of that type is a read of the lender alone, through the
//! lender's own catalog door and under the lender's rules, as an export
//! reads a lake from beside it: no method on the engine seam or the store
//! facade, and the borrowing lake's engine reads nothing of the lender.
//! [`Lender`] holds what every such read needs: the lender's store, the
//! resolver of the caller's credential there, and the borrowing lake's
//! declaration.
//!
//! [`Lender::get`], [`Lender::find`] and [`Lender::search`] are asked
//! whole of the lender and answered as the lender's own reads answer
//! them: its filter, sort, page and `total`, its refusals and its
//! position. [`Lender::resolve`] reads the records at many keys in one
//! `find` there: `in` over a key of one field, an `or` of `eq` per key
//! otherwise. Nothing of the lender's declaration is read, since the
//! lender shows its declarations only to a principal and judges that
//! read as any other. A re-key is found in the lender's own answer
//! instead, once, before any of the four reads is asked: a `find` of one
//! record holding every key field. The lender refuses its filter as
//! naming a field it does not have when a key field is gone, and a record
//! whose key is not the one its key fields make, or holding a key value
//! of another kind than declared, says the fields are no longer the key.
//! Either refuses the whole call `borrowed_rekeyed`, on every read, and
//! only a caller the lender shows the type reaches it. Every other
//! refusal of the lender is its own and passes through.
//!
//! Every other outcome of `resolve` is one entry per key asked, in the
//! order asked:
//!
//! - the record, as the lender's reader sees it;
//! - `borrowed_not_shown`, for every key, when the caller holds nothing in
//!   the lender or is not shown the type, whether the type is secret or
//!   kept by name: the lender's two answers to such a caller read alike
//!   here;
//! - `borrowed_gone` where the lender shows no record at the key: retired,
//!   forgotten or outside the caller's `only` alike, as the lender's own
//!   `get` does not tell them apart. A key that cannot be one of the
//!   borrowed type's is gone too, and is never asked: where no key is
//!   left to ask, the lender is asked only the `find` every read asks
//!   first, whether it shows the caller the type and keys it as declared,
//!   so that such a caller is told `borrowed_not_shown` as for any key,
//!   and no key is read.
//!
//! A key is compared as the lender keys it: a number in its canonical
//! form, a decimal as it was written, since the lender holds a decimal as
//! its text. `12450` and `12450.00` are two keys there; the lender's
//! filter matches both by their number, and the one not asked is passed
//! over, never read as a re-key.
//!
//! A lender the host could not open, or that cannot answer now, is
//! `lender_unreachable` for the whole call, on every read. It names the
//! lake and the type and never wraps the lender's own situation, which
//! stays with the host that opened it. Every answer carries the lender's
//! position, at `as_of` where one is given and never past the lender's
//! head; `resolve`'s has no cursor, as its keys are bounded by the
//! lender's `max_limit` and a set past it is refused `too_large`, never
//! cut. The caller's credential is judged first, so that a caller who
//! holds nothing in the lender learns nothing of its limits.

use lakelands_api::catalog::{LakeStore, Resolved};
use lakelands_api::error::{Case, Detail, Said, Situation};
use lakelands_api::expr::{CmpOp, Condition, Expr, Literal};
use lakelands_api::id::{Cursor, Position, RecordKey};
use lakelands_api::key::{key_component, key_components};
use lakelands_api::ontology::StorageKind;
use lakelands_api::query::{Hits, Search};
use lakelands_api::read::{Find, Found, Get, ReadAt, Reply};
use lakelands_api::seam::{Credential, PrincipalResolver};
use lakelands_api::write::{BorrowDecl, BorrowedKeyField};
use lakelands_api::{Error, Missing, Principal, Record, Refusal, Result, Value, WriteContext};

use crate::engines::view_at;
use crate::value::is_decimal;

/// A borrowed type's lender, as one caller reads it.
#[derive(Clone, Copy)]
pub struct Lender<'a> {
    /// The lender's store, as the host holds it or opened it read-only by
    /// its `Location`; `None` where the host could not open it, which
    /// answers `lender_unreachable` and leaves the open's own error to the
    /// host.
    pub store: Option<&'a dyn LakeStore>,
    /// Resolves the caller's credential in the lender.
    pub principals: &'a dyn PrincipalResolver,
    /// The caller's credential.
    pub credential: &'a Credential,
    /// The borrowing lake's declaration of the type.
    pub borrow: &'a BorrowDecl,
}

impl<'a> Lender<'a> {
    /// `get` of the borrowed type, asked of the lender.
    pub async fn get(&self, get: Get) -> Result<Reply<Record>> {
        let (store, who, _) = self.enter(get.at.as_of).await?;
        let catalog = store.catalog(WriteContext::default());
        let answer = catalog.get(&who, &self.borrow.name, get).await;
        answer.map_err(|e| self.lent(e))
    }

    /// `find` of the borrowed type, asked of the lender.
    pub async fn find(&self, find: Find) -> Result<Reply<Found>> {
        let (store, who, _) = self.enter(find.at.as_of).await?;
        let catalog = store.catalog(WriteContext::default());
        let answer = catalog.find(&who, &self.borrow.name, find).await;
        answer.map_err(|e| self.lent(e))
    }

    /// `search` of the borrowed type, asked of the lender: the type
    /// searched is the borrowed one, whatever `search` names.
    pub async fn search(&self, search: Search) -> Result<Reply<Hits>> {
        let (store, who, _) = self.enter(search.at.as_of).await?;
        let search = Search {
            ty: self.borrow.name.clone(),
            ..search
        };
        let answer = store
            .catalog(WriteContext::default())
            .search(&who, search)
            .await;
        answer.map_err(|e| self.lent(e))
    }

    /// The records of the borrowed type at `keys`, read from the lender
    /// at `as_of`, or at its head.
    pub async fn resolve(
        &self,
        keys: &[RecordKey],
        as_of: Option<Position>,
    ) -> Result<Reply<Vec<Resolved>>> {
        let (lender, who, at) = match self.enter(as_of).await {
            Ok(entered) => entered,
            Err(e) if not_shown(&e) => return self.not_shown_all(self.store()?, keys, as_of).await,
            Err(e) => return Err(e),
        };
        let max = lender.limits().max_limit;
        if keys.len() > max as usize {
            return Err(Error::refused(None, Refusal::TooLarge { max }));
        }
        let asked: Vec<Option<Vec<String>>> = keys.iter().map(|k| self.components(k)).collect();
        let mut wanted: Vec<&Vec<String>> = asked.iter().flatten().collect();
        wanted.sort();
        wanted.dedup();
        if wanted.is_empty() {
            return Ok(self.answer(keys, &asked, Vec::new(), at));
        }
        let mut find = self.find_keys(&wanted, as_of);
        let mut found: Vec<(Vec<String>, Box<Record>)> = Vec::with_capacity(wanted.len());
        let mut position = None;
        loop {
            let (at, rows, next) = match self.read(lender, &who, find.clone()).await {
                Ok(page) => page,
                Err(e) if not_shown(&e) => return self.not_shown_all(lender, keys, as_of).await,
                Err(e) => return Err(self.lent(e)),
            };
            position.get_or_insert(at);
            // A row not asked is a key asked spelled otherwise: the same
            // number, which the filter matches, under another key.
            for row in rows {
                let at = key_components(&row.key);
                if wanted.binary_search(&&at).is_ok() {
                    found.push((at, Box::new(row)));
                }
            }
            match next {
                Some(cursor) if found.len() < wanted.len() => find.cursor = Some(cursor),
                _ => break,
            }
        }
        let position = position.unwrap_or_default();
        Ok(self.answer(keys, &asked, found, position))
    }

    fn store(&self) -> Result<&'a dyn LakeStore> {
        self.store.ok_or_else(|| self.unreachable())
    }

    async fn who(&self, lender: &dyn LakeStore) -> Result<Principal> {
        let who = self
            .principals
            .resolve(lender.lake(), self.credential)
            .await;
        who.map_err(|e| self.lent(e))
    }

    /// The lender, the caller there and the lender's position at `as_of`,
    /// once the lender is found to show the caller the type and to key it
    /// as the borrow states: the one check of a re-key, which every read
    /// passes before it is asked.
    async fn enter(
        &self,
        as_of: Option<Position>,
    ) -> Result<(&'a dyn LakeStore, Principal, Position)> {
        let lender = self.store()?;
        let who = self.who(lender).await?;
        let at = self.keyed(lender, &who, as_of).await?;
        Ok((lender, who, at))
    }

    /// Whether the lender keys the borrowed type as the borrow states, as
    /// `who` reads it at `as_of`: a `find` of one record that holds every
    /// key field, answered at the position it reads at. The lender refuses
    /// the filter as naming a field it does not have when a key field is
    /// gone; the record, where there is one, says whether the fields are
    /// still the key. A caller the lender does not show the type is
    /// refused as the lender refuses it, before any field is judged.
    async fn keyed(
        &self,
        lender: &dyn LakeStore,
        who: &Principal,
        as_of: Option<Position>,
    ) -> Result<Position> {
        let find = Find {
            filter: Some(held(&self.borrow.key)),
            limit: Some(1),
            at: ReadAt {
                as_of,
                ..ReadAt::default()
            },
            ..Find::default()
        };
        match self.read(lender, who, find).await {
            Ok((at, rows, _)) if rows.iter().all(|r| self.keyed_as_declared(r)) => Ok(at),
            Ok(_) => Err(self.rekeyed()),
            Err(Error::Refused {
                reason: Refusal::Invalid(said),
                ..
            }) if self.names_a_key_field(&said) => Err(self.rekeyed()),
            Err(e) => Err(self.lent(e)),
        }
    }

    /// The lender's `find` over the keys that fit the borrowed key's
    /// shape, at least one: a page as many as the keys, which a page
    /// holds whole unless the lender holds a decimal key spelled
    /// otherwise beside one asked.
    fn find_keys(&self, wanted: &[&Vec<String>], as_of: Option<Position>) -> Find {
        Find {
            filter: Some(filter(&self.borrow.key, wanted)),
            limit: Some(wanted.len() as u32),
            at: ReadAt {
                as_of,
                ..ReadAt::default()
            },
            ..Find::default()
        }
    }

    /// One page of the lender's `find`: its position, its rows and the
    /// cursor on. A `find` of keys asks for no grouping, so an answer of
    /// groups is the lender's fault, never no rows.
    async fn read(
        &self,
        lender: &dyn LakeStore,
        who: &Principal,
        find: Find,
    ) -> Result<(Position, Vec<Record>, Option<Cursor>)> {
        let catalog = lender.catalog(WriteContext::default());
        let Reply { position, data } = catalog.find(who, &self.borrow.name, find).await?;
        match data {
            Found::Records {
                rows, next_cursor, ..
            } => Ok((position, rows, next_cursor)),
            Found::Groups { .. } => {
                let detail = Detail::scrubbed("the lender answered a find of keys with groups");
                Err(Error::unavailable(Situation::Stopped { detail }))
            }
        }
    }

    /// One entry per key asked, in the order asked.
    fn answer(
        &self,
        keys: &[RecordKey],
        asked: &[Option<Vec<String>>],
        found: Vec<(Vec<String>, Box<Record>)>,
        position: Position,
    ) -> Reply<Vec<Resolved>> {
        let entry = |(key, at): (&RecordKey, &Option<Vec<String>>)| {
            let row = at
                .as_ref()
                .and_then(|at| found.iter().find(|(k, _)| k == at));
            match row {
                Some((_, row)) => Resolved::Record(row.clone()),
                None => Resolved::Unresolved(Said::from(Case::BorrowedGone {
                    lake: Box::new(self.borrow.lender.clone()),
                    ty: self.borrow.name.clone(),
                    key: key.clone(),
                })),
            }
        };
        let data = keys.iter().zip(asked).map(entry).collect();
        Reply { position, data }
    }

    /// A key's components as the lender writes them, or `None` where the
    /// key cannot be one of the borrowed type's: another count of
    /// components, or a component its field's kind cannot hold. A number
    /// is written in its canonical form, as a key is; a decimal as it was
    /// written, as the lender keys it.
    fn components(&self, key: &RecordKey) -> Option<Vec<String>> {
        components(self.borrow, key)
    }

    /// Whether the lender's refusal says a declared key field is not
    /// there: the one refusal that is the borrowing lake's to explain.
    fn names_a_key_field(&self, said: &Said) -> bool {
        matches!(&said.case, Case::UnknownField { field, .. }
            if self.borrow.key.iter().any(|k| k.name == *field))
    }

    /// Whether every key field the record shows holds a value of its
    /// declared kind, and the record's key is the one those fields make,
    /// or that key and an occurrence. A field the caller may not read is
    /// not judged, nor the key where one of them is not shown.
    fn keyed_as_declared(&self, row: &Record) -> bool {
        let fits = |f: &BorrowedKeyField| row.fields.get(&f.name).is_none_or(|v| holds(f.kind, v));
        let made: Option<Vec<String>> = (self.borrow.key.iter())
            .map(|f| row.fields.get(&f.name).and_then(key_component))
            .collect();
        let agrees = made.is_none_or(|made| {
            let (key, made) = (row.key.as_str(), made.join(":"));
            key == made || key.strip_prefix(&made).is_some_and(|o| o.starts_with(":#"))
        });
        self.borrow.key.iter().all(fits) && agrees
    }

    /// Every key's entry `borrowed_not_shown`.
    async fn not_shown_all(
        &self,
        lender: &dyn LakeStore,
        keys: &[RecordKey],
        as_of: Option<Position>,
    ) -> Result<Reply<Vec<Resolved>>> {
        let position = self.position(lender, as_of).await?;
        let lake = Box::new(self.borrow.lender.clone());
        let entry =
            |_| Resolved::Unresolved(Said::from(Case::BorrowedNotShown { lake: lake.clone() }));
        Ok(Reply {
            position,
            data: keys.iter().map(entry).collect(),
        })
    }

    /// The lender's position for an answer it was not asked for: `as_of`,
    /// refused `out_of_range` past the lender's head, or the head.
    async fn position(&self, lender: &dyn LakeStore, as_of: Option<Position>) -> Result<Position> {
        let head = lender.head().await.map_err(|e| self.lent(e))?;
        Ok(view_at(as_of, Some(head))?.unwrap_or(head))
    }

    /// The lender's error as the borrowing lake answers it: a lender that
    /// cannot answer now is `lender_unreachable`; every other is the
    /// lender's own.
    fn lent(&self, e: Error) -> Error {
        match e {
            Error::Unavailable { .. } => self.unreachable(),
            e => e,
        }
    }

    fn unreachable(&self) -> Error {
        let (lake, ty) = (self.borrow.lender.to_string(), self.borrow.name.clone());
        Error::unavailable(Situation::LenderUnreachable { lake, ty })
    }

    fn rekeyed(&self) -> Error {
        let (lake, ty) = (
            Box::new(self.borrow.lender.clone()),
            self.borrow.name.clone(),
        );
        Error::invalid(Case::BorrowedRekeyed { lake, ty })
    }
}

/// Every key field holds a value: the filter of the lender's `find` that
/// asks whether it keys the type as the borrow states.
fn held(key: &[BorrowedKeyField]) -> Condition {
    let held = |f: &BorrowedKeyField| Expr::Not {
        arg: Box::new(Expr::IsNull {
            arg: Box::new(Expr::Path {
                path: vec![f.name.clone()],
            }),
        }),
    };
    match key {
        [only] => held(only).into(),
        key => Expr::And {
            args: key.iter().map(held).collect(),
        }
        .into(),
    }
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
    // A decimal is matched by its number, which its canonical form says
    // as a JSON number does: the page may hold the same number spelled
    // otherwise, which `resolve` passes over.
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
        StorageKind::Number => Literal::Number(component.to_owned()),
        StorageKind::Decimal => Literal::Number(canonical(component)),
        StorageKind::Boolean => Literal::Bool(component == "true"),
        _ => Literal::Text(component.to_owned()),
    }
}

/// A key's components as the lender writes them, or `None` where the key
/// cannot be one of the borrowed type's: another count of components, or
/// a component its field's kind cannot hold. A number is written in its
/// canonical form, as a key is; a decimal as it was written, since the
/// lender holds a decimal as its text and keys it by that text.
fn components(borrow: &BorrowDecl, key: &RecordKey) -> Option<Vec<String>> {
    let parts = key_components(key);
    if parts.len() != borrow.key.len() {
        return None;
    }
    let fit = |(f, c): (&BorrowedKeyField, String)| match f.kind {
        StorageKind::Number => {
            let n = c.parse::<serde_json::Number>().ok()?;
            key_component(&Value::Number(n))
        }
        StorageKind::Decimal => is_decimal(&c).then_some(c),
        StorageKind::Boolean => (c == "true" || c == "false").then_some(c),
        _ => (!c.is_empty()).then_some(c),
    };
    borrow.key.iter().zip(parts).map(fit).collect()
}

/// Whether a key field's value is one a field of `kind` holds, as far as
/// its JSON shape tells: a text, a date and a decimal read alike, since
/// the store holds a decimal as its text and refuses it as a number.
fn holds(kind: StorageKind, value: &Value) -> bool {
    match kind {
        StorageKind::Number => value.is_number(),
        StorageKind::Boolean => value.is_boolean(),
        StorageKind::Text
        | StorageKind::Decimal
        | StorageKind::Date
        | StorageKind::DateTime
        | StorageKind::Reference => value.is_string(),
        _ => true,
    }
}

/// A decimal's canonical form, as a JSON number says it: no leading zero
/// before the point, no trailing zero after it, no point without a
/// fraction, and no sign on zero. `12450.00` and `12450` are both
/// `12450`.
fn canonical(decimal: &str) -> String {
    let (minus, unsigned) = match decimal.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, decimal),
    };
    let (int, frac) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let int = match int.trim_start_matches('0') {
        "" => "0",
        int => int,
    };
    let frac = frac.trim_end_matches('0');
    let sign = if minus && (int != "0" || !frac.is_empty()) {
        "-"
    } else {
        ""
    };
    let point = if frac.is_empty() { "" } else { "." };
    format!("{sign}{int}{point}{frac}")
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

#[cfg(test)]
mod tests;
