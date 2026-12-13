//! A change to the ontology plans before it acts
//! (`docs/decisions/062-a-change-plans-before-it-acts.md`). Every door that
//! changes the ontology is its plan, made on the act's own path up to its
//! append, and then the append: `plan` answers the plan alone, and so
//! refuses what the act refuses; `enact` and every other such door append
//! it, and answer it in their outcome. A plan id, where one is given, is
//! compared before anything that a lossy change is refused for, as a
//! stale report is.

use lakelands_api::record::Record;
use lakelands_api::write::{Change as Changed, Plan};

use super::*;

/// Whether a change is planned only, or planned and made.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum When {
    /// Planned, appending nothing: at the lake's last time.
    Plan,
    /// Planned and made, at the time the clock reads now.
    Act,
}

/// The ids a change is made against: its plan's (`enact`), or its report's
/// (`migrate_apply`, `migrate_value_type_apply`). Either refused where the
/// change planned now is another.
#[derive(Clone, Copy, Default)]
pub(crate) struct Against<'a> {
    pub(crate) plan: Option<&'a str>,
    pub(crate) report: Option<&'a str>,
}

/// A change as its plan leaves it to its act.
pub(crate) struct Planned {
    /// Its plan, as its author is shown it.
    pub(crate) plan: Plan,
    pub(super) drafts: Vec<Draft>,
    /// Whether nothing is appended: it is answered at the head.
    pub(super) nothing: bool,
    /// How its outcome reads what it appended.
    pub(super) answer: Answer,
}

/// How a change's outcome reads what it appended.
pub(super) enum Answer {
    /// Each declaration sent, as it stands in force after the call: at
    /// the position of its first event (`declare`), or of its last
    /// (`apply`), from which all of it is in force.
    Declared(Vec<Declaration>, bool),
    /// The fields a migration renamed, as its author may know of them.
    Migrated(Vec<(FieldName, FieldName)>),
    /// What it appended, alone.
    Plain,
    /// The position of its last event: a change to records (081).
    Last,
}

/// A plan of declarations' id: `<through>-<digest>`, the position the
/// plan was read at and what it says, its `at` and each section's id left
/// out, and never the head (099). A write elsewhere leaves it as it was;
/// a plan read before a write that reaches it is refused `plan_stale` at
/// its act. A change to records' plan is [`records_id`]'s, which carries
/// no position; the two shapes are read by `stale_plan` and `stale`.
pub(crate) fn plan_id(plan: &Plan) -> String {
    let through = plan.at;
    let mut said = plan.clone();
    said.report_id = String::new();
    said.at = Position::GENESIS;
    for t in &mut said.types {
        t.report_id.clear();
    }
    for v in &mut said.value_types {
        v.report_id.clear();
    }
    report_named(
        Some(through),
        serde_json::json!({
            "plan": serde_json::to_value(&said).expect("a plan serialises"),
        }),
    )
}

/// The sections of the other types whose references a re-key rewrites, as
/// `sight` is shown them: per type it is shown, the reference fields it
/// reads whose target type it is shown, and none left with no field
/// (062).
pub(crate) fn others_shown(
    sight: &Sight<'_>,
    others: Vec<MigrationReport>,
) -> impl Iterator<Item = MigrationReport> {
    others.into_iter().filter_map(move |mut t| {
        let decl = sight.ty(&t.ty).ok()?;
        let target = |f: &FieldName| (decl.field(f))?.ty.target.clone();
        let shows = |f: &FieldName| target(f).is_some_and(|x| sight.ty(&x).is_ok());
        t.unlive
            .retain(|u| sight.reads_from(&t.ty, &u.field) && shows(&u.field));
        t.more = (t.unlive.iter()).any(|u| u.records > u.sample_keys.len() as u64);
        (!t.unlive.is_empty()).then_some(t)
    })
}

/// A plan of `types` and `value_types`, at the head of `w` as a report
/// names it ([`Lake::report_head`]), its id made: the lease the act's own
/// process takes after the plan leaves its id as it was (lakelands#1476).
pub(crate) fn plan_of(
    lake: &Lake,
    w: &Writer,
    sections: (Vec<MigrationReport>, Vec<ValueTypeReport>),
) -> Result<Plan> {
    plan_at(lake, head(w), sections)
}

