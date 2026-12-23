//! Aging: on a date, move a field of the records of a type from one value
//! to another where a condition holds
//! (`docs/decisions/036-aging-runs-by-date-once.md`).
//!
//! A rule is a `sys.aging_rule` record, checked by [`check`] when it is
//! written and again when it runs: the type or its field may have changed
//! since, or a rule written before its condition was held to read no
//! setting kept for a type or a source may read one, and a rule that no
//! longer fits is skipped with the reason, never run half. Its author's
//! rights are checked once, when it is written ([`check_authority`]); the
//! run carries them. [`run`] holds the writer's lock for the whole date and reads
//! every live record of a rule's type at the head, restricted ones
//! included: aging is the host's maintenance, not a principal's read.
//!
//! Each move is an ordinary record write, planned as `upsert` plans one,
//! written by the system with the rule as its procedure and the id of
//! `docs/log-format.md` §3; triggers and object sets react in the same
//! append. A move whose id is already in the lake is not made again, so
//! aging a date twice writes it once. A condition that cannot be evaluated
//! for a record, or a move the store would refuse for it, leaves the record
//! as it is. A move a constraint refuses, or one that sets off more across
//! an edge than the lake's `max_set_changes`, is counted as refused and
//! listed with the record's key and the refusal ([`refuse`]); a condition
//! that cannot be evaluated, and every other refused move, is counted as a
//! failed guard.

use std::collections::BTreeMap;

use lakelands_api::error::{Case, Naming, Place as ErrorPlace, Said};
use lakelands_api::event::Procedure;
use lakelands_api::expr::{Condition, Expr};
use lakelands_api::ontology::Authority;
use lakelands_api::principal::{WriteContext, WriteOrigin};
use lakelands_api::record::Origin;
use lakelands_api::write::{AGE_REFUSALS_SHOWN, AgeReport, RefusedMove, RuleRun};
use lakelands_api::{
    Error, FieldName, Patch, Position, RecordKey, Refusal, Result, Timestamp, TypeName, Value,
};
use lakelands_core::derive;
use lakelands_core::expr::{self, Place, RecordScope};
use lakelands_core::sight::{Door, Sight};
use lakelands_core::{canonical, names};

use crate::declare;
use crate::exec::Turn;
use crate::lake::{AGING_RULE_TYPE, every};
use crate::log;
use crate::ontology::Ontology;
use crate::writes::{self, Call, Envelope};

const MICROS_PER_DAY: i64 = 86_400 * 1_000_000;

/// A rule that fits the lake's shape: what it moves, and when.
pub struct Rule {
    /// The type it ages.
    pub on: TypeName,
    /// The field it moves.
    pub field: FieldName,
    /// The value that ages, as the field holds it.
    pub from: Value,
    /// The value it becomes.
    pub to: Value,
    /// The condition, over the record's fields.
    pub when: Expr,
}

/// The rule field at fault, and why.
type Fault = (FieldName, Box<Said>);

/// Refuse a new or changed `when` that compares a text field with a number,
/// an instant, a duration or a yes/no; the one the rule as `held` compares
/// stands, and is not asked of a stored rule where it runs.
pub(crate) fn text_compared(
    ontology: &Ontology,
    held: Option<&BTreeMap<FieldName, Value>>,
    rule: &Rule,
) -> Result<()> {
    let found = |rule: &Rule| {
        let when = Condition::Expr(rule.when.clone());
        let ty = ontology.ty(&rule.on).ok();
        ty.map_or_else(Vec::new, |t| declare::over_records(ontology, t, &when))
    };
    let old = held.and_then(|h| check(ontology, h).ok());
    let old = old.as_ref().map_or_else(Vec::new, found);
    match found(rule).into_iter().find(|c| !old.contains(c)) {
        Some(why) => Err(Error::invalid_at(&"when".into(), why)),
        None => Ok(()),
    }
}

