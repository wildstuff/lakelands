//! The rules a type declares over the records that share a reference (124).
//!
//! A set rule is judged over a whole set: the live records of its type
//! whose `over` names one parent, read at the head with what the unit has
//! written laid over it. A unit judges each set it touched once, after its
//! last write and before its append, in the parent's key order; the first
//! that breaks refuses the unit. A member written, retired or moved touches
//! its set, a moved one both its old and its new; a parent written touches
//! its sets where the rule reads one of its fields. A parent retired or
//! missing has no set to judge. A member retired, moved away or taken back
//! by an act leaves its set; an erased one stays, its erased fields null.
//!
//! One who is not answered a member, or may not read a field the rule
//! reads of a member or of the parent, is not granted the unit, whether
//! the set would hold or not: what is judged tells no value it may not
//! read.

use std::collections::{BTreeMap, BTreeSet};

use lakelands_api::engine::{ProjectionView, Scan};
use lakelands_api::ontology::{StorageKind, TypeDecl};
use lakelands_api::write::RecordRef;
use lakelands_core::expr::aggregate::{Folds, GroupScope, Grouping, Row};
use lakelands_core::expr::eval::Result as Evaluated;
use lakelands_core::expr::{Scope, Val};

use super::*;
use crate::record::SetRule;

/// What a set rule reads: the set's aggregates, and the parent's fields
/// under its `over`.
struct SetScope<'a> {
    group: GroupScope<'a>,
    over: &'a FieldName,
    parent: &'a Row,
    parent_decl: Option<&'a TypeDecl>,
}

impl Scope for SetScope<'_> {
    fn kind(&self, path: &[FieldName]) -> Option<StorageKind> {
        match path {
            [over, field] if over == self.over => {
                lakelands_core::expr::eval::decl_kind(self.parent_decl, std::slice::from_ref(field))
            }
            _ => self.group.kind(path),
        }
    }

    fn value(&self, path: &[FieldName]) -> Option<Value> {
        match path {
            [over, field] if over == self.over => {
                self.parent.get(field).filter(|v| !v.is_null()).cloned()
            }
            _ => self.group.value(path),
        }
    }

    fn now(&self) -> Timestamp {
        self.group.now
    }

    fn setting(&self, key: &str) -> Option<Value> {
        self.group.setting(key)
    }

    fn aggregate(
        &self,
        func: lakelands_api::expr::Func,
        args: &[lakelands_api::expr::Expr],
    ) -> Option<Evaluated<Val>> {
        self.group.aggregate(func, args)
    }
}

/// The first group of the set of `parent` that breaks `rule`, the group's
/// value (null for the null group) where the rule is `each`; `Some(None)`
/// where a rule over the whole set breaks, `None` where it holds. A set
/// with no member has no group to judge under `each` (127).
pub(crate) fn set_broken<'r>(
    rule: &SetRule,
    members: impl IntoIterator<Item = &'r StoredRecord>,
    parent: &StoredRecord,
    (settings, now): (&BTreeMap<String, Value>, Timestamp),
    (member, parent_decl): (Option<&TypeDecl>, Option<&TypeDecl>),
) -> Option<Option<Value>> {
    let measures = [(FieldName::from("holds"), rule.holds.clone())];
    let keys = rule.each.iter().map(|e| (e.clone(), None)).collect();
    let mut grouping = Grouping::new(keys, &measures, now).over(member);
    for m in members {
        grouping.add_under(
            (&m.fields, Some(&m.meta)),
            Some(settings),
            Some((&rule.over, &parent.fields, parent_decl)),
        );
    }
    let mut groups = grouping.groups();
    if rule.each.is_none() {
        groups.truncate(1);
        if groups.is_empty() {
            groups.push((Row::new(), Folds::default()));
        }
    }
    let none = Row::new();
    for (by, folds) in groups {
        let scope = SetScope {
            group: GroupScope {
                folds: &folds,
                by: &by,
                earlier: &none,
                settings: Some(settings),
                now,
            },
            over: &rule.over,
            parent: &parent.fields,
            parent_decl,
        };
        if !expr::holds(&rule.holds, &scope).unwrap_or(false) {
            return Some(
                rule.each
                    .as_ref()
                    .map(|e| by.get(e).cloned().unwrap_or(Value::Null)),
            );
        }
    }
    None
}