/// [`plan_of`] at `at`: an entry of a list plans at the head it leaves,
/// not at the list's, so each entry's plan names it as the single accept
/// would (117).
pub(crate) fn plan_at(
    lake: &Lake,
    at: Position,
    (types, value_types): (Vec<MigrationReport>, Vec<ValueTypeReport>),
) -> Result<Plan> {
    let lossless = types.iter().all(|t| t.lossless) && value_types.iter().all(|v| v.fits);
    let mut plan = Plan {
        report_id: String::new(),
        at: (lake.report_head(Some(at))?).unwrap_or(Position::GENESIS),
        types,
        value_types,
        lossless,
        records: None,
    };
    plan.report_id = plan_id(&plan);
    Ok(plan)
}

impl Call<'_> {
    /// `plan`.
    pub(crate) fn plan(&self, change: Changed) -> Result<lakelands_api::read::Reply<Plan>> {
        check_context(self.lake, &self.context, self.who)?;
        let mut w = self.writer()?;
        let planned = self.planned(&mut w, change, When::Plan, Against::default())?;
        Ok(lakelands_api::read::Reply {
            position: head(&w),
            data: planned.plan,
        })
    }

    /// `enact`: the change made against the plan its caller was shown.
    pub(crate) fn enact(&self, change: Changed, plan_id: &str) -> Result<Outcome> {
        // A change to records is its caller's own writes (081).
        if !matches!(change, Changed::Records { .. }) {
            self.enacting()?;
        }
        let against = Against {
            plan: Some(plan_id),
            report: None,
        };
        self.make(change, against)
    }

    /// A change of the lake's types is made by a holder of `schema` and
    /// `restricted` alone, refused before anything is read (062): its act
    /// judges every record, so what it refuses for a record held from its
    /// caller would tell of that record.
    pub(crate) fn enacting(&self) -> Result<()> {
        check_context(self.lake, &self.context, self.who)?;
        granted(self.authors())?;
        self.restricted_to_act()
    }

    /// Refused `grant_needed` to one without `restricted`, whatever the
    /// lake holds (062).
    pub(crate) fn restricted_to_act(&self) -> Result<()> {
        match self.sees_restricted() {
            true => Ok(()),
            false => Err(Error::refused(
                None,
                Refusal::GrantNeeded {
                    grant: "restricted".into(),
                },
            )),
        }
    }

    /// How a change is judged `when`: made, as an act; planned or
    /// previewed for one who may not make it, only telling, on the records
    /// it is told of, as a proposal's plan (062).
    pub(crate) fn judging(&self, when: When) -> Judging {
        match when == When::Plan && !self.sees_restricted() {
            true => Judging::Proposal,
            false => Judging::Act,
        }
    }

    /// A change made: planned now, compared with what it is made against,
    /// appended, and answered with its plan.
    pub(crate) fn make(&self, change: Changed, against: Against<'_>) -> Result<Outcome> {
        self.made(|c, w| c.planned(w, change, When::Act, against))
    }

    /// `declare`'s act, its context and the grants checked.
    pub(crate) fn declare_granted(&self, declaration: Declaration) -> Result<Outcome> {
        let against = Against::default();
        self.made(|c, w| c.declaring_one(w, declaration, When::Act, against))
    }

    /// What `plan` makes, appended and answered with its plan.
    fn made(&self, plan: impl FnOnce(&Self, &mut Writer) -> Result<Planned>) -> Result<Outcome> {
        let __m = std::time::Instant::now();
        check_context(self.lake, &self.context, self.who)?;
        crate::probe::add(crate::probe::CTX, __m);
        let __t = std::time::Instant::now();
        let mut w = self.writer()?;
        crate::probe::add(crate::probe::WRITER, __t);
        let planned = plan(self, &mut w);
        let planned = planned?;
        let from = head(&w).next();
        let Planned {
            plan,
            drafts,
            nothing,
            answer,
        } = planned;
        let mut outcome = match nothing {
            true => applied(head(&w), None),
            false => {
                let events = self.lake.append(&mut w, drafts)?;
                match &answer {
                    Answer::Migrated(renamed) => self.answered(&events, renamed.clone()),
                    Answer::Declared(_, true) | Answer::Last => {
                        applied(events.last().expect("drafts were sent").position, None)
                    }
                    _ => outcome_of(&events),
                }
            }
        };
        let __t = std::time::Instant::now();
        if let Answer::Declared(sent, _) = &answer {
            outcome = with_declared(outcome, &w.ontology, sent, from);
        }
        crate::probe::add(crate::probe::WITHDECL, __t);
        if let Outcome::Applied { plan: answered, .. } = &mut outcome {
            *answered = Some(Box::new(plan));
        }
        crate::probe::add(crate::probe::MADE, __m);
        Ok(outcome)
    }

    /// The plan of `change` and what makes it, on the act's own path.
    pub(crate) fn planned(
        &self,
        w: &mut Writer,
        change: Changed,
        when: When,
        against: Against<'_>,
    ) -> Result<Planned> {
        let sees = Sight::held(self.who, &w.ontology);
        if let Changed::Records {
            ty,
            filter,
            to,
            only,
            skip_restricted,
        } = change
        {
            let now = match when {
                When::Plan => w.last_known_at,
                When::Act => self.lake.clock(w),
            };
            let records = (ty, *filter, to, only, skip_restricted);
            return self.changing(w, records, (now, 0, None), against);
        }
        granted(sees.authors())?;
        match change {
            Changed::Declare { mut declarations } => {
                let __t = std::time::Instant::now();
                let e = self.redeclared(&w.ontology, &mut declarations, true);
                e?;
                crate::probe::add(crate::probe::REDECL, __t);
                self.check_bundle(&w.ontology, &declarations)?;
                let __t = std::time::Instant::now();
                let sent = declarations.clone();
                declarations.retain(|d| !w.ontology.in_force(d));
                crate::probe::add(crate::probe::INFORCE, __t);
                let __t = std::time::Instant::now();
                let mut planned = self.declaring(w, (sent, declarations), when, against)?;
                crate::probe::add(crate::probe::DECLARING, __t);
                if let Answer::Declared(_, last) = &mut planned.answer {
                    *last = true;
                }
                Ok(planned)
            }
            Changed::AddField { ty, field } => {
                let mut t = sees.ty(&ty)?.clone();
                // The field is added to its author's view of the type (027).
                sees.known_fields(&mut t, &|n| w.ontology.ty(n).ok());
                if t.has_field(&field.name) {
                    let (ty, name) = (ty.clone(), field.name.clone());
                    let case = Case::FieldExists { ty, field: name };
                    return Err(Error::invalid_at(&field.name, case));
                }
                t.fields.push(*field);
                self.declaring_one(w, Declaration::Type(t), when, against)
            }
            Changed::Recompute { what } => {
                let declaration = self.recomputed(w, &what)?;
                self.declaring(w, (Vec::new(), vec![declaration]), when, against)
            }
            Changed::Migrate { migration } => self.migrating(w, *migration, when, against),
            Changed::MigrateValueType { migration } => {
                self.migrating_value_type(w, *migration, when, against)
            }
            Changed::Records { .. } => unreachable!("a change to records is planned above"),
        }
    }

    /// `declare`'s plan, its context and the `schema` grant checked: a
    /// declaration that is the one in force is answered at the head and
    /// appends nothing, after every refusal (027, extended).
    pub(crate) fn declaring_one(
        &self,
        w: &mut Writer,
        mut declaration: Declaration,
        when: When,
        against: Against<'_>,
    ) -> Result<Planned> {
        let e = self.redeclared(&w.ontology, std::slice::from_mut(&mut declaration), true);
        e?;
        // One who reads every field was judged against the lake itself.
        if !Sight::held(self.who, &w.ontology).reads_all_fields() {
            declare::check_declaration(&w.ontology, &declaration, false)?;
        }
        self.check_bound(&declaration, Some(&w.ontology), None)?;
        self.verbs_still_read(&w.ontology, std::slice::from_ref(&declaration))?;
        let changed = (!w.ontology.in_force(&declaration)).then(|| declaration.clone());
        let set = (vec![declaration], changed.into_iter().collect());
        self.declaring(w, set, when, against)
    }

    /// The plan of `changed`, the checked declarations of `sent` that are
    /// not in force: nothing is appended where there is none.
    fn declaring(
        &self,
        w: &mut Writer,
        (sent, changed): (Vec<Declaration>, Vec<Declaration>),
        when: When,
        against: Against<'_>,
    ) -> Result<Planned> {
        let bundled = match changed.is_empty() {
            true => Bundled {
                drafts: Vec::new(),
                types: Vec::new(),
            },
            false => {
                let now = match when {
                    When::Plan => w.last_known_at,
                    When::Act => self.lake.clock(w),
                };
                let judging = self.judging(when);
                let __t = std::time::Instant::now();
                let b = self.bundle_drafts(w, changed, (now, 0, judging))?;
                crate::probe::add(crate::probe::BUNDLE, __t);
                b
            }
        };
        let __t = std::time::Instant::now();
        let plan = plan_of(self.lake, w, (bundled.types, Vec::new()))?;
        crate::probe::add(crate::probe::PLANOF, __t);
        if let Some(id) = against.plan {
            let view = self.lake.engine.view(None)?;
            stale_plan(id, &plan, self.lake, view.as_ref())?;
        }
        Ok(Planned {
            plan,
            nothing: bundled.drafts.is_empty(),
            drafts: bundled.drafts,
            answer: match sent.is_empty() {
                true => Answer::Plain,
                false => Answer::Declared(sent, false),
            },
        })
    }

    /// A migration's plan: its preflight as its author is shown it, the
    /// one section. Made, it appends what the preflight planned, refused
    /// where it is not lossless.
    fn migrating(
        &self,
        w: &mut Writer,
        mut m: Migration,
        when: When,
        against: Against<'_>,
    ) -> Result<Planned> {
        let author = self.authored(&w.ontology, &mut m)?;
        let view = self.lake.engine.view(None)?;
        // Planned, it decides its set changes too, at the lake's last time,
        // as the act does at the time it is made (062).
        let now = match when {
            When::Plan => w.last_known_at,
            When::Act => self.lake.clock(w),
        };
        let judged = (&m, author.as_ref(), None);
        let judging = self.judging(when);
        let preflight = self.preflight_plan(w, view.as_ref(), judged, (Some(now), judging))?;
        let report = self.shown(w, &m, preflight.report.clone())?;
        if let Some(id) = against.report {
            let reaches = BTreeSet::from([m.to.name.clone()]);
            stale_report(
                id,
                &report.report_id,
                Case::MigrationStale,
                self.lake,
                view.as_ref(),
                &reaches,
            )?;
        }
        // And each type whose references a re-key rewrites, as its author
        // is shown it (062).
        let sight = Sight::held(self.who, &w.ontology);
        let mut types = vec![report];
        types.extend(others_shown(&sight, preflight.others.clone()));
        let plan = plan_of(self.lake, w, (types, Vec::new()))?;
        if let Some(id) = against.plan {
            stale_plan(id, &plan, self.lake, view.as_ref())?;
        }
        let renamed = Self::known_renames(&sight, &w.ontology, &m);
        let nothing = unchanged(&w.ontology, &m, &preflight);
        // A plan of a lossy change tells it; any other refuses what its act
        // refuses, past `max_set_changes` too.
        let lossy = when == When::Plan && !preflight.report.lossless;
        let drafts = match lossy {
            true => Vec::new(),
            false => self.migration_drafts(w, m, preflight, now, 0)?,
        };
        drop(view);
        Ok(Planned {
            plan,
            drafts,
            nothing,
            answer: Answer::Migrated(renamed),
        })
    }

    /// A value type's migration's plan: its preflight as its author is
    /// shown it. Made, it appends what the preflight planned, refused while
    /// a stored value would not fit.
    fn migrating_value_type(
        &self,
        w: &mut Writer,
        m: ValueTypeMigration,
        when: When,
        against: Against<'_>,
    ) -> Result<Planned> {
        let view = self.lake.engine.view(None)?;
        let now = match when {
            When::Plan => w.last_known_at,
            When::Act => self.lake.clock(w),
        };
        let judging = self.judging(when);
        let preflight = self.preflight_value_type(w, view.as_ref(), &m, (Some(now), judging))?;
        if let Some(id) = against.report {
            let used = named_value(&preflight.report);
            stale_report(
                id,
                &preflight.report.report_id,
                Case::MigrationStale,
                self.lake,
                view.as_ref(),
                &used,
            )?;
        }
        self.renames_shown(&w.ontology, &m, &preflight.report)?;
        let report = self.shown_value_type(&w.ontology, preflight.report.clone());
        let plan = plan_of(self.lake, w, (Vec::new(), vec![report.clone()]))?;
        if let Some(id) = against.plan {
            stale_plan(id, &plan, self.lake, view.as_ref())?;
        }
        let drafts = match (when, report.fits) {
            (When::Plan, false) => Vec::new(),
            _ => {
                fits(report, true)?;
                self.value_type_drafts(w, m, preflight, now, 0)?
            }
        };
        drop(view);
        Ok(Planned {
            plan,
            nothing: drafts.is_empty(),
            drafts,
            answer: Answer::Plain,
        })
    }
}