/// Check a rule's fields against the ontology: the rule, or its fault.
pub fn check(
    ontology: &Ontology,
    fields: &BTreeMap<FieldName, Value>,
) -> std::result::Result<Rule, Fault> {
    let wrong = |member: &str, case: Case| -> Fault { (member.into(), Box::new(case.into())) };
    let text = |member: &str| -> std::result::Result<String, Fault> {
        match fields.get(member) {
            Some(Value::String(s)) => Ok(s.clone()),
            _ => Err(wrong(
                member,
                Case::AgingNotText {
                    member: member.into(),
                },
            )),
        }
    };
    let name = text("name")?;
    if let Some(c) = names::fault(Naming::AgingRule, &name) {
        return Err(wrong("name", c));
    }
    let on = TypeName::from(text("on")?.as_str());
    let ty = on.clone();
    if on.as_str().starts_with("sys.") {
        return Err(wrong("on", Case::AgingSystemType { ty }));
    }
    let Ok(decl) = ontology.ty(&on) else {
        return Err(wrong("on", Case::Undeclared { ty }));
    };
    if decl.view.is_some() {
        return Err(wrong("on", Case::IsAView { ty }));
    }
    let field = FieldName::from(text("field")?.as_str());
    let Some(f) = decl.field(&field) else {
        return Err(wrong("field", Case::UnknownField { ty, field }));
    };
    if !matches!(
        f.authority,
        Authority::Authored | Authority::Shared | Authority::Verb
    ) {
        return Err(wrong("field", Case::AgingAuthority { ty, field }));
    }
    if decl.key.contains(&field) {
        return Err(wrong("field", Case::AgingKey { ty, field }));
    }
    let value = |member: &str| -> std::result::Result<Value, Fault> {
        let Some(v) = fields.get(member).filter(|v| !v.is_null()) else {
            return Err(wrong(
                member,
                Case::AgingNoValue {
                    member: member.into(),
                },
            ));
        };
        let patch: Patch = [(field.clone(), v.clone())].into();
        let checked = writes::check_values(ontology, decl, &patch, &decl.fields).map_err(|e| {
            let (ty, field, cause) = (on.clone(), field.clone(), Box::new(e));
            wrong(member, Case::AgingNotAValue { ty, field, cause })
        })?;
        Ok(checked[&field].clone())
    };
    let from = value("from")?;
    let to = value("to")?;
    if canonical::to_vec(&from) == canonical::to_vec(&to) {
        return Err(wrong("to", Case::AgingSameValue));
    }
    let when = text("when")?;
    let when = declare::condition(&Condition::Text(when), Place::Record, &[]).map_err(|e| {
        let said = e.case().cloned().expect("a condition's refusal");
        ("when".into(), Box::new(said))
    })?;
    // The run reads a setting as the lake holds it, for every reader: one
    // kept for a type or a source is not told to all of them (063).
    let mut keys = std::collections::BTreeSet::new();
    derive::settings(&when, &mut keys);
    let scoped =
        |k: &String| matches!(lakelands_api::settings::lake_setting(k), Some((_, Some(_))));
    if let Some(key) = keys.into_iter().find(scoped) {
        return Err(wrong("when", Case::AgingScopedSetting { key }));
    }
    Ok(Rule {
        on,
        field,
        from,
        to,
        when,
    })
}

/// Refuse a rule its author could not have made by hand: the run moves
/// `field` as the system, so the author must hold write on it; and `when`
/// decides, record by record, whether a field is moved, so every field it
/// reads is probed and needs the author's right to read it
/// (`docs/decisions/024-probing-a-field-needs-the-right-to-read-it.md`).
/// Refused as not granted, naming the field of `on`.
pub fn check_authority(sees: &Sight, ontology: &Ontology, rule: &Rule) -> Result<()> {
    let decl = ontology.ty(&rule.on)?;
    // A rule moves every owner's records: never one a holder of `only` or
    // `writes_only` writes (051, 006).
    crate::writes::granted(!sees.only_holder(decl) && !sees.write_holder(decl))?;
    let patch: Patch = [(rule.field.clone(), rule.to.clone())].into();
    sees.check_write(decl, (Door::Verb, None), &patch)?;
    sees.check_probe(decl, derive::reads(&rule.when).iter())
}

/// Counts a move the lake refused in `ran`, and lists it while the list
/// is short of [`AGE_REFUSALS_SHOWN`].
fn refuse(ran: &mut RuleRun, key: &RecordKey, why: Refusal) {
    ran.refused += 1;
    if ran.refusals.len() < AGE_REFUSALS_SHOWN {
        let key = key.clone();
        ran.refusals.push(RefusedMove { key, why });
    }
}

