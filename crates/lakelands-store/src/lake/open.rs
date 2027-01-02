//! Opening a lake: the engine and its lease, the projection brought up to
//! the log, and the handle assembled around them.

use super::*;

/// Why a writer's open rebuilds the projection `e` refuses: an older
/// build laid it out. None for any other refusal.
fn older_layout(e: &Error) -> Option<String> {
    match e.situation() {
        Some(Situation::ProjectionLayout {
            found: Some(found),
            wanted,
            ..
        }) if found < wanted => Some(format!(
            "an older build laid it out (layout {found}; this build's is {wanted})"
        )),
        _ => None,
    }
}

/// The engine a handle opens on, the lease it holds, the log format its
/// last writer wrote, and why the projection is rebuilt where an older
/// build laid it out.
struct Opened {
    engine: Arc<dyn LakeEngine>,
    lease: Option<Lease>,
    written: Option<u64>,
    /// The log's last position as the open found it, before any fold.
    tip_at: u64,
    older: Option<String>,
    /// An open to rebuild found a projection of this layout.
    readable: bool,
}

/// What every handle on the lake at `location` does before it folds or
/// reads: its engine opened in `mode`, a writer judged, and the lease
/// taken unless reading.
///
/// A lake of a format this release does not read is not opened: its
/// engine judges, makes and changes nothing of it, in any mode (054). A
/// writer's open of a projection an older build laid out opens it to
/// rebuild, as a writer's open is the place a release pays for its
/// steps; a reader's, and one of a newer layout or of none, is refused
/// (004).
fn opened(location: &Location, seams: &Seams, mode: OpenMode) -> Result<Opened> {
    let opener = opener(location, seams)?;
    let log_ends = opener.log_ends(location)?;
    let written = log::one_format(&location.lake, log_ends.as_ref())?;
    let tip_at = log_ends.map_or(0, |(_, tip)| tip.position.0);
    // Asked of a handle of its own, gone again before the rebuild's opens:
    // that one reads whatever layout it finds.
    let readable = mode == OpenMode::Rebuild && opener.open(location, OpenMode::Read).is_ok();
    let (engine, older) = match opener.open(location, mode) {
        Err(e) if mode != OpenMode::Read && older_layout(&e).is_some() => {
            (opener.open(location, OpenMode::Rebuild)?, older_layout(&e))
        }
        opened => (opened?, None),
    };
    let engine: Arc<dyn LakeEngine> = Arc::from(engine);
    // A writer is judged before it takes the lease: an engine may cut its
    // log back to what is committed as it hands the lease out, and a lake
    // that is refused is left as it was found. A rebuild is not judged:
    // it makes the projection from the log as it stands.
    if matches!(mode, OpenMode::Write | OpenMode::Create) {
        ends(engine.as_ref())?;
    }
    let lease = match mode {
        OpenMode::Read => None,
        OpenMode::Write | OpenMode::Create | OpenMode::Rebuild => {
            Some(engine.take_lease(&holder())?)
        }
    };
    Ok(Opened {
        engine,
        lease,
        written,
        tip_at,
        older,
        readable,
    })
}

/// What a build ahead is refused on an engine that keeps no scratch.
fn keeps_no_scratch() -> Error {
    Error::unbound(Seam::Operation {
        op: "open_scratch".to_owned(),
    })
}

/// The opener `seams` passes for the engine `location` names, for a
/// location whose bounds a lake may be opened under.
pub(crate) fn opener(
    location: &Location,
    seams: &Seams,
) -> Result<Arc<dyn lakelands_api::engine::EngineOpener>> {
    // A bound of no window would refuse every second stage for a cause no
    // caller can mend: an open or an import at such a location is refused
    // before anything is made (067).
    if location.limits.max_rerank_top == 0 {
        let case = lakelands_api::error::Case::RerankNoWindow;
        return Err(Error::invalid_at(&"limits.max_rerank_top".into(), case));
    }
    // The lake's own window is one a delivery could not ask for: refused
    // before anything is made, as above (016).
    let limits = &location.limits;
    if limits.commit_window_events > limits.commit_window_max {
        let case = lakelands_api::error::Case::LimitRange {
            max: limits.commit_window_max,
        };
        return Err(Error::invalid_at(
            &"limits.commit_window_events".into(),
            case,
        ));
    }
    // 089 bounds the limit: a location above it is refused here, at open,
    // not at the first search with `text_as_of`.
    let ceiling = lakelands_api::location::Limits::TEXT_AS_OF_CEILING;
    if limits.max_text_as_of > ceiling {
        let case = lakelands_api::error::Case::LimitRange { max: ceiling };
        return Err(Error::invalid_at(&"limits.max_text_as_of".into(), case));
    }
    let name: String = match &location.engine {
        EngineConfig::Sqlite { .. } => "sqlite".into(),
        EngineConfig::Memory => "memory".into(),
        EngineConfig::Postgres { .. } => "pg".into(),
        EngineConfig::Other { name, .. } => name.clone(),
        _ => String::new(),
    };
    seams
        .engines
        .iter()
        .find(|e| e.name() == name)
        .cloned()
        .ok_or_else(|| {
            Error::unbound(Seam::Engine {
                name: name.to_owned(),
            })
        })
}

