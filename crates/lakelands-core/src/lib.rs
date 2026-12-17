//! The deterministic heart of a lake.
//!
//! The ontology that governs a lake, the one expression grammar it is
//! written in, the canonical bytes every hash is taken over, and the rules
//! that turn declarations and writes into state. Everything here must
//! reproduce byte-identically from the log; whatever needs the outside
//! world lives behind a seam declared in `lakelands-api`
//! (`docs/decisions/002-determinism-is-the-boundary.md`).
//!
//! A host builds on `value::check`, `derive::reads`, `expr::{check, parse,
//! Place}`, `log::record_key` and `names::is_identifier`, and on nothing
//! else here. Every other public item is `#[doc(hidden)]`: the workspace's
//! other crates and the conformance suite (`lakelands-conformance`)
//! share it, and a release changes it without notice.

#![forbid(unsafe_code)]

#[doc(hidden)]
pub use lakelands_api::canonical;

pub mod borrow;
#[doc(hidden)]
pub mod bundle;
pub mod derive;
#[doc(hidden)]
pub mod describe;
#[doc(hidden)]
pub mod engines;
#[doc(hidden)]
pub mod export;
pub mod expr;
#[doc(hidden)]
pub mod feed;
#[doc(hidden)]
pub mod graph;
#[doc(hidden)]
pub mod links;
pub mod log;
pub mod names;
pub(crate) mod rights;
#[doc(hidden)]
pub mod shape;
#[doc(hidden)]
pub mod sight;
mod stem;
#[cfg(test)]
mod tests;
pub mod unique;
#[doc(hidden)]
pub mod valid_time;
pub mod value;

/// The rules of [`rights`] that judge no principal, which a door applies
/// beside its sight ([`sight::Sight`]): a system type's name, a view where a
/// record is written, a source's write over another hand's. Every other
/// rule is asked of a sight.
#[doc(hidden)]
pub use rights::{check_admitted, is_system, not_a_view};