/// Run every live rule once for `today`, in rule-name order, one append
/// per rule that moves anything.
pub fn run(lake: &Turn<'_>, today: Timestamp) -> Result<AgeReport> {
    // `today` is a date: a time other than UTC midnight is refused.
    if today.0.rem_euclid(MICROS_PER_DAY) != 0 {
        let case = Case::AgingNotADate { today };
        return Err(Error::invalid_at(&"today".into(), case));
    }
    let system = lake.system("lakelands");
    let call = Call {
        lake,
        who: &system,
        context: WriteContext {
            cause: None,
            origin: WriteOrigin::Scheduled,
            depth: 0,
            on_behalf_of: None,
            occasion: None,
            asked_through: None,
        },
        followed: None,
        shown: None,
    };
    let all = every(false);
    let mut w = lake.for_write()?;
    let mut rules = lake
        .engine
        .view(None)?
        .scan(&TypeName::from(AGING_RULE_TYPE), &all)?;
    rules.sort_by(|a, b| a.key.as_str().cmp(b.key.as_str()));
    let mut report = AgeReport {
        date: today,
        rules: Vec::new(),
        transitions: 0,
        failed_guards: 0,
        refused: 0,
        position: Position::GENESIS,
    };
    for r in rules {
        let mut ran = RuleRun {
            rule: r.key.to_string(),
            version: r.version,
            moved: 0,
            failed_guards: 0,
            refused: 0,
            refusals: Vec::new(),
            skipped: None,
        };
        let rule = match check(&w.ontology, &r.fields) {
            Ok(rule) => rule,
            Err((field, why)) => {
                let why = why.within(ErrorPlace::Field { name: field });
                ran.skipped = Some(why.to_string());
                report.rules.push(ran);
                continue;
            }
        };
        let procedure = Procedure {
            name: format!("aging:{}", ran.rule),
            version: r.version.0.to_string(),
        };
        let view = lake.engine.view(None)?;
        let now = lake.clock(&mut w);
        let from = canonical::to_vec(&rule.from);
        let mut d = call.decide(&w, view.as_ref(), now, 0);
        // A rule writes as declared: a `verb` field too (lakelands#1130).
        d.door = Door::Verb;
        d.envelope = Envelope {
            procedure: Some(procedure),
            ..Envelope::of(Origin::System)
        };
        let mut drafts = Vec::new();
        for record in view.scan(&rule.on, &all)? {
            if record.fields.get(&rule.field).map(canonical::to_vec) != Some(from.clone()) {
                continue;
            }
            let scope = Dated(RecordScope {
                fields: &record.fields,
                meta: Some(&record.meta),
                settings: Some(&w.settings),
                now: today,
                decl: w.ontology.ty(&rule.on).ok(),
            });
            match expr::holds(&rule.when, &scope) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(_) => {
                    ran.failed_guards += 1;
                    continue;
                }
            }
            let id = log::aging_id(&ran.rule, &rule.on, &record.key, today);
            if view.applied(&id)?.is_some() {
                continue;
            }
            d.envelope.id = Some(id);
            let patch: Patch = [(rule.field.clone(), rule.to.clone())].into();
            // An outage is never a guard that failed: it ends the run, as
            // any read's outage does (lakelands#927, lakelands#950).
            let plan = match d.record(&rule.on, &record.key, &patch, None, None) {
                Ok(plan) => plan,
                Err(e @ Error::Unavailable { .. }) => return Err(e),
                // A constraint the move breaks: the condition held, the
                // rule of the type did not (lakelands#1182).
                Err(Error::Refused {
                    reason: why @ Refusal::Constraint(_),
                    ..
                }) if matches!(
                    why.said().map(|s| &s.case),
                    Some(Case::ConstraintBroken { .. })
                ) =>
                {
                    refuse(&mut ran, &record.key, why);
                    continue;
                }
                Err(_) => {
                    ran.failed_guards += 1;
                    continue;
                }
            };
            // A move that sets off more across an edge than the lake's
            // `max_set_changes` is one the store refuses (055, extended).
            match d.planned(plan) {
                Ok(plan) => drafts.extend(plan.drafts),
                Err(Error::Refused {
                    reason: why @ Refusal::TooLarge { .. },
                    ..
                }) => {
                    refuse(&mut ran, &record.key, why);
                    continue;
                }
                Err(e) => return Err(e),
            }
            ran.moved += 1;
        }
        drop(view);
        if !drafts.is_empty() {
            lake.append(&mut w, drafts)?;
        }
        report.transitions += ran.moved;
        report.failed_guards += ran.failed_guards;
        report.refused += ran.refused;
        report.rules.push(ran);
    }
    report.position = w.tip.as_ref().map_or(Position::GENESIS, |t| t.0);
    Ok(report)
}

/// A rule's condition, read for the date the run ages for: `today()` is
/// that date as given, already the lake's calendar day, and is not cut in
/// its zone again (101).
struct Dated<'a>(RecordScope<'a>);

impl expr::Scope for Dated<'_> {
    fn kind(&self, path: &[FieldName]) -> Option<lakelands_api::ontology::StorageKind> {
        self.0.kind(path)
    }

    fn value(&self, path: &[FieldName]) -> Option<Value> {
        self.0.value(path)
    }

    fn meta(&self, field: &FieldName) -> Option<lakelands_api::FieldMeta> {
        self.0.meta(field)
    }

    fn setting(&self, key: &str) -> Option<Value> {
        self.0.setting(key)
    }

    fn now(&self) -> Timestamp {
        self.0.now
    }

    fn today(&self) -> Timestamp {
        self.0.now
    }
}