impl Writer {
    /// A writer that holds `lease` and has read nothing of the log.
    pub(super) fn new(lease: Option<Lease>) -> Writer {
        Writer {
            lease,
            tip: None,
            staged: None,
            closing: BTreeSet::new(),
            last_known_at: Timestamp(i64::MIN),
            ontology: Ontology::default().named(),
            settings: BTreeMap::new(),
            owed: Vec::new(),
            held: BTreeMap::new(),
            behind: false,
            failed: None,
            answers: Vec::new(),
            plans: record::Plans::default(),
            lost: false,
            forgotten: BTreeSet::new(),
            removals: Vec::new(),
            ahead: BTreeSet::new(),
            rebuilding: false,
            from_owed: false,
            zone: None,
            sized: None,
        }
    }
}

impl Lake {
    /// Open a lake: find its engine among the openers the host passed,
    /// take the lease unless opening read-only, create the lake if asked
    /// and absent, and fold whatever the log holds beyond the projection.
    /// Opened for a rebuild, the whole log is folded under the lease into
    /// a scratch beside the projection, which is then swapped in: that open
    /// is the rebuild. So is a writer's open of a projection an older
    /// build laid out, which goes on from where a build ahead stopped
    /// ([`build_ahead`]).
    pub fn open(location: &Location, seams: Seams, mode: OpenMode) -> Result<Lake> {
        let Opened {
            engine,
            lease,
            written,
            tip_at,
            older: rebuilt_at_open,
            readable,
        } = opened(location, &seams, mode)?;
        let rebuilds = mode == OpenMode::Rebuild || rebuilt_at_open.is_some();
        let began = std::time::Instant::now();
        let mut assembled = Lake::assemble(location, seams, engine, lease.clone());
        let lake = assembled.turn();
        // The log's end is told before anything folds, so a host that
        // watches `FoldedThrough` knows how far it has to go; the tell
        // after the fold carries the tip the open's own appends move.
        lake.level(Level::Tip, tip_at);
        lake.writer().from_owed = true;
        // The last reclaim's time is read before the rebuild replaces the
        // projection that keeps it.
        if rebuilds {
            lake.reclaim_kept();
        }
        // The rebuild folds beside the projection and swaps the scratch in
        // (071): a writer's goes on from where a build ahead stopped, an
        // open to rebuild folds the whole log. Either is folded as the
        // catch-up below would fold it in place, where the engine keeps no
        // scratch.
        let how = match mode {
            OpenMode::Rebuild => Beside::Open,
            _ => Beside::Resume,
        };
        // A projection of this layout lists the acts, so the open to
        // rebuild tells them as [`Turn::rebuild`] does, and folds once.
        let built = match rebuilds {
            true if readable => {
                lake.rebuild_held(&mut lake.writer())?;
                Swapped::Kept
            }
            true => lake.rebuilt_beside(&mut lake.writer(), how)?,
            false => Swapped::Kept,
        };
        if rebuilds && !readable && !matches!(built, Swapped::In(_)) {
            lake.engine.projection().clear()?;
        }
        let said = rebuilt_at_open.map(|why| match built {
            Swapped::In(Built {
                ahead: Some(at),
                events,
                ..
            }) => format!(
                "{why}; a build ahead had folded it through position {}, and the open folded the {events} events after it",
                at.0
            ),
            Swapped::Busy(true) => format!(
                "{why}; another handle read the projection, so the open folded the whole log in \
                 place, and removed the build ahead it could not swap in"
            ),
            Swapped::Busy(false) => format!(
                "{why}; another handle read the projection, so the open folded the whole log in place"
            ),
            _ => why,
        });
        lake.catch_up()?;
        // Every key the log sealed with that the key store gives is proven
        // once, so a key store that gives other bytes fails the open.
        lake.keys.prove_all(&*lake.engine.view(None)?)?;
        // A reader is refused a lake that holds a type of its vocabulary
        // in an older form, as one written in an older format is: only a
        // writer's open declares it again.
        if mode == OpenMode::Read {
            let w = lake.writer();
            for t in lake.vocabulary() {
                if crate::declare::vocabulary_held(&w.ontology, &t)? == Held::Older {
                    let (lake, ty) = (lake.id.to_string(), t.name);
                    let situation = Situation::VocabularyUpgradeOwed { lake, ty };
                    return Err(Error::unavailable(situation));
                }
            }
        }
        if rebuilds && !readable {
            let tip = lake.writer().tip.as_ref().map_or(0, |t| t.0.0);
            let events = match built {
                Swapped::In(b) => b.events,
                _ => tip,
            };
            lake.measured(began, events);
        }
        if let Some(lease) = &lease {
            lake.leased(lease)?;
        }
        {
            // A read-only handle keeps the folded position `catch_up`
            // published; only the writer publishes its tip.
            let w = lake.writer();
            if w.lease.is_some() {
                lake.publish(&w);
                lake.projection_bytes();
            }
        }
        assembled.rebuilt_at_open = said;
        // The `lease_taken` appended is in this release's format: on a lake
        // an older release wrote last, it carries the lake up, and the
        // events before it stay as they were written (054).
        let older = written.filter(|v| *v < u64::from(LOG_FORMAT_VERSION));
        assembled.upgraded_at_open = older.filter(|_| lease.is_some()).map(|v| v as u32);
        Ok(assembled)
    }