/// The key a member's `over` names, where it names one.
pub(crate) fn parent_of(rule: &SetRule, r: &StoredRecord) -> Option<RecordKey> {
    r.fields
        .get(&rule.over)
        .and_then(Value::as_str)
        .map(RecordKey::from)
}

/// The type a set rule's `over` references.
fn parent_type(decl: &TypeDecl, rule: &SetRule) -> Option<TypeName> {
    decl.field(&rule.over)?.ty.target.clone()
}

impl Asked<'_> {
    /// The sets of stored `keys` of `ty` judged as a write that leaves
    /// them as they stand would judge them, over the head and under the
    /// rules the caller is shown; a judge of stored keys appends nothing
    /// (124).
    pub(crate) fn judge_stored_sets(self, ty: &TypeName, keys: &[RecordKey]) -> Result<()> {
        check_context(self.lake, self.context, self.who)?;
        let view = self.lake.engine.view(None)?;
        let w = self.lake.reading(view.as_ref())?;
        let mut d = self.decide(&w, view.as_ref(), w.last_known_at, 0);
        for (i, key) in keys.iter().enumerate() {
            if let Some(r) = d.pending.record(view.as_ref(), ty, key)? {
                d.pending.step = i;
                d.pending.put((ty.clone(), key.clone()), Some(r));
            }
        }
        d.sets_hold()
    }
}

/// A set a unit touched: its parent's type and key, then its members'
/// type and the rule's place among the type's set rules. Ordered so, the
/// first broken is the first parent in key order.
type Touched = (TypeName, RecordKey, TypeName, usize);

