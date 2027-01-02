//! The ingest windows a lake holds for its callers: records staged across
//! `ingest` calls in this process's memory, judged as one window and
//! appended once at the call that commits it (135). No read sees a staged
//! record, staging takes no writer, and a window ends with the lease, the
//! process, a refusal of a call naming it (its caller's grant, and its
//! right to write a staged record's type, among them), or a time without
//! a call.
//! A window costs the lake's bound a unit a record staged and never less
//! than one, so windows left empty fill it too.

use lakelands_api::PrincipalKind;
use lakelands_api::write::{IngestWindow, WindowEnd, WindowId};

use super::*;

/// A window's name: the principal that opened it, and its id.
type Key = (PrincipalKind, String, WindowId);

/// A lake's held windows, and the units they cost against its bound.
#[derive(Default)]
pub(crate) struct Held {
    windows: BTreeMap<Key, Staged>,
    units: usize,
    opened: u64,
}

struct Staged {
    /// Which opening of its name this is: a call still reading when its
    /// window ends stages nothing in the next one.
    opening: u64,
    source: SourceId,
    opts: IngestOpts,
    called: Timestamp,
    records: Vec<SourceRecord>,
}

impl Held {
    /// Drop every window.
    pub(crate) fn drop_all(&mut self) {
        self.windows.clear();
        self.units = 0;
    }

    /// Drop the windows no call has named for `secs`.
    fn sweep(&mut self, now: Timestamp, secs: u32) {
        let idle = i64::from(secs) * 1_000_000;
        self.windows.retain(|_, w| now.0 - w.called.0 <= idle);
        self.units = self.windows.values().map(|w| w.records.len().max(1)).sum();
    }

    /// The window of `key`, held no more; only `opening`, where one is
    /// named.
    fn end(&mut self, key: &Key, opening: Option<u64>) -> Option<Staged> {
        let w = self.windows.get(key)?;
        if opening.is_some_and(|o| o != w.opening) {
            return None;
        }
        self.units -= w.records.len().max(1);
        self.windows.remove(key)
    }

    /// Stage `r` in the window of `key`, at most `max` in all of them.
    fn stage(&mut self, (key, opening): &(Key, u64), r: SourceRecord, max: u32) -> Result<()> {
        let w = self.windows.get_mut(key).filter(|w| w.opening == *opening);
        let w = w.ok_or_else(unknown)?;
        let more = usize::from(!w.records.is_empty());
        if self.units + more > max as usize {
            return Err(Error::invalid(Case::IngestWindowOver { max }));
        }
        w.called = crate::lake::wall_clock();
        w.records.push(r);
        self.units += more;
        Ok(())
    }
}

fn unknown() -> Error {
    Error::invalid(Case::IngestWindowUnknown)
}

fn mismatch(option: &str) -> Error {
    let option = option.to_owned();
    Error::invalid(Case::IngestWindowMismatch { option })
}

/// Refuse a call of a window that asks what no such call may, or other
/// than the window's opening did.
fn fits(opening: Option<&Staged>, source: &SourceId, o: &IngestOpts) -> Result<()> {
    let (from, w) = opening.map_or((source, o), |w| (&w.source, &w.opts));
    // Every member is named, so a new one is compared or left out here.
    let IngestOpts {
        delivery,
        sealed_apart,
        commit_window,
        quarantine_refused,
        run,
        whole_records,
        all_or_nothing,
        conflicts_refuse_whole,
        window: _,
        defer_computed_fields,
        defer_embeddings,
    } = o;
    let IngestOpts {
        delivery: opened_delivery,
        sealed_apart: opened_apart,
        commit_window: _,
        quarantine_refused: opened_quarantine,
        run: _,
        whole_records: opened_whole,
        all_or_nothing: opened_all,
        conflicts_refuse_whole: opened_refuse,
        window: _,
        defer_computed_fields: opened_defer,
        defer_embeddings: opened_vectors,
    } = w;
    let differs = [
        ("commit_window", commit_window.is_some()),
        ("run", run.is_some()),
        ("source", from != source),
        ("delivery", opened_delivery != delivery),
        ("sealed_apart", opened_apart != sealed_apart),
        (
            "quarantine_refused",
            opened_quarantine != quarantine_refused,
        ),
        ("whole_records", opened_whole != whole_records),
        ("all_or_nothing", opened_all != all_or_nothing),
        (
            "conflicts_refuse_whole",
            opened_refuse != conflicts_refuse_whole,
        ),
        (
            "defer_computed_fields",
            opened_defer != defer_computed_fields,
        ),
        ("defer_embeddings", opened_vectors != defer_embeddings),
    ];
    match differs.into_iter().find(|(_, d)| *d) {
        Some((option, _)) => Err(mismatch(option)),
        None => Ok(()),
    }
}

