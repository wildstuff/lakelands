//! Temporary phase timings for measure/apply-sqlite (never merged).
#![allow(missing_docs)]
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

pub const NAMES: &[&str] = &[
    "made.total", "made.writer", "made.check_context", "plan.redeclared", "plan.check_set",
    "plan.verbs_read", "plan.in_force", "plan.bundle_drafts", "plan.plan_of", "app.closing",
    "app.stamp", "app.durable", "app.fold", "app.commit", "app.landed_rest", "made.with_declared",
    "open.opener", "open.ends", "open.lease", "open.assemble", "open.turn", "open.catch_up",
    "open.prove", "open.leased", "open.total", "door.write", "door.handed", "plan.declaring",
];
pub const MADE: usize = 0; pub const WRITER: usize = 1; pub const CTX: usize = 2;
pub const REDECL: usize = 3; pub const CHECKSET: usize = 4; pub const VERBS: usize = 5;
pub const INFORCE: usize = 6; pub const BUNDLE: usize = 7; pub const PLANOF: usize = 8;
pub const CLOSING: usize = 9; pub const STAMP: usize = 10; pub const DURABLE: usize = 11;
pub const FOLD: usize = 12; pub const COMMIT: usize = 13; pub const LANDED: usize = 14;
pub const WITHDECL: usize = 15; pub const O_OPENER: usize = 16; pub const O_ENDS: usize = 17;
pub const O_LEASE: usize = 18; pub const O_ASSEMBLE: usize = 19; pub const O_TURN: usize = 20;
pub const O_CATCHUP: usize = 21; pub const O_PROVE: usize = 22; pub const O_LEASED: usize = 23;
pub const O_TOTAL: usize = 24; pub const D_WRITE: usize = 25; pub const D_HANDED: usize = 26;
pub const DECLARING: usize = 27;

static NS: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];

pub fn add(i: usize, began: Instant) {
    NS[i].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
}

pub fn take() -> Vec<(&'static str, u64)> {
    NAMES.iter().enumerate().map(|(i, n)| (*n, NS[i].swap(0, Relaxed))).collect()
}