    /// A handle on the lake at `location` that reads its log and folds
    /// nothing: no catch-up, no key proven, nothing appended. It is opened
    /// as [`Lake::open`] opens one: the lease taken for writing, a
    /// writer's open of a projection an older build laid out opened to
    /// rebuild and left as it stands, a reader's refused. For an act that
    /// must read the log where an open would refuse to fold it, such as
    /// the keys-left-behind act where every missing key fails the fold
    /// ([`crate::left`]).
    pub(crate) fn over_log(location: &Location, seams: Seams, mode: OpenMode) -> Result<Lake> {
        let read = opened(location, &seams, mode)?;
        let (engine, lease) = (read.engine, read.lease);
        Ok(Lake::assemble(location, seams, engine, lease))
    }

    /// Build the projection this release lays out beside the one the lake
    /// at `location` answers from, ahead of the writer's open that swaps it
    /// in, while an older release still holds its lease (071). It opens
    /// the log and the scratch only, never the projection or the lease, so
    /// it runs beside any writer; run again, it goes on from where it
    /// stopped. The writer's open of a projection an older build laid out
    /// then folds only the events after it, and swaps.
    ///
    /// A build whose fold met an act that erased values, a source
    /// forgotten or values removed, may hold what the act erased: it folds
    /// the whole log again, told the acts, as a rebuild does, so the
    /// scratch holds nothing an act erased. Refused as unbound by an
    /// engine that keeps no scratch.
    pub(crate) fn build_ahead(location: &Location, seams: Seams) -> Result<Built> {
        let opener = opener(location, &seams)?;
        let log_ends = opener.log_ends(location)?;
        log::one_format(&location.lake, log_ends.as_ref())?;
        let mut scratch = Lake::scratch(location, &seams)?.ok_or_else(keeps_no_scratch)?;
        let builder = scratch.turn();
        builder.level(Level::Tip, log_ends.map_or(0, |(_, tip)| tip.position.0));
        let mut w = builder.writer();
        w.rebuilding = builder.engine.projection().folded_through()?.is_none();
        builder.build_told(&mut w, false, false)
    }

