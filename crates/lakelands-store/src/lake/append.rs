//! The write path: drafts sealed into the hash chain, appended durably and
//! folded, and the events they become landed.

use super::*;

/// Drafts sealed: the lease they go under, the events, and the events as
/// the engine stores them.
pub(crate) type Stamped = (Lease, Vec<Event>, Vec<CanonicalEvent>);

impl Lake {
    /// Seal drafts after the tip, append them durably, fold them. Answers
    /// the sealed events.
    pub fn append(&self, w: &mut Writer, drafts: Vec<Draft>) -> Result<Vec<Event>> {
        self.append_after(w, drafts, Reads::default())
    }

    /// [`Self::append`], for drafts decided over the records in `reads`:
    /// the fold takes each from there instead of reading it again, while
    /// its view is at the position they were read at.
    pub(crate) fn append_after(
        &self,
        w: &mut Writer,
        drafts: Vec<Draft>,
        reads: Reads,
    ) -> Result<Vec<Event>> {
        let drafts = self.closing(w, drafts)?;
        let stamped = self.stamp(w, drafts)?;
        self.append_stamped(w, stamped, reads)
    }

    /// Append events [`Self::stamp`] sealed durably, fold them, and answer
    /// them.
    pub(crate) fn append_stamped(
        &self,
        w: &mut Writer,
        (lease, events, stored): Stamped,
        reads: Reads,
    ) -> Result<Vec<Event>> {
        self.durable(w, &lease, &stored)?;
        // An erase of a quarantined row, the act's or a close's, destroys
        // its delivery's apart keys once it is durable (115). The append
        // lands first: a destruction that fails leaves the writer at the log.
        let at = events.last().map(|e| e.position);
        let doomed: Vec<_> = events
            .iter()
            .filter_map(|e| match &e.body {
                EventBody::ValuesErased {
                    selection: lakelands_api::write::Selection::Quarantined(id),
                    apart,
                    ..
                } => Some(apart.iter().map(|k| (id.source.clone(), k.clone()))),
                _ => None,
            })
            .flatten()
            .collect();
        // Beside a write, the act is the store's own: its caller is told
        // that the write is in the log, not that an act is to be repeated.
        let act = events.iter().all(|e| {
            use EventBody::{QuarantineClosed, ValuesErased};
            matches!(e.body, ValuesErased { .. } | QuarantineClosed { .. })
        });
        let landed = self.landed(w, events, reads);
        if let (false, Some(at)) = (doomed.is_empty(), at) {
            self.destroy_apart_of(&doomed, at).map_err(|e| match e {
                Error::Unavailable { situation } => Error::unavailable(match *situation {
                    Situation::ActUnfinished { at, cause } => {
                        // A fold that failed too is the cause told.
                        let cause = landed.as_ref().err().cloned().map_or(cause, Box::new);
                        match act {
                            true => Situation::ActUnfinished { at, cause },
                            false => Situation::KeyKept { at, cause },
                        }
                    }
                    other => other,
                }),
                e => e,
            })?;
        }
        landed
    }

    /// Destroy `apart`, the keys apart of an act in the log through `at`: a
    /// failure leaves the act unfinished.
    pub(crate) fn destroy_apart_of(
        &self,
        apart: &[(SourceId, lakelands_api::id::KeyId)],
        at: Position,
    ) -> Result<()> {
        for (source, k) in apart {
            if let Err(cause) = self.keys.destroy_apart(source, std::slice::from_ref(k)) {
                let cause = Box::new(cause);
                return Err(Error::unavailable(Situation::ActUnfinished { at, cause }));
            }
        }
        Ok(())
    }