/// The types a value type's report names: each field that uses it and
/// each constraint it would leave broken. A write to one reaches it
/// (099).
fn named_value(report: &ValueTypeReport) -> BTreeSet<TypeName> {
    let fields = report.fields.iter().map(|u| u.ty.clone());
    let breached = report.breaches.iter().map(|b| b.ty.clone());
    fields.chain(breached).collect()
}

/// The types a plan names: each section's, and a value type's the types
/// of every field that uses it. A write to one of these reaches it (099).
fn named(plan: &Plan) -> BTreeSet<TypeName> {
    let sections = plan.types.iter().map(|t| t.ty.clone());
    sections
        .chain(plan.value_types.iter().flat_map(named_value))
        .collect()
}

/// A change to records' plan id: its digest alone, over the plan as its
/// reader is shown it with `at` at `GENESIS` and its own id empty, and
/// over every selected key with the version read. It names no position,
/// since the selection in it is what a later write would move, so `stale`
/// compares it whole (081).
pub(super) fn records_id(plan: &Plan, selected: &[Record]) -> String {
    let plan = Plan {
        report_id: String::new(),
        at: Position::GENESIS,
        ..plan.clone()
    };
    let selection: Vec<(&RecordKey, Version)> =
        selected.iter().map(|r| (&r.key, r.version)).collect();
    lakelands_core::canonical::sha256_hex(&serde_json::json!({
        "plan": serde_json::to_value(&plan).expect("a plan serialises"),
        "selection": selection,
    }))
}