/// Run a call of the held window `asked` names, whose own checks answered
/// `checked`, judged first but for an abandon of none held. A refusal of
/// one that names a held window drops it, but that of opening it twice.
pub(crate) fn run(
    lake: Arc<Lake>,
    (who, context, source): (Principal, WriteContext, SourceId),
    (asked, opts): (IngestWindow, IngestOpts),
    mut records: SourceStream,
    checked: Result<()>,
) -> Result<CommitStream> {
    let IngestWindow { id, end } = asked;
    let key = (who.kind, who.id.clone(), id);
    let (max, secs) = (
        lake.limits.held_window_records,
        lake.limits.held_window_secs,
    );
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Committed>>(1);
    let opening = {
        let mut held = lock(&lake.staged);
        let now = crate::lake::wall_clock();
        held.sweep(now, secs);
        let holds = held.windows.contains_key(&key);
        if let (Err(e), false) = (checked, !holds && end == WindowEnd::Abandon) {
            held.end(&key, None);
            return Err(e);
        }
        if max == 0 {
            return Err(Error::invalid(Case::IngestWindowOver { max }));
        }
        match (holds, end) {
            (true, WindowEnd::Open) => return Err(Error::invalid(Case::IngestWindowOpen)),
            (false, WindowEnd::Hold | WindowEnd::Commit) => return Err(unknown()),
            (false, WindowEnd::Abandon) => return Ok(Box::pin(Receiver(rx))),
            _ => {}
        }
        if let Err(e) = fits(held.windows.get(&key), &source, &opts) {
            held.end(&key, None);
            return Err(e);
        }
        if end == WindowEnd::Open {
            if held.units >= max as usize {
                return Err(Error::invalid(Case::IngestWindowOver { max }));
            }
            held.opened += 1;
            held.units += 1;
            let w = Staged {
                opening: held.opened,
                source: source.clone(),
                opts: opts.clone(),
                called: now,
                records: Vec::new(),
            };
            held.windows.insert(key.clone(), w);
        }
        if end == WindowEnd::Abandon {
            held.end(&key, None);
        }
        (held.windows.get_mut(&key)).map_or(0, |w| {
            w.called = now;
            w.opening
        })
    };
    tokio::spawn(async move {
        let at = (key, opening);
        let call = (who, context, source);
        let answer = match end {
            WindowEnd::Abandon => match next_before(&mut records, None).await {
                Some(Some(Ok(_))) => Err(mismatch("records")),
                Some(Some(Err(e))) => Err(e),
                _ => Ok(None),
            },
            _ => called(&lake, call, &at, opts, end, records).await,
        };
        if answer.is_err() {
            lock(&lake.staged).end(&at.0, Some(at.1));
        }
        if let Some(answer) = answer.transpose() {
            let _ = tx.send(answer).await;
        }
    });
    Ok(Box::pin(Receiver(rx)))
}

/// [`crate::writes::writes_some`] of `ty` in `head`, as its commit judges
/// it; a type `head` lacks, or one secret from `who`, is the commit's.
fn writable(lake: &Lake, who: &Principal, head: &crate::lake::Shape, ty: &TypeName) -> Result<()> {
    let (sees, _) = lake.sight(who.clone(), (None, false), Some(&head.renames), head)?;
    match crate::writes::writes_some(&sees, ty) {
        Err(Error::NotFound { .. }) => Ok(()),
        judged => judged,
    }
}

/// Stage `records`, and at a commit judge and append the window.
async fn called(
    lake: &Arc<Lake>,
    call: (Principal, WriteContext, SourceId),
    at: &(Key, u64),
    mut opts: IngestOpts,
    end: WindowEnd,
    mut records: SourceStream,
) -> Result<Option<Committed>> {
    let max = lake.limits.held_window_records;
    // A record of a type its caller may write none of, the right its commit
    // judges first, is refused as it is staged, against the head.
    let head = {
        let lake = lake.clone();
        exec::run(move || lake.engine.view(None).and_then(|v| lake.shape(v.as_ref()))).await?
    };
    let mut judged = std::collections::BTreeSet::new();
    while let Some(Some(r)) = next_before(&mut records, None).await {
        // A source that faulted gives no window: the call's refusal drops it.
        let mut r = r?;
        taken(&mut r, &opts, opts.delivery.as_ref())?;
        if !judged.contains(&r.ty) {
            writable(lake, &call.0, &head, &r.ty)?;
            judged.insert(r.ty.clone());
        }
        lock(&lake.staged).stage(at, r, max)?;
    }
    if end != WindowEnd::Commit {
        return Ok(None);
    }
    let w = lock(&lake.staged).end(&at.0, Some(at.1));
    let batch = w.ok_or_else(unknown)?.records;
    // One window lands whole or not at all; where a refused record is
    // quarantined instead, what is left lands.
    opts.all_or_nothing = !opts.quarantine_refused;
    let apart = opts.sealed_apart.then(|| Arc::new(Apart::default()));
    let places = placed(&mut BTreeMap::new(), false, &batch);
    landed(lake, call, (&opts, apart), (0, batch, places), &mut None)
        .await
        .map(Some)
}