    /// The engine's append of `stored` under `lease`, timed, a refusal
    /// counted; one that says the lease is gone marks the writer lost.
    /// Every append of the writer goes through it.
    pub(crate) fn durable(
        &self,
        w: &mut Writer,
        lease: &Lease,
        stored: &[CanonicalEvent],
    ) -> Result<()> {
        let began = self.timer();
        if let Err(e) = self.engine.append(lease, stored) {
            self.count(Count::AppendFailures, 1);
            self.lose(w, &e);
            return Err(e);
        }
        self.since(Spread::Append, began);
        Ok(())
    }

    /// The events `drafts` become after the tip, or after what a batch
    /// staged past it, as the log writes them and as the engine stores
    /// them, under the writer's lease: refused where an append of them
    /// would be. Nothing is changed.
    ///
    /// The seal judges every event as the log's own reading will
    /// (`docs/log-format.md` §1.2, §1.3): one that holds a number written
    /// as an integer beyond ±(2^53 − 1), or a `known_at` or `seen_at` out
    /// of the years 0000 to 9999, refuses the whole append, whatever door
    /// its value came through. Every door refuses such a value itself and
    /// names where it stands; a refusal from here names no place, and is a
    /// defect of the door that let the value pass.
    pub(crate) fn stamp(&self, w: &Writer, drafts: Vec<Draft>) -> Result<Stamped> {
        let Some(lease) = w.lease.clone() else {
            return Err(no_lease());
        };
        // Nothing is appended while the projection is behind the log, and
        // nothing is folded this late: the drafts were decided already.
        if w.behind {
            return Err(Error::unavailable(Situation::DecidedBehind));
        }
        // A host's cause names an event the log holds: at or below the
        // head (021). What it names is the host's business.
        let head = w.tip.as_ref().map(|(p, _)| *p);
        if let Some(cause) = drafts
            .iter()
            .filter_map(|d| d.context.cause)
            .find(|c| Some(*c) > head)
        {
            let case = lakelands_api::error::Case::CausePastHead { cause, head };
            return Err(Error::invalid(case));
        }
        // A reaction that names a trigger's firing as its cause is bound by
        // that trigger's own ceiling too, as the head declares it (021).
        // It is read here, under the writer, so the firing the cause names
        // is the one this append follows, never one appended meanwhile.
        if let Some(d) = drafts.iter().find(|d| d.context.cause.is_some()) {
            self.check_trigger_ceiling(w, &d.context)?;
        }
        let mut events = Vec::with_capacity(drafts.len());
        let mut stored: Vec<CanonicalEvent> = Vec::with_capacity(drafts.len());
        let mut values: Vec<Option<serde_json::Value>> = Vec::with_capacity(drafts.len());
        let after = w.staged.as_ref().or(w.tip.as_ref());
        let mut prev_pos = after.map(|(p, _)| *p);
        let mut prev_hash = after.map_or_else(Digest::zero, |(_, h)| h.clone());
        let mut ciphers = crate::sealing::Ciphers::default();
        for d in drafts {
            let position = prev_pos.map_or(Position::GENESIS, Position::next);
            // Position 0 is written before any lease exists in the lake.
            let fence = if position == Position::GENESIS {
                0
            } else {
                lease.fence
            };
            let mut d = d;
            if let Some(sealed) = d.sealed.as_mut()
                && let Some(source) = sealed.source.clone().or_else(|| d.source.clone())
            {
                let cipher = ciphers.sealed(&self.keys, &source, sealed)?;
                crate::sealing::seal(&mut d.body, sealed, &source, cipher);
            }
            // A quarantined record's box is its payload's, as its `seen_at`
            // is (085).
            if let EventBody::RecordQuarantined { sealed, .. } = &mut d.body {
                *sealed = d.sealed.take();
            }
            let (event, canon, fault, value) =
                log::seal_judged(&self.id, position, &prev_hash, fence, d);
            if let Some(case) = fault {
                return Err(Error::invalid(case));
            }
            prev_pos = Some(position);
            prev_hash = event.hash.clone();
            events.push(event);
            stored.push(canon);
            values.push(value);
        }
        // Each event's value, built to seal it, is framed as it stands,
        // unless one must be read back from its bytes.
        match values
            .into_iter()
            .collect::<Option<Vec<serde_json::Value>>>()
        {
            Some(values) => lakelands_core::log::frame_values(&mut stored, &values),
            None => lakelands_core::log::frame_append(&mut stored),
        }
        Ok((lease, events, stored))
    }