/// Refused `plan_stale` where a change to records is made against another
/// plan: `records_id` is a digest of the selection and carries no
/// position, so the id is compared whole (081). Every other plan is
/// `stale_plan`'s, compared by digest and reached by type (099).
pub(super) fn stale(id: &str, plan: &Plan) -> Result<()> {
    match id == plan.report_id {
        true => Ok(()),
        false => Err(Error::invalid(Case::PlanStale)),
    }
}

/// Refused `plan_stale` where a plan of declarations is made against
/// another, or against one a write past its `through` reaches: a record
/// of a type the plan names, found in the log index by type (099).
pub(super) fn stale_plan(
    id: &str,
    plan: &Plan,
    lake: &Lake,
    view: &dyn ProjectionView,
) -> Result<()> {
    stale_report(
        id,
        &plan.report_id,
        Case::PlanStale,
        lake,
        view,
        &named(plan),
    )
}

/// Refused `case` where a report is made against another, or against one
/// a write past its `through` reaches in `types` (099).
pub(super) fn stale_report(
    id: &str,
    made: &str,
    case: Case,
    lake: &Lake,
    view: &dyn ProjectionView,
    types: &BTreeSet<TypeName>,
) -> Result<()> {
    let stale = || Error::invalid(case.clone());
    let through = crate::writes::says(id, made).ok_or_else(stale)?;
    if crate::writes::reached_since(lake, view, through, types)? {
        return Err(stale());
    }
    Ok(())
}