    /// The declarations in force at the log's tip, read beside any writer:
    /// the projection opened to read holds those at its position, and the
    /// log's tail after it is read, its declaring events put in force as
    /// the fold puts them ([`fold::declared_by`]). It writes nothing, takes
    /// no lease and costs the tail, not the log. A projection of another
    /// layout is refused as a read of it is.
    pub(crate) fn declared_at_tip(location: &Location, seams: Seams) -> Result<fold::Tipped> {
        let opened = opened(location, &seams, OpenMode::Read)?;
        let view = opened.engine.view(None)?;
        let from = view.position();
        let mut ontology = Ontology::at(view.as_ref())?;
        drop(view);
        let lake = Lake::assemble(location, seams, opened.engine, None);
        let (mut through, mut events) = (from, 0);
        for page in lake.pages(from.map_or(Position::GENESIS, Position::next)) {
            for e in page? {
                fold::declared_by(&mut ontology, &e);
                through = Some(e.position);
                events += 1;
            }
        }
        Ok(fold::Tipped {
            ontology,
            from,
            through,
            events,
        })
    }

    /// Remove the scratch built ahead beside the lake at `location`, of
    /// this release's layout or another's: what a build ahead left that no
    /// writer's open will swap in is the operator's to remove (071).
    /// Answers whether one was marked built. Refused `rebuilding` while a
    /// builder holds it, and as unbound by an engine that keeps no scratch.
    pub(crate) fn discard_ahead(location: &Location, seams: Seams) -> Result<bool> {
        let opener = opener(location, &seams)?;
        // Opening it removes one another layout marked, and one unfit.
        let scratch = opener.open_scratch(location)?;
        let marked = scratch.projection().folded_through()?.is_some();
        // Emptied, it no longer holds its mark, and goes with its handle.
        scratch.projection().clear()?;
        drop(scratch);
        Ok(marked)
    }

    /// The types of the host's vocabulary this lake may hold.
    fn vocabulary(&self) -> Vec<TypeDecl> {
        let Some(v) = &self.seams.vocabulary else {
            return Vec::new();
        };
        let types = v.types().into_iter();
        types.filter(|t| v.may_hold(&self.id, &t.name)).collect()
    }

    /// A lake over `engine`, holding `lease` if one was taken, before
    /// anything is read from its log.
    pub(crate) fn assemble(
        location: &Location,
        mut seams: Seams,
        engine: Arc<dyn LakeEngine>,
        lease: Option<Lease>,
    ) -> Lake {
        let (seams_keys, log) = (seams.keys.clone(), Some(engine.clone()));
        Lake {
            id: location.lake.clone(),
            scoped: scrub::Scoped::new(engine.clone()),
            engine,
            embed: Mutex::new(seams.embed.take()),
            rerank: Mutex::new(seams.rerank.take()),
            seams,
            limits: location.limits,
            location: location.clone(),
            calls: tokio::sync::Mutex::new(()),
            retrying: Mutex::new((0, false, false)),
            queue: Arc::default(),
            waiting: Mutex::new(BTreeMap::new()),
            sorted_whole: Mutex::new(BTreeMap::new()),
            choosing: Mutex::default(),
            road: Mutex::default(),
            writer: Mutex::new(Writer::new(lease)),
            keys: Arc::new(crate::sealing::Keys::new(
                location.lake.clone(),
                seams_keys,
                log,
            )),
            head: AtomicU64::new(0),
            heads: tokio::sync::watch::Sender::new(0),
            holds_lease: AtomicBool::new(false),
            regained: AtomicBool::new(false),
            declared: AtomicBool::new(false),
            erased: AtomicBool::new(false),
            held: AtomicUsize::new(0),
            staged: Mutex::default(),
            owned: AtomicBool::new(false),
            shapes: Mutex::default(),
            rebuilds: AtomicU64::new(0),
            rebuilt_rate: AtomicU64::new(0),
            reclaim_ms: AtomicU64::new(0),
            scoped_rate: AtomicU64::new(0),
            way: Mutex::new(None),
            acted: (AtomicU64::new(0), AtomicI64::new(i64::MIN)),
            thinning: Mutex::default(),
            reclaim_owed: Mutex::new(None),
            rebuilt_at_open: None,
            upgraded_at_open: None,
        }
    }
}

/// The block a writer that holds `lease` begins with, at `now`: the
/// lake's creation where its log is empty, and the `lease_taken`, so the
/// events after it carry that lease's fence.
pub(crate) fn lease_drafts(w: &Writer, lease: &Lease, now: Timestamp) -> Vec<Draft> {
    let mut drafts = Vec::new();
    if w.tip.is_none() {
        let format = LOG_FORMAT_VERSION;
        drafts.push(Draft::system(now, EventBody::LakeCreated { format }));
    }
    let (fence, holder) = (lease.fence, lease.holder.clone());
    drafts.push(Draft::system(now, EventBody::LeaseTaken { fence, holder }));
    drafts
}