impl Decide<'_> {
    /// Each set the unit touched holds its rule: the first that does not
    /// refuses it. What the unit wrote is forgotten, so the next unit of a
    /// batch judges its own.
    pub(crate) fn sets_hold(&mut self) -> Result<()> {
        match self.sets_broken()? {
            Some((_, e)) => Err(e),
            None => Ok(()),
        }
    }

    /// The first set the unit touched that breaks its rule, with the step
    /// of the unit's last write that touched it.
    pub(crate) fn sets_broken(&mut self) -> Result<Option<(usize, Error)>> {
        let changed = self.pending.take_changed();
        // A move a constraint of another type reads through a reference
        // is judged once the unit is written (128).
        if let Some(broken) = self.steps_broken(&changed)? {
            return Ok(Some(broken));
        }
        if let Some(broken) = self.uniques_broken(&changed)? {
            return Ok(Some(broken));
        }
        if changed.is_empty() || !self.declares_sets() {
            return Ok(None);
        }
        let view = self.at.view();
        let mut touched: BTreeMap<Touched, usize> = BTreeMap::new();
        for ((ty, key), (prior, step)) in &changed {
            let Some(e) = self.ontology.types.get(ty.as_str()) else {
                continue;
            };
            let plan = self.plans.get(self.ontology, &e.decl);
            if !plan.sets.is_empty() {
                let now = self.pending.record(view, ty, key)?;
                let before = match prior {
                    Some(p) => Some(p.clone()),
                    None => self.pending.head(view, ty, key)?,
                };
                for (i, rule) in plan.sets.iter().enumerate() {
                    if !self.judges(rule) {
                        continue;
                    }
                    let Some(pty) = parent_type(&e.decl, rule) else {
                        continue;
                    };
                    let parents = [&now, &before].into_iter().flatten();
                    for parent in parents.filter_map(|r| parent_of(rule, r)) {
                        let at = (pty.clone(), parent, ty.clone(), i);
                        let s = touched.entry(at).or_insert(*step);
                        *s = (*s).max(*step);
                    }
                }
            }
            // A parent written touches the sets whose rule reads it.
            for (mty, i) in self.sets_over(ty) {
                let at = (ty.clone(), key.clone(), mty, i);
                let s = touched.entry(at).or_insert(*step);
                *s = (*s).max(*step);
            }
        }
        for ((pty, pkey, mty, i), step) in touched {
            let Some(e) = self.ontology.types.get(mty.as_str()) else {
                continue;
            };
            let plan = self.plans.get(self.ontology, &e.decl);
            let rule = &plan.sets[i];
            let Some(parent) = self.pending.record(view, &pty, &pkey)? else {
                continue;
            };
            if parent.retired {
                continue;
            }
            let members = self.set_of(&e.decl, rule, &pkey)?;
            self.set_granted(&e.decl, rule, &parent, &members)?;
            let at = (self.at.settings, self.at.now);
            let decls = (
                Some(&e.decl),
                self.ontology.types.get(pty.as_str()).map(|p| &p.decl),
            );
            if let Some(group) = set_broken(rule, &members, &parent, at, decls) {
                let case = Case::SetRuleBroken {
                    constraint: rule.decl.name.clone(),
                    ty: mty,
                    parent: Box::new(RecordRef { ty: pty, key: pkey }),
                    each: rule.each.clone().map(Box::new),
                    group: group.map(|g| lakelands_api::error::Group(Box::new(g))),
                };
                return Ok(Some((step, Error::constraint(None, case))));
            }
        }
        Ok(None)
    }

    /// A source's record outside a call written all or nothing is refused
    /// where its type has a set rule that refuses at ingest, or is the
    /// parent type of one: a parent's write touches its set, and the set
    /// is judged only over the whole call (124).
    pub(crate) fn whole_call(&self, decl: &TypeDecl) -> Result<()> {
        let refuses = |c: &ConstraintDecl| c.over.is_some() && c.at_ingest.refuses();
        let own = decl.constraints.iter().find(|c| refuses(c));
        let parent = |t: &TypeDecl, c: &ConstraintDecl| {
            let field = c.over.as_ref().and_then(|f| t.field(f));
            refuses(c) && field.and_then(|f| f.ty.target.as_ref()) == Some(&decl.name)
        };
        let found = own.or_else(|| {
            let mut types = self.ontology.types.values();
            types.find_map(|e| e.decl.constraints.iter().find(|c| parent(&e.decl, c)))
        });
        match found {
            None => Ok(()),
            Some(c) => Err(Error::constraint(
                None,
                Case::SetRuleNeedsWholeCall {
                    constraint: c.name.clone(),
                },
            )),
        }
    }

    /// Whether any type of the ontology declares a set rule.
    fn declares_sets(&self) -> bool {
        let over = |c: &ConstraintDecl| c.over.is_some();
        (self.ontology.types.values()).any(|e| e.decl.constraints.iter().any(over))
    }

    /// Whether the unit judges `rule`: a source's window does not judge
    /// one that admits at ingest.
    fn judges(&self, rule: &SetRule) -> bool {
        !matches!(self.door, Door::Source) || rule.decl.at_ingest.refuses()
    }

    /// The set rules over `parent` that read one of its fields, each as
    /// its members' type and its place among that type's set rules.
    fn sets_over(&self, parent: &TypeName) -> Vec<(TypeName, usize)> {
        let mut over = Vec::new();
        for e in self.ontology.types.values() {
            let declares = e.decl.constraints.iter().any(|c| c.over.is_some());
            if !declares {
                continue;
            }
            let plan = self.plans.get(self.ontology, &e.decl);
            for (i, rule) in plan.sets.iter().enumerate() {
                let reads = !rule.parent.is_empty() && self.judges(rule);
                if reads && parent_type(&e.decl, rule).as_ref() == Some(parent) {
                    over.push((e.decl.name.clone(), i));
                }
            }
        }
        over
    }

    /// The set of `parent` under `rule`: the live records of `decl` whose
    /// `over` names it, at the head with what this append wrote laid over
    /// it.
    pub(crate) fn set_of(
        &self,
        decl: &TypeDecl,
        rule: &SetRule,
        parent: &RecordKey,
    ) -> Result<Vec<StoredRecord>> {
        let named = Value::from(parent.as_str());
        let p = &self.pending;
        let ty = &decl.name;
        let mut set: Vec<StoredRecord> = (p.of_type(ty))
            .filter(|r| !r.retired && r.fields.get(&rule.over) == Some(&named))
            .cloned()
            .collect();
        let scan = Scan {
            equal: vec![(rule.over.clone(), named)],
            ..crate::lake::every(false)
        };
        let head = self.at.view().scan(ty, &scan)?.into_iter();
        let unheld =
            |r: &StoredRecord| !r.retired && !p.holds(ty, &r.key) && !p.left_earlier(ty, &r.key);
        set.extend(head.filter(unheld));
        set.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(set)
    }

    /// Whether the unit may judge the set: every member answered, and the
    /// fields the rule reads of the members and of the parent readable and
    /// not lowered, in each sight the judgement is made in.
    fn set_granted(
        &self,
        decl: &TypeDecl,
        rule: &SetRule,
        parent: &StoredRecord,
        members: &[StoredRecord],
    ) -> Result<()> {
        let pdecl = self.ontology.types.get(parent.ty.as_str()).map(|e| &e.decl);
        let Some(pdecl) = pdecl else {
            return granted(false);
        };
        let reads = |s: &Sight<'_>, d: &TypeDecl, f: &FieldName| {
            (d.fields.iter()).any(|x| &x.name == f && s.field_access(d, x).reads())
        };
        let own = rule.members.iter().filter(|f| **f != rule.over);
        let own: Vec<&FieldName> = own.filter(|f| decl.field(f).is_some()).collect();
        for s in self.at.sights() {
            granted(own.iter().all(|f| reads(s, decl, f)))?;
            granted(rule.parent.iter().all(|f| reads(s, pdecl, f)))?;
            let low = s.lowered(&pdecl.name, &parent.fields);
            granted(rule.parent.iter().all(|f| !low.contains_key(f)))?;
            for m in members {
                granted(s.answers(&decl.name, m))?;
                let low = s.lowered(&decl.name, &m.fields);
                granted(own.iter().all(|f| !low.contains_key(*f)))?;
            }
        }
        Ok(())
    }
}