    /// What follows once the engine holds `events`: the writer stands on
    /// them, and they are folded and published.
    pub(super) fn landed(
        &self,
        w: &mut Writer,
        events: Vec<Event>,
        reads: Reads,
    ) -> Result<Vec<Event>> {
        if let Some(last) = events.last() {
            w.tip = Some((last.position, last.hash.clone()));
            w.last_known_at = w.last_known_at.max(last.known_at);
        }
        // The events are durable whatever the fold answers: its failure is
        // told as that, so that it is not read as a write that did not land.
        let began = self.timer();
        self.fold_all(w, &events, reads, false).map_err(|e| {
            let at = events.first().map_or(0, |e| e.position.0);
            let (from, cause) = (Position(at), Box::new(e));
            Error::unavailable(Situation::NotFolded { from, cause })
        })?;
        self.since(Spread::Fold, began);
        self.count(Count::Appends, 1);
        self.count(Count::Events, events.len() as u64);
        // A shape holds over what is committed now unless an event ends a
        // range; it is carried only from where it stands, so a fold that
        // began after its range's end (another handle wrote, or a fold failed
        // and was caught up) leaves it to its own range. Where the last
        // event that ends a range stands is carried with it, the same way.
        // An append whose only such events declare leaves what makes the
        // shape after it, the shape before and its declarations, for the
        // first read of its position to build (lakelands#1056).
        let declares = |e: &&Event| matches!(e.body, EventBody::Declared { .. });
        if let (Some(first), Some(last)) = (events.first(), events.last()) {
            let (first, mut held) = (first.position.0, lakelands_api::error::lock(&self.shapes));
            let mut ending = events.iter().filter(|e| ends_a_range(&e.body)).peekable();
            let ended = ending.clone().last().map(|e| e.position.0);
            held.appended(first, last.position.0, ended);
            if ending.peek().is_none() {
                for (range, _) in held.held.iter_mut().filter(|(r, _)| r.end() + 1 == first) {
                    *range = *range.start()..=last.position.0;
                }
            } else if ending.all(|e| declares(&e)) {
                let before = held.held.iter().find(|(r, _)| r.end() + 1 == first);
                let links = |before: &HeldShape| match before {
                    HeldShape::Built(_) => 1,
                    HeldShape::Left(left) => left.links + 1,
                };
                let before = before.filter(|(_, b)| links(b) <= LEFT_LINKS);
                if let Some((_, before)) = before {
                    let declared = (events.iter())
                        .filter_map(|e| match &e.body {
                            EventBody::Declared {
                                declaration,
                                schema_hash,
                                version,
                                ..
                            } => Some(lakelands_api::engine::Declared {
                                declaration: declaration.clone(),
                                version: *version,
                                schema_hash: schema_hash.clone(),
                                since: e.position,
                            }),
                            _ => None,
                        })
                        .collect();
                    let left = Left {
                        before: Some(before.clone()),
                        declared,
                        links: links(before),
                    };
                    held.keep(last.position.0, None, HeldShape::Left(Arc::new(left)));
                }
            }
        }
        // Published only once the fold has committed: a position `head()`
        // answers is one a read can be answered at, on every engine.
        self.publish(w);
        // Only a guard asks for a pair, so a lake with none is not looked at.
        let guards = w.ontology.triggers.values().any(|t| t.decl.when.is_some());
        if guards && events.iter().any(|e| declares(&e)) {
            self.declared.store(true, Ordering::Release);
        }
        Ok(events)
    }
}