impl Turn<'_> {
    /// What a writer does once it holds `lease` and has folded the log,
    /// on its open and on a standby's taking over: it appends the lake's
    /// creation, the `lease_taken` and the types the lake may hold and
    /// does not, and seals past the bound.
    ///
    /// What a crash left of an act is not finished here: the road takes it
    /// up beside the writer once the open has answered (099), and a
    /// projection that still holds what an owed act takes is read through
    /// it until its restate, as a write is.
    ///
    /// Everything else that can refuse the open runs before the append,
    /// so an open refused before it leaves the log as it was
    /// (lakelands#1564). The append is the
    /// last step that can fail: one that fails says what it left
    /// (`append_failed`), one whose fold fails after the log took it says
    /// so (`not_folded`), and the seal after it refuses nothing.
    pub(crate) fn leased(&self, lease: &Lease) -> Result<()> {
        let mut w = self.writer();
        let now = self.clock(&mut w);
        let mut drafts = lease_drafts(&w, lease, now);
        // The system types this lake may hold and does not hold yet are
        // declared on every open for writing, so a host type added after
        // the lake was created reaches it too.
        let vocabulary = self.seams.vocabulary.as_deref();
        let mut types = own_types(vocabulary)?;
        let held = self.vocabulary();
        // Every vocabulary type is checked before anything is appended,
        // held already or not: a process whose vocabulary collides with
        // the store's own names must not write, nor one that changes a
        // type the lake holds beyond adding optional fields to it,
        // rewording it and naming other causes. One the lake holds
        // otherwise in those is declared again, as the store's own are
        // below.
        let mut again = BTreeSet::new();
        for t in &held {
            crate::declare::check_vocabulary_type(t)?;
            if crate::declare::vocabulary_held(&w.ontology, t)? != Held::Same {
                again.insert(t.name.clone());
            }
        }
        // The store's own types' marks are judged after the host's types
        // are: a collision with the store's names is the refusal first.
        own_faults(&types)?;
        let hosts: BTreeSet<_> = held.iter().map(|t| t.name.clone()).collect();
        types.extend(held);
        let own = |t: &TypeDecl| [SETTING_TYPE, AGING_RULE_TYPE].contains(&t.name.as_str());
        types.retain(|t| {
            if own(t) {
                return own_again(&w.ontology, t);
            }
            !w.ontology.types.contains_key(&t.name) || again.contains(&t.name)
        });
        // No door leaves a lake with a problem among its tools' names,
        // and this is one (027, extended): each type is judged beside
        // the lake and the types before it, before anything is
        // appended. A type the lake holds came through a door.
        let mut with = w.ontology.clone();
        for d in types.iter().cloned().map(Declaration::Type) {
            // A host's type not held yet passes a declaration's checks,
            // beside the types before it; one held is not judged again.
            if let Declaration::Type(t) = &d
                && hosts.contains(&t.name)
                && !w.ontology.types.contains_key(&t.name)
            {
                let name = t.name.clone();
                crate::declare::check_declaration(&with, &d, true)
                    .map_err(|e| e.within(lakelands_api::error::Place::Type { name }))?;
            }
            crate::declare::tool_names(&with, &d)?;
            crate::writes::put_as_appended(&mut with, &d, Some);
        }
        let grouped = types.iter().any(|t| t.name.as_str() == SETTING_TYPE)
            && w.ontology.types.contains_key(&TypeName::from(SETTING_TYPE));
        for t in types {
            drafts.push(declared(&w.ontology, now, t)?);
        }
        // The settings the lake held before `sys.setting` had a
        // `group` are stamped in the same append, so no record stands
        // in a group its declaration does not name (063, extended).
        if grouped {
            let ty = TypeName::from(SETTING_TYPE);
            for r in self.engine.view(None)?.scan(&ty, &every(false))? {
                let group = crate::writes::setting_group(&w.ontology, r.key.as_str());
                if r.fields.get("group").unwrap_or(&Value::Null) == &group {
                    continue;
                }
                let body = EventBody::RecordUpserted {
                    ty: ty.clone(),
                    key: r.key.clone(),
                    version: Version(r.version.0 + 1),
                    patch: [("group".into(), group)].into(),
                    made: false,
                };
                drafts.push(Draft::system(now, body));
            }
        }
        self.append(&mut w, drafts)?;
        // A segment past the bound from before is sealed here, its
        // checkpoint in the log and the feed (074).
        drop(w);
        self.seal_by_size();
        Ok(())
    }

    /// Lay the marks `vocabulary` gives the store's own types again, on
    /// the writer, without an open: each one whose marks differ from
    /// those the lake holds is declared again, as the writer's open
    /// declares it, in one append, and the position of the last answers
    /// it. Nothing changed appends nothing and answers `None`. A mark
    /// that names a field the type does not declare, or a key that is no
    /// key, refuses it before anything is appended (003, extended).
    ///
    /// The marks of the store's own types are all it lays: the host's
    /// types keep going through `declare`, which still refuses a
    /// reserved name. A later open lays the marks of the vocabulary it
    /// is given.
    pub(crate) fn lay_own_marks_again(
        &self,
        vocabulary: &dyn lakelands_api::seam::SystemVocabulary,
    ) -> Result<Option<Position>> {
        let mut w = self.for_write()?;
        if w.lease.is_none() {
            return Err(read_only());
        }
        let mut types = own_types(Some(vocabulary))?;
        own_faults(&types)?;
        types.retain(|t| own_again(&w.ontology, t));
        if types.is_empty() {
            return Ok(None);
        }
        let now = self.clock(&mut w);
        let drafts = types.into_iter().map(|t| declared(&w.ontology, now, t));
        let drafts = drafts.collect::<Result<Vec<_>>>()?;
        let landed = self.append(&mut w, drafts)?;
        drop(w);
        self.seal_by_size();
        Ok(landed.last().map(|e| e.position))
    }
}