/// What an act that never refuses, taking back part of a source (065) or
/// erasing values (115), leaves of the records it changes: what stays of
/// each, `None` for one it retires.
pub(crate) type Left = BTreeMap<(TypeName, RecordKey), Option<StoredRecord>>;

/// The set rules `left` leaves breaking, each listed with the parents
/// whose set breaks it, the first five keys in key order: the sets of a
/// changed member's parent before the act and after it, and of a changed
/// parent where the rule reads its fields, read at the head with `left`
/// laid over it. Nothing is refused: the act lists them.
pub(crate) fn left_breaking(
    w: &Writer,
    view: &dyn ProjectionView,
    left: &Left,
) -> Result<Vec<lakelands_api::write::Breach>> {
    let o = &w.ontology;
    // Each set rule of the lake: its type, its place and its parent's type.
    let mut rules = Vec::new();
    for e in o.types.values() {
        let plan = w.plans.get(o, &e.decl);
        for (i, rule) in plan.sets.iter().enumerate() {
            if let Some(pty) = parent_type(&e.decl, rule) {
                rules.push((e.decl.name.clone(), i, pty, plan.clone()));
            }
        }
    }
    let mut touched: BTreeMap<(TypeName, usize), BTreeSet<RecordKey>> = BTreeMap::new();
    for ((ty, key), now) in left {
        // The head's version is read only of a member of a set rule: an act
        // runs this in its walk, and a read of every record it changes adds
        // a round trip each on an engine behind a network (099).
        let was = match rules.iter().any(|(mty, ..)| mty == ty) {
            true => view.get(ty, key)?,
            false => None,
        };
        for (mty, i, pty, plan) in &rules {
            let rule = &plan.sets[*i];
            let parents = touched.entry((mty.clone(), *i)).or_default();
            if mty == ty {
                let named = [was.as_ref(), now.as_ref()].into_iter().flatten();
                parents.extend(named.filter_map(|r| parent_of(rule, r)));
            }
            if pty == ty && !rule.parent.is_empty() {
                parents.insert(key.clone());
            }
        }
    }
    let mut breaches = Vec::new();
    for (ty, i, pty, plan) in &rules {
        let rule = &plan.sets[*i];
        let Some(parents) = touched.remove(&(ty.clone(), *i)) else {
            continue;
        };
        let (mut records, mut sample_keys, mut groups) = (0u64, Vec::new(), Vec::new());
        for key in parents {
            let parent = match left.get(&(pty.clone(), key.clone())) {
                Some(now) => now.clone(),
                None => view.get(pty, &key)?,
            };
            let Some(parent) = parent.filter(|p| !p.retired) else {
                continue;
            };
            let named = Value::from(key.as_str());
            let scan = Scan {
                equal: vec![(rule.over.clone(), named.clone())],
                ..crate::lake::every(false)
            };
            let head = view.scan(ty, &scan)?.into_iter();
            let mut set: Vec<StoredRecord> = head
                .filter(|r| !left.contains_key(&(ty.clone(), r.key.clone())))
                .collect();
            let laid = left
                .iter()
                .filter(|((t, _), _)| t == ty)
                .filter_map(|(_, r)| r.as_ref());
            set.extend(
                laid.filter(|r| r.fields.get(&rule.over) == Some(&named))
                    .cloned(),
            );
            set.retain(|r| !r.retired);
            let at = (&w.settings, w.last_known_at);
            let decls = (
                o.types.get(ty.as_str()).map(|e| &e.decl),
                o.types.get(pty.as_str()).map(|e| &e.decl),
            );
            let Some(group) = set_broken(rule, &set, &parent, at, decls) else {
                continue;
            };
            records += 1;
            if sample_keys.len() < 5 {
                sample_keys.push(key);
                groups.extend(group);
            }
        }
        if records > 0 {
            breaches.push(lakelands_api::write::Breach {
                ty: ty.clone(),
                constraint: rule.decl.name.clone(),
                records,
                sample_keys,
                groups,
                field: None,
            });
        }
    }
    breaches.extend(steps_left(w, view, left)?);
    Ok(breaches)
}

