//! A pool of reader connections, so the reads of one lake run side by
//! side, each in a read transaction on a connection of its own. One is
//! opened only when every open one is taken, up to the pool's size. For
//! an engine whose reads run on this machine's cores, one per core
//! ([`per_core`]), since past that they wait on the cores instead, and at
//! most [`MOST`]: past 16, measured on 16 cores, they answered no more
//! reads a second. An engine whose reads run on a server sizes its pool
//! by the connections the server has to give.
//!
//! A connection given back is idle from then; [`Pool::trim`] closes those
//! idle longer than an age, so a host that keeps many lakes open gives
//! back the memory of the ones it no longer reads.

use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use lakelands_api::error::{Detail, Error, Result, Situation};

use lakelands_api::error::lock;

/// The most connections a pool opens, however many cores.
pub const MOST: usize = 16;

/// The size of a pool whose reads run on this machine's cores.
pub fn per_core() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(MOST))
}

/// Connections of one kind `C`, at most its size open.
pub struct Pool<C> {
    slots: Mutex<Slots<C>>,
    given: Condvar,
    size: usize,
    clock: Box<dyn Fn() -> Instant + Send + Sync>,
}

struct Slots<C> {
    /// Each with the time it was given back, the longest idle first.
    idle: Vec<(C, Instant)>,
    taken: usize,
    /// Set by [`Pool::shut`] until [`Pool::open`].
    shut: bool,
}

/// A connection taken from a pool, given back when dropped.
pub struct Taken<'p, C> {
    pool: &'p Pool<C>,
    conn: Option<C>,
}

/// A connection checked out of a pool by [`Pool::hold`], given back when
/// dropped; unlike [`Taken`] it borrows nothing.
pub struct Held<C> {
    pool: Arc<Pool<C>>,
    conn: Option<C>,
}

impl<C> Pool<C> {
    /// A pool of at most `size` connections, the `idle` ones open in it.
    pub fn new(idle: Vec<C>, size: usize) -> Pool<C> {
        let (taken, shut, now) = (0, false, Instant::now());
        let idle = idle.into_iter().map(|c| (c, now)).collect();
        Pool {
            slots: Mutex::new(Slots { idle, taken, shut }),
            given: Condvar::new(),
            size,
            clock: Box::new(Instant::now),
        }
    }

    /// The pool, telling the time a connection is given back and a trim
    /// runs by `clock` rather than the machine's.
    pub fn clocked(mut self, clock: impl Fn() -> Instant + Send + Sync + 'static) -> Pool<C> {
        self.clock = Box::new(clock);
        self
    }

    /// Close the connections idle longer than `older_than`, the longest
    /// idle first, while more than `keep` are open; a connection taken is
    /// never closed. The answer is how many it closed.
    pub fn trim(&self, older_than: Duration, keep: usize) -> usize {
        let now = (self.clock)();
        let mut slots = lock(&self.slots);
        let past = slots
            .idle
            .iter()
            .take_while(|(_, since)| now.saturating_duration_since(*since) > older_than)
            .count();
        let open = slots.idle.len() + slots.taken;
        let closing: Vec<_> = slots
            .idle
            .drain(..past.min(open.saturating_sub(keep)))
            .collect();
        drop(slots);
        closing.len()
    }

    /// An idle connection, else one `open` opens while fewer than the
    /// size are open, else the first one given back.
    pub fn take(&self, open: impl FnOnce() -> Result<C>) -> Result<Taken<'_, C>> {
        let full = |s: &mut Slots<C>| s.shut || (s.idle.is_empty() && s.taken >= self.size);
        let waited = self.given.wait_while(lock(&self.slots), full);
        let mut slots = waited.unwrap_or_else(PoisonError::into_inner);
        slots.taken += 1;
        let (pool, conn) = (self, slots.idle.pop().map(|(c, _)| c));
        let mut taken = Taken { pool, conn };
        drop(slots);
        if taken.conn.is_none() {
            taken.conn = Some(open()?);
        }
        Ok(taken)
    }

    /// As [`Self::take`], the connection owned: it keeps the pool alive.
    /// A pool seen shut is not waited on; it answers `Unavailable`. The
    /// check and the take are two steps, and `take` itself handles a pool
    /// shut in between.
    pub fn hold(self: &Arc<Self>, open: impl FnOnce() -> Result<C>) -> Result<Held<C>> {
        if lock(&self.slots).shut {
            return Err(Error::unavailable(Situation::Stopped {
                detail: Detail::scrubbed("the pool is shut"),
            }));
        }
        let mut taken = self.take(open)?;
        let (pool, conn) = (self.clone(), taken.conn.take());
        // The place stays taken, now by the `Held`.
        std::mem::forget(taken);
        Ok(Held { pool, conn })
    }

    /// The connections open, idle and taken together.
    pub fn count(&self) -> usize {
        let slots = lock(&self.slots);
        slots.idle.len() + slots.taken
    }

    /// Run `f` on each idle connection, under the pool's lock.
    pub fn each_idle(&self, mut f: impl FnMut(&C)) {
        lock(&self.slots).idle.iter().for_each(|(c, _)| f(c));
    }

    /// Close every connection, once those taken are given back; a read
    /// waits until [`Self::open`].
    pub fn shut(&self) {
        let mut slots = lock(&self.slots);
        (slots.shut, slots.idle) = (true, Vec::new());
        drop(self.given.wait_while(slots, |s| s.taken > 0));
    }

    /// Let reads take connections again after [`Self::shut`].
    pub fn open(&self) {
        lock(&self.slots).shut = false;
        self.given.notify_all();
    }
}

impl<C> Pool<C> {
    /// A connection given back while its read panics is closed: it may be
    /// inside that read's transaction.
    fn give_back(&self, conn: &mut Option<C>) {
        let mut slots = lock(&self.slots);
        slots.taken -= 1;
        if slots.shut {
            // Closed before `shut` returns.
            drop(conn.take());
            return self.given.notify_all();
        } else if !std::thread::panicking() {
            let since = (self.clock)();
            slots.idle.extend(conn.take().map(|c| (c, since)));
        }
        self.given.notify_one();
    }
}

impl<C> Drop for Taken<'_, C> {
    fn drop(&mut self) {
        self.pool.give_back(&mut self.conn);
    }
}

impl<C> Drop for Held<C> {
    fn drop(&mut self) {
        self.pool.give_back(&mut self.conn);
    }
}

impl<C> Deref for Held<C> {
    type Target = C;

    fn deref(&self) -> &C {
        self.conn.as_ref().expect("a connection until given back")
    }
}

impl<C> Deref for Taken<'_, C> {
    type Target = C;

    fn deref(&self) -> &C {
        self.conn.as_ref().expect("a connection until given back")
    }
}

impl<C> DerefMut for Taken<'_, C> {
    fn deref_mut(&mut self) -> &mut C {
        self.conn.as_mut().expect("a connection until given back")
    }
}

#[cfg(test)]
mod tests;