/// The store's own types, each with the marks `vocabulary` gives it,
/// where one is bound: the host may mark them, never reshape them, and
/// its annotations ride their declaration, judged as a door's
/// ([`own_faults`]). A field mark names a field the type declares, or
/// nothing is laid. The writer's open and [`Turn::lay_own_marks_again`] lay them
/// here alone, so the rule is one.
fn own_types(
    vocabulary: Option<&dyn lakelands_api::seam::SystemVocabulary>,
) -> Result<Vec<TypeDecl>> {
    let mut types = vec![setting_type(), aging_rule_type()];
    let Some(v) = vocabulary else {
        return Ok(types);
    };
    for t in &mut types {
        t.annotations = v.annotations(&t.name);
        for (field, marks) in v.field_annotations(&t.name) {
            let Some(f) = t.fields.iter_mut().find(|f| f.name == field) else {
                let name = t.name.clone();
                let case = lakelands_api::error::Case::UnknownField {
                    ty: name.clone(),
                    field,
                };
                return Err(Error::invalid(case).within(lakelands_api::error::Place::Type { name }));
            };
            f.annotations = marks;
        }
    }
    Ok(types)
}

/// The first annotation of `types` no door takes, as a door refuses it.
/// The writer's open judges it after the host's types, and
/// [`Turn::lay_own_marks_again`] after [`own_types`], before anything is
/// appended.
fn own_faults(types: &[TypeDecl]) -> Result<()> {
    for t in types {
        if let Some(fault) = Declaration::Type(t.clone()).annotation_fault() {
            return Err(fault.into());
        }
    }
    Ok(())
}

/// Whether the store's own type `t` is declared again over `ontology`:
/// the lake does not hold it, holds an older form, one without a field
/// it has since gained (a field added, which reshapes no record: 063,
/// extended), or holds it with other marks.
fn own_again(ontology: &Ontology, t: &TypeDecl) -> bool {
    let Some(held) = ontology.types.get(&t.name) else {
        return true;
    };
    let older = !t.fields.iter().all(|f| held.decl.has_field(&f.name));
    older || crate::declare::annotations(&held.decl) != crate::declare::annotations(t)
}

/// The draft that declares `t` at the version after the one `ontology`
/// holds, with its schema's hash.
fn declared(ontology: &Ontology, now: Timestamp, t: TypeDecl) -> Result<Draft> {
    let hash = shape::schema_hash(&t).map_err(|e| {
        let _ = e;
        let flaw = Flaw::NoSchemaHash { ty: t.name.clone() };
        damaged(Part::Projection, None, flaw)
    })?;
    let declaration = Declaration::Type(t);
    let version = ontology.next_version(&declaration);
    Ok(Draft::system(
        now,
        EventBody::Declared {
            declaration,
            schema_hash: Some(hash),
            version,
            with_the_set: false,
        },
    ))
}