/// The constraints `left` leaves breaking through a reference (128): of
/// each insert-only record the act changes, the live records of other
/// types whose constraint reads a field it moves, judged with what they
/// read one step through a reference read at the head with `left` laid
/// over it, a record the act removes read as not there. Each breaking
/// constraint is listed with the count and the first five keys in key
/// order. Nothing is refused: the act lists them.
pub(crate) fn steps_left(
    w: &Writer,
    view: &dyn ProjectionView,
    left: &Left,
) -> Result<Vec<lakelands_api::write::Breach>> {
    let o = &w.ontology;
    let mut broken: BTreeMap<(TypeName, usize), BTreeSet<RecordKey>> = BTreeMap::new();
    // A record a purge took reads as not there; a failed read fails the act.
    let gone = |x: &StoredRecord| crate::purge::purged_away(view, x);
    for ((ty, key), now) in left {
        if !o.types.get(ty.as_str()).is_some_and(|e| e.decl.insert_only) {
            continue;
        }
        let mut was = None;
        for e in o.types.values() {
            let on = &e.decl;
            let plan = w.plans.get(o, on);
            for (i, c) in plan.constraints.iter().enumerate() {
                let steps = c.holds.steps();
                let refs: BTreeSet<&FieldName> = steps
                    .iter()
                    .filter_map(|(r, _)| on.field(r))
                    .filter(|d| d.ty.target.as_ref() == Some(ty))
                    .map(|d| &d.name)
                    .collect();
                if refs.is_empty() {
                    continue;
                }
                if was.is_none() {
                    was = Some(view.get(ty, key)?);
                }
                let Some(Some(before)) = &was else { continue };
                let after = now.as_ref().map(|n| &n.fields);
                let moved = steps.iter().any(|(r, f)| {
                    refs.contains(r) && before.fields.get(f) != after.and_then(|a| a.get(f))
                });
                if !moved {
                    continue;
                }
                let named = Value::from(key.as_str());
                let mut referrers: BTreeMap<RecordKey, StoredRecord> = BTreeMap::new();
                for r in &refs {
                    let scan = Scan {
                        equal: vec![((*r).clone(), named.clone())],
                        ..crate::lake::every(false)
                    };
                    for rec in view.scan(&on.name, &scan)? {
                        if !left.contains_key(&(on.name.clone(), rec.key.clone())) {
                            referrers.insert(rec.key.clone(), rec);
                        }
                    }
                    let laid = left
                        .iter()
                        .filter(|((t, _), _)| t == &on.name)
                        .filter_map(|(_, x)| x.as_ref())
                        .filter(|x| x.fields.get(*r) == Some(&named));
                    referrers.extend(laid.map(|x| (x.key.clone(), x.clone())));
                }
                for rec in referrers.into_values().filter(|x| !x.retired) {
                    let mut read = across::Steps::new();
                    for (r, f) in c.holds.steps() {
                        let k = rec
                            .fields
                            .get(&r)
                            .and_then(Value::as_str)
                            .map(RecordKey::from);
                        let t = on.field(&r).and_then(|d| d.ty.target.clone());
                        let found = match (t, k) {
                            (Some(t), Some(k)) => match left.get(&(t.clone(), k.clone())) {
                                Some(x) => x.clone(),
                                None => match view.get(&t, &k)? {
                                    Some(x) if x.retired && gone(&x)? => None,
                                    x => x,
                                },
                            },
                            _ => None,
                        };
                        let v = found.and_then(|x| x.fields.get(&f).cloned());
                        read.insert((r, f), v.filter(|v| !v.is_null()));
                    }
                    let inner = WriteScope {
                        after: &rec.fields,
                        before: Some(&rec.fields),
                        retiring: false,
                        meta: Some(&rec.meta),
                        settings: Some(&w.settings),
                        preceding: None,
                        paired: None,
                        now: w.last_known_at,
                        decl: w.ontology.ty(&rec.ty).ok(),
                    };
                    let scope = across::Stepped {
                        inner,
                        steps: &read,
                    };
                    if !expr::holds(&c.holds, &scope).unwrap_or(false) {
                        broken
                            .entry((on.name.clone(), i))
                            .or_default()
                            .insert(rec.key);
                    }
                }
            }
        }
    }
    let mut breaches = Vec::new();
    for ((ty, i), keys) in broken {
        let Some(e) = o.types.get(ty.as_str()) else {
            continue;
        };
        let plan = w.plans.get(o, &e.decl);
        breaches.push(lakelands_api::write::Breach {
            ty,
            constraint: plan.constraints[i].decl.name.clone(),
            records: keys.len() as u64,
            sample_keys: keys.into_iter().take(5).collect(),
            groups: Vec::new(),
            field: None,
        });
    }
    Ok(breaches)
}

/// Whether the principal of `s` is told `b`: a breach of a constraint that
/// reads through a reference only where it reads every field the
/// constraint reads, on both types (128); any other as before.
pub(crate) fn breach_told(s: &Sight<'_>, b: &lakelands_api::write::Breach) -> bool {
    let Ok(on) = s.ty(&b.ty) else { return false };
    let c = on.constraints.iter().find(|c| c.name == b.constraint);
    match c.and_then(|c| c.holds.parsed().ok()) {
        Some(e) if !e.steps().is_empty() => s.reads_stepping(on, &e),
        _ => true,
    }
}

#[cfg(test)]
mod tests;