/// A stored plan as `sight`'s principal is shown it (062), read at `view`:
/// a section of a type it is not shown is left out; a reference's count
/// is told to one who reads it and is shown its target, a constraint's
/// to one who reads every field it reads; a first key only where it is
/// answered. Its id is made again over what it is shown.
pub(crate) fn shown_plan(
    plan: &mut Plan,
    sight: &Sight<'_>,
    view: &dyn ProjectionView,
) -> Result<()> {
    // A change to records is its reader's own, made for it (081).
    if plan.records.is_some() {
        return Ok(());
    }
    plan.types.retain(|t| sight.ty(&t.ty).is_ok());
    for t in &mut plan.types {
        let decl = sight.ty(&t.ty)?;
        let target = |f: &FieldName| (decl.field(f))?.ty.target.clone();
        let shows = |f: &FieldName| target(f).is_some_and(|x| sight.ty(&x).is_ok());
        let reads = |f: &FieldName| sight.reads_from(&t.ty, f);
        t.unlive.retain(|u| reads(&u.field) && shows(&u.field));
        let told = |c: &ConstraintName| {
            let c = decl.constraints.iter().find(|x| &x.name == c);
            let e = c.and_then(|c| c.holds.typed().ok());
            e.is_some_and(|e| e.fields_read().iter().all(|f| reads(f)))
        };
        t.breaches.retain(|b| told(&b.constraint));
        let keys = (t.unlive.iter_mut().map(|u| &mut u.sample_keys))
            .chain(t.breaches.iter_mut().map(|b| &mut b.sample_keys));
        for keys in keys {
            let mut shown = Vec::new();
            for k in keys.drain(..) {
                if crate::reads::answered(view, sight, &t.ty, &k)? {
                    shown.push(k);
                }
            }
            *keys = shown;
        }
        t.more = (t.unlive.iter()).any(|u| u.records > u.sample_keys.len() as u64)
            || (t.breaches.iter()).any(|b| b.records > b.sample_keys.len() as u64);
    }
    plan.report_id = plan_id(plan);
    Ok(())
}
