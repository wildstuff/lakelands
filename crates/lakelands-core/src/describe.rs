//! `describe`, assembled: the lake's declarations as one principal may see
//! them, on the six axes of `lakelands_api::describe` — structure, access,
//! rights, actions, lineage, lifecycle.
//!
//! The answer is built from the same rules that gate reads and writes
//! (`crate::rights`), so `describe` never promises access a read or a
//! write would then refuse, and the tools generated from it
//! (`lakelands_api::tools::tools`) never offer a door that is shut. What a
//! principal holds no grant for is absent, not listed as forbidden.
//!
//! A declaration beside the types — a function, a trigger, an object set,
//! a type's view — is answered whole, and only to a principal who reads
//! every field it names or holds the `schema` grant. A condition says
//! what its fields are compared with and a function's inputs say what is
//! computed from them; a principal who may not read those fields learns
//! neither. A field's own `function` still names its function.
//!
//! A value type is answered whole, and only to a principal shown a field
//! that uses it, where `describe` shows that field (a masked one too, whose
//! shape names it), or who holds `schema` (lakelands#1088). Its `one_of`
//! and `constraint` say what those fields' values may be.

use lakelands_api::describe::{
    ExecutorDescription, FieldDescription, LakeDescription, LakeRights, TypeAccess,
    TypeDescription, TypeLifecycle, TypeLineage, TypeRights, VerbDescription,
};
use lakelands_api::engine::Declared;
use lakelands_api::expr::{Condition, Expr};
use lakelands_api::ontology::{
    Authority, ConstraintDecl, Derived, FieldDecl, RelationDecl, Risk, TypeDecl, ValueTypeDecl,
    VerbDecl, VerbEffect, ViewDecl,
};
use lakelands_api::write::{Declaration, FunctionDecl, SettingDecl};
use lakelands_api::{Access, FieldName, LakeId, Principal, TypeName, ValueTypeName};

use std::collections::BTreeSet;

use crate::derive;
use crate::rights::{field_access, granted_access, type_access};
use crate::sight::Sight;

impl Sight<'_> {
    /// The lake as its principal may see it.
    pub fn describe(&self, lake: &LakeId) -> LakeDescription {
        let (declared, who) = (self.force.declared(), self.who());
        let writing = self.writing();
        let types = each(&declared, |d| match &d.declaration {
            Declaration::Type(t) => {
                self.either(&writing, |s| s.type_description(t, d, &declared), unread)
            }
            _ => None,
        });
        let verbs = each(&declared, |d| match &d.declaration {
            Declaration::Verb(v) => self.either(&writing, |s| s.verb_description(v), |v| v),
            _ => None,
        });
        let value_types = each(&declared, |d| match &d.declaration {
            Declaration::ValueType(v) if self.uses_shown(&v.name, &declared) => Some(v.clone()),
            _ => None,
        });
        let value_type_versions = value_types
            .iter()
            .filter_map(|v| Some((v.name.clone(), version_of(&declared, &v.name)?)))
            .collect();
        let listed = |d: &Declared| self.lists_among(&d.declaration, &declared);
        let functions = each(&declared, |d| match &d.declaration {
            Declaration::Function(f) if listed(d) => Some(f.clone()),
            _ => None,
        });
        let triggers = each(&declared, |d| match &d.declaration {
            Declaration::Trigger(t) if listed(d) => Some(t.clone()),
            _ => None,
        });
        let object_sets = each(&declared, |d| match &d.declaration {
            Declaration::ObjectSet(s) if listed(d) => Some(s.clone()),
            _ => None,
        });
        let borrows = each(&declared, |d| match &d.declaration {
            Declaration::Borrow(b) => Some(b.clone()),
            _ => None,
        });
        LakeDescription {
            lake: lake.clone(),
            types,
            verbs,
            value_types,
            value_type_versions,
            functions,
            triggers,
            object_sets,
            settings: Default::default(),
            borrows,
            may: LakeRights {
                review: who.grants.review,
                schema: who.grants.schema,
                ingest: who.grants.ingest,
                admit_breaches: who.grants.admit_breaches,
            },
        }
    }

    /// One type as its principal may see it; `None` when it may see none
    /// of it.
    pub fn describe_type(&self, ty: &TypeName) -> Option<TypeDescription> {
        let (declared, writing) = (self.force.declared(), self.writing());
        let mut t = declared.iter().find_map(|d| match &d.declaration {
            Declaration::Type(t) if &t.name == ty => {
                self.either(&writing, |s| s.type_description(t, d, &declared), unread)
            }
            _ => None,
        })?;
        // The declarations its key names: those of the fields as shown
        // (lakelands#1060).
        let named = t.lifecycle.value_types.keys();
        let declaration = |n| {
            declared.iter().find_map(|d| match &d.declaration {
                Declaration::ValueType(v) if &v.name == n => Some(v.clone()),
                _ => None,
            })
        };
        t.value_types = named.filter_map(declaration).collect();
        Some(t)
    }

    /// What `describe` answers by this sight, or, where it answers nothing,
    /// by the one a write to a type a read is not shown sees it by (092),
    /// as `written` takes it: such a type is described for its writes alone.
    fn either<T>(
        &self,
        writing: &Option<Sight<'_>>,
        f: impl Fn(&Sight<'_>) -> Option<T>,
        written: fn(T) -> T,
    ) -> Option<T> {
        f(self).or_else(|| writing.as_ref().and_then(f).map(written))
    }

    /// Whether its principal reads every one of `names` on type `ty`.
    fn reads_all<'a>(&self, names: impl IntoIterator<Item = &'a FieldName>, ty: &TypeName) -> bool {
        self.force.ty(ty).is_some() && names.into_iter().all(|n| self.reads_from(ty, n))
    }

    /// Whether its principal reads where a verb's path begins at `n` on
    /// `ty`: the field, or, where `ty` has none of that name, the relation,
    /// which it is shown (055, extended).
    pub fn reads_from(&self, ty: &TypeName, n: &FieldName) -> bool {
        let t = self.force.ty(ty).filter(|t| !t.has_field(n));
        let mut named = t
            .into_iter()
            .flat_map(|t| t.relations.iter().map(move |r| (t, r)));
        self.reads(ty, n)
            || named.any(|(t, r)| r.name.as_str() == n.as_str() && self.relation(t, r))
    }
}

/// The version of the value type `name` among `declared`.
fn version_of(declared: &[Declared], name: &ValueTypeName) -> Option<u32> {
    declared.iter().find_map(|d| match &d.declaration {
        Declaration::ValueType(v) if &v.name == name => Some(d.version),
        _ => None,
    })
}

/// An object set's filter by the set's name, as a caller holds the sets.
pub type Sets<'a> = &'a dyn Fn(&str) -> Option<Condition>;

/// The sets among `declared`.
fn sets_of(declared: &[Declared]) -> impl Fn(&str) -> Option<Condition> + '_ {
    move |name| {
        declared.iter().find_map(|d| match &d.declaration {
            Declaration::ObjectSet(s) if s.name == name => Some(s.filter.clone()),
            _ => None,
        })
    }
}

/// The fields a condition names, and those the sets it names read, through
/// the sets those name: a set is its filter, so who reads a condition
/// reads what its sets read. `None` when it does not parse, or names a set
/// `sets` does not answer.
fn named(c: &Condition, sets: Sets<'_>) -> Option<std::collections::BTreeSet<FieldName>> {
    let mut out = std::collections::BTreeSet::new();
    gather(c, sets, &mut Vec::new(), &mut |e| {
        out.extend(crate::derive::reads(e))
    })?;
    Some(out)
}

/// [`named`] of a verb's condition, whose `payload.<name>` is the call's
/// and reads no field; a set it names reads as its own.
fn named_in_verb(c: &Condition, sets: Sets<'_>) -> Option<std::collections::BTreeSet<FieldName>> {
    let (mut out, mut own) = (std::collections::BTreeSet::new(), true);
    gather(
        c,
        sets,
        &mut Vec::new(),
        &mut |e| match std::mem::take(&mut own) {
            true => out.extend(crate::derive::verb_reads(e).0),
            false => out.extend(crate::derive::reads(e)),
        },
    )?;
    Some(out)
}

/// The paths a condition reads, and those of the sets it names, as
/// [`named`] gathers them.
fn paths_named(c: &Condition, sets: Sets<'_>) -> Option<Vec<Vec<FieldName>>> {
    let mut out = Vec::new();
    gather(c, sets, &mut Vec::new(), &mut |e| {
        let mut paths = Vec::new();
        lakelands_api::expr::paths(e, &mut paths);
        out.extend(paths.into_iter().map(<[FieldName]>::to_vec));
    })?;
    Some(out)
}

/// `each` over a condition and the sets it names, through the sets those
/// name, each once.
fn gather(
    c: &Condition,
    sets: Sets<'_>,
    seen: &mut Vec<String>,
    each: &mut dyn FnMut(&Expr),
) -> Option<()> {
    let e = parsed(c)?;
    each(&e);
    let mut names = Vec::new();
    in_sets(&e, &mut names);
    for n in names
        .into_iter()
        .filter(|n| !seen.contains(n))
        .collect::<Vec<_>>()
    {
        seen.push(n.clone());
        gather(&sets(&n)?, sets, seen, each)?;
    }
    Some(())
}

/// The sets an expression names with `in_set`.
#[doc(hidden)]
pub fn in_sets(e: &Expr, out: &mut Vec<String>) {
    use lakelands_api::expr::{Func, Literal};
    if let Expr::Call {
        func: Func::InSet,
        args,
    } = e
        && let Some(Expr::Lit {
            value: Literal::Text(name),
        }) = args.first()
    {
        out.push(name.clone());
    }
    crate::expr::children(e).for_each(|c| in_sets(c, out));
}

impl Sight<'_> {
    /// Whether its principal is shown the declaration in force under `d`'s
    /// name: whether [`Self::describe`] names it. A refusal names a
    /// declaration only to one who is. Over a type as a migration would
    /// leave it, a field it takes away is gone, and nothing that reads it
    /// would be shown to anyone without the `schema` grant.
    pub fn shows(&self, d: &Declaration) -> bool {
        match d {
            // A view is shown when its definition is, not only its type's name.
            Declaration::Type(t) => self.ty(&t.name).is_ok_and(|s| {
                t.view.is_none() || s.view.as_deref().is_some_and(|v| self.view_visible(v))
            }),
            _ => {
                let declared = self.force.declared();
                let mut named = declared.iter().map(|x| &x.declaration);
                named.any(|x| match x {
                    _ if x.what() != d.what() => false,
                    Declaration::Verb(v) => self.verb_description(v).is_some(),
                    x => self.lists_among(x, &declared),
                })
            }
        }
    }

    /// Whether what its principal is described of `d` holds, in an
    /// expression, a node `test` accepts: a type member by member, as
    /// [`Self::describe`] gives it (024), any other declaration whole.
    pub fn shows_where(&self, d: &Declaration, test: &dyn Fn(&Expr) -> bool) -> bool {
        let Declaration::Type(t) = d else {
            return self.shows(d) && crate::expr::declares(d, test);
        };
        let Some(shown) = self.describe_type(&t.name) else {
            return false;
        };
        let mut t = t.clone();
        t.fields.retain_mut(|f| {
            let said = shown.fields.iter().find(|s| s.name == f.name);
            said.map(|s| f.derived.clone_from(&s.derived)).is_some()
        });
        (t.relations, t.view) = (shown.relations, shown.view.map(Box::new));
        crate::expr::declares(&Declaration::Type(t), test)
    }

    /// Whether a proposed declaration is listed to its principal, over the
    /// declarations as the proposal would leave them (013, extended): as
    /// [`Self::describe`] would describe it once in force, but a verb by
    /// the fields it names and not by who may call it, since a reviewer
    /// need not be one who may.
    pub fn lists(&self, d: &Declaration) -> bool {
        self.lists_among(d, &self.force.declared())
    }

    /// The sight's declarations, listed once for [`Self::lists_among`].
    pub fn declared(&self) -> std::borrow::Cow<'_, [Declared]> {
        self.force.declared()
    }

    /// [`Self::lists`], `declared` being [`Self::declared`], taken once
    /// for many.
    pub fn lists_among(&self, d: &Declaration, declared: &[Declared]) -> bool {
        let who = self.who();
        let described = |ty: &TypeName| self.ty(ty).is_ok();
        let holds = |c: Option<&Condition>, ty| self.condition_visible(c, ty, declared);
        match d {
            // A view without its definition would read as a stored type.
            Declaration::Type(t) => {
                described(&t.name) && (t.view.as_deref()).is_none_or(|v| self.view_visible(v))
            }
            Declaration::Trigger(t) => {
                described(&t.on)
                    && holds(t.when.as_ref(), &t.on)
                    && self.across_unheld(t.when.as_ref(), &t.on, declared)
            }
            Declaration::ObjectSet(s) => {
                described(&s.of)
                    && holds(Some(&s.filter), &s.of)
                    && self.across_unheld(Some(&s.filter), &s.of, declared)
            }
            // It names the fields it sets and says something of those it reads.
            Declaration::Verb(v) => {
                // And what its paths read of other records, from a relation
                // it is shown, of a holder of `schema` too, as `describe`
                // asks it of a verb in force (055).
                let on = self.force.ty(&v.on);
                let far = on.and_then(|on| v.reads_across(on, &|n| self.force.ty(n)));
                let far =
                    far.is_some_and(|f| f.iter().all(|(t, f)| field_access(who, t, f).reads()));
                let field = |n: &FieldName| on.is_some_and(|t| t.has_field(n));
                let from = |p: &Vec<FieldName>| field(&p[0]) || self.reads_from(&v.on, &p[0]);
                if !far || !v.record_paths().is_some_and(|p| p.iter().all(from)) {
                    return false;
                }
                let requires = who.grants.schema
                    || v.conditions().all(|c| {
                        let read = named_in_verb(c, &sets_of(declared));
                        read.is_some_and(|n| self.reads_all(&n, &v.on))
                    });
                let VerbEffect::Write { set } = &v.effect else {
                    return described(&v.on) && requires;
                };
                let known = |n: &FieldName| {
                    let t = self.force.ty(&v.on);
                    let f = t.and_then(|t| Some((t, t.field(n)?)));
                    f.is_some_and(|(t, f)| field_access(who, t, f) != Access::None)
                };
                // In a value `payload.<name>` is the call's and no field.
                let value = |c: &Condition| {
                    let fields = parsed(c).map(|e| crate::derive::verb_reads(&e).0);
                    self.reads_all(&fields.unwrap_or_default(), &v.on)
                };
                let all =
                    |a: &lakelands_api::ontology::Assignment| known(&a.field) && value(&a.value);
                described(&v.on) && requires && (who.grants.schema || set.iter().all(all))
            }
            Declaration::Function(f) => self.function_visible(f),
            Declaration::ValueType(v) => self.uses_shown(&v.name, declared),
            Declaration::Setting(s) => self.setting_visible(s),
            Declaration::Borrow(_) => who.grants.schema,
            // A withdrawal tells its kind and name alone. The store hands
            // one only to a reader it judged by what it withdraws, as the
            // lake held that (lakelands#1219).
            Declaration::Withdraw(_) => true,
            _ => false,
        }
    }

    /// Whether its principal holds `schema`, or is shown, in `declared`
    /// (the sight's declarations), a field whose value type is `vt`: a
    /// field of a type it is shown, a link type's among them, a verb's
    /// payload field or a function's input, each where `describe`
    /// shows it (lakelands#1088). The uses are found in one pass a sight.
    fn uses_shown(&self, vt: &ValueTypeName, declared: &[Declared]) -> bool {
        let who = self.who();
        who.grants.schema
            || self
                .used
                .get_or_init(|| self.used_in(declared))
                .contains(vt)
    }

    /// The value types of the uses [`Self::uses_shown`] counts.
    fn used_in(&self, declared: &[Declared]) -> std::collections::BTreeSet<ValueTypeName> {
        type Field = lakelands_api::ontology::FieldDecl;
        let who = self.who();
        let of = |fs: &mut dyn Iterator<Item = &Field>| -> Vec<ValueTypeName> {
            fs.filter_map(|f| f.ty.value_type.clone()).collect()
        };
        let known = |t: &TypeDecl| {
            let mut fs = t
                .fields
                .iter()
                .filter(|f| field_access(who, t, f) != Access::None);
            of(&mut fs)
        };
        let mut used = std::collections::BTreeSet::new();
        for d in declared {
            match &d.declaration {
                // A link type is declared as its own: its fields are judged
                // as a link row is, on it (lakelands#1092).
                Declaration::Type(t) if self.ty(&t.name).is_ok() => used.extend(known(t)),
                Declaration::Verb(v) if self.verb_description(v).is_some() => {
                    used.extend(of(&mut v.payload.iter()))
                }
                Declaration::Function(f) if self.function_visible(f) => {
                    used.extend(of(&mut f.inputs.iter().map(|i| &i.field)))
                }
                _ => {}
            }
        }
        used
    }

    /// Whether nothing a set's `where` or a trigger's `when` over `ty`
    /// reads across an edge, with the sets it names, is held from its
    /// principal, and it is told every setting they read: decided for no
    /// reader, what such a condition holds for a record tells what it
    /// reads there (055 and 063, extended).
    fn across_unheld(&self, c: Option<&Condition>, ty: &TypeName, all: &[Declared]) -> bool {
        let Some(on) = self.force.ty(ty) else {
            return true;
        };
        if on
            .view
            .as_deref()
            .is_some_and(|v| !self.unheld_under(v, &mut Vec::new()))
        {
            return false;
        }
        let Some(c) = c else {
            return true;
        };
        let mut told = true;
        gather(c, &sets_of(all), &mut Vec::new(), &mut |e| {
            told &= self.told_settings(e)
        });
        let paths = paths_named(c, &sets_of(all));
        let ty = |n: &TypeName| self.force.ty(n);
        told && paths.is_some_and(|p| crate::rights::holds_nothing_across(self.who(), on, &p, &ty))
    }

    /// Whether nothing of the records the view `v` reads is held from its
    /// principal: decided for no reader, a membership over the view's
    /// whole face tells what each of them adds (lakelands#1185). It holds
    /// `restricted`, no `only` nor hiding on a source at any depth nor, of
    /// a link type, `only` on its ends, and reads every field and is told
    /// every setting a source's `where`, grouping and measures read.
    /// `inside` are the views judged so far.
    fn unheld_under<'v>(&'v self, v: &'v ViewDecl, inside: &mut Vec<&'v ViewDecl>) -> bool {
        let who = self.who();
        let ty = |n: &TypeName| self.force.ty(n);
        inside.push(v);
        let sources = std::iter::once((v.r#where.as_ref(), &v.measures));
        let sources = sources.chain(v.merge.iter().map(|m| (m.r#where.as_ref(), &m.measures)));
        let mut read = sources.flat_map(|(w, ms)| w.into_iter().chain(ms.iter().map(|m| &m.expr)));
        self.sees_restricted()
            && read.all(|c| parsed(c).is_some_and(|e| self.told_settings(&e)))
            && view_reads(v).is_some_and(|reads| {
                reads.iter().all(|(from, names)| {
                    let Some(t) = ty(from) else { return false };
                    let inner = t.view.as_deref();
                    let inner = inner.filter(|i| !inside.iter().any(|v| std::ptr::eq(*v, *i)));
                    crate::rights::own_only(who, from).is_empty()
                        && crate::rights::held_ends(who, t, &ty).is_empty()
                        && !self.hides(from)
                        && self.reads_all(names, from)
                        && inner.is_none_or(|i| self.unheld_under(i, inside))
                })
            })
    }

    /// [`Self::across_unheld`] of a set's `where`, over the declarations
    /// in force.
    pub fn set_across_unheld(&self, s: &lakelands_api::write::ObjectSetDecl) -> bool {
        self.across_unheld(Some(&s.filter), &s.of, &self.force.declared())
    }

    /// Whether a condition over type `ty` may be shown to its principal.
    fn condition_visible(&self, c: Option<&Condition>, ty: &TypeName, all: &[Declared]) -> bool {
        let read = |c| named(c, &sets_of(all)).is_some_and(|n| self.reads_all(&n, ty));
        self.who().grants.schema || c.is_none_or(read)
    }

    /// Whether a view may be shown whole to its principal: it reads every
    /// field the view reads of its sources ([`view_reads`]), and of each
    /// source that is itself a view what that one reads, as a read of the
    /// view probes them (024, extended). So a definition is shown to one
    /// its read answers, and to a holder of `schema`.
    fn view_visible(&self, v: &ViewDecl) -> bool {
        self.who().grants.schema || self.reads_view(v, &mut Vec::new())
    }

    /// [`Self::view_visible`] without the grant; `inside` are the views
    /// judged so far, since an imported log may hold views in a cycle.
    fn reads_view<'v>(&'v self, v: &'v ViewDecl, inside: &mut Vec<&'v ViewDecl>) -> bool {
        let source = |n: &TypeName| self.force.ty(n);
        inside.push(v);
        view_reads(v).is_some_and(|reads| {
            reads.iter().all(|(from, names)| {
                let inner = source(from).and_then(|s| s.view.as_deref());
                let inner = inner.filter(|i| !inside.iter().any(|v| std::ptr::eq(*v, *i)));
                self.reads_all(names, from) && inner.is_none_or(|i| self.reads_view(i, inside))
            })
        })
    }
}

/// The fields a view reads from each of its sources, its own and the
/// merged ones in order ([`source_reads`]). `None` when one of its
/// conditions does not parse.
pub fn view_reads(v: &ViewDecl) -> Option<Vec<(TypeName, std::collections::BTreeSet<FieldName>)>> {
    std::iter::once((
        &v.source,
        v.r#where.as_ref(),
        v.group_sources(),
        &v.measures,
    ))
    .chain(v.merge.iter().map(|m| {
        (
            &m.source,
            m.r#where.as_ref(),
            m.group_by.clone(),
            &m.measures,
        )
    }))
    .map(|(source, filter, group_by, measures)| {
        let names = source_reads(filter, &group_by, measures)?;
        Some((source.clone(), names.into_iter().collect()))
    })
    .collect()
}

/// The fields a view reads of one source, in the order a read probes
/// them: a source is read as a read of it (024), so its grouping, its
/// `where` and what its measures aggregate ([`measure_reads`]).
/// `describe`, `declare`, the migration preflight and a read of the view
/// all go by it. `None` when one of its conditions does not parse.
pub fn source_reads(
    filter: Option<&Condition>,
    group_by: &[FieldName],
    measures: &[lakelands_api::ontology::Measure],
) -> Option<Vec<FieldName>> {
    let mut names = group_by.to_vec();
    if let Some(f) = filter {
        names.extend(named(f, &|_| None)?);
    }
    for m in measures {
        names.extend(measure_reads(&parsed(&m.expr)?));
    }
    Some(names)
}

/// The fields of `ty` a declaration reads: what it probes
/// ([`declaration_probes`]) and the fields a verb sets.
pub fn declaration_reads(
    d: &Declaration,
    ty: &TypeName,
    sets: Sets<'_>,
) -> std::collections::BTreeSet<FieldName> {
    let mut names = declaration_probes(d, ty, sets);
    if let Declaration::Verb(v) = d
        && let VerbEffect::Write { set } = &v.effect
        && &v.on == ty
    {
        names.extend(set.iter().map(|a| a.field.clone()));
    }
    names
}

/// The types `d` names, the only ones [`declaration_probes`] answers
/// anything for.
pub fn probed_types(d: &Declaration) -> std::collections::BTreeSet<TypeName> {
    match d {
        Declaration::Type(t) => {
            let views = t
                .view
                .iter()
                .flat_map(|v| view_reads(v).unwrap_or_default());
            let targets = t.relations.iter().map(|r| r.target.clone());
            let named = [t.name.clone()].into_iter().chain(targets);
            named.chain(views.map(|(source, _)| source)).collect()
        }
        Declaration::ObjectSet(s) => [s.of.clone()].into(),
        Declaration::Trigger(t) => {
            let paired = t.when.iter().filter_map(parsed).flat_map(|e| {
                let paired = e.pairings().unwrap_or_default();
                paired
                    .iter()
                    .map(|p| TypeName::from(p.ty.as_str()))
                    .collect::<Vec<_>>()
            });
            [t.on.clone()].into_iter().chain(paired).collect()
        }
        Declaration::Verb(v) => [v.on.clone()].into(),
        _ => Default::default(),
    }
}

/// The fields of `ty` whose values a declaration reads: a derived field's
/// expression on `ty` itself, the fields a derived relation matches, its
/// own and those of `ty` as its target, what a view reads of `ty` as a
/// source ([`view_reads`]), a set's `where`, a trigger's `when`, with the
/// fields of another type its `in_force` reads (100), and a
/// verb's conditions and what it sets its fields from (where
/// `payload.<name>` is the call's and reads no field), each with what the
/// sets it names read, as `sets` answers them. A condition that does not
/// parse reads nothing here.
pub fn declaration_probes(
    d: &Declaration,
    ty: &TypeName,
    sets: Sets<'_>,
) -> std::collections::BTreeSet<FieldName> {
    // A set `sets` does not answer takes none of the condition's own reads.
    let own = |c: &Condition| parsed(c).map(|e| crate::derive::reads(&e));
    let of = |c: &Condition| named(c, sets).or_else(|| own(c)).unwrap_or_default();
    match d {
        Declaration::Type(t) => {
            let own = t.fields.iter().filter(|_| &t.name == ty);
            let side = |r: &RelationDecl, i: usize| {
                r.derived
                    .as_ref()
                    .map(|d| d.reads()[i].clone())
                    .unwrap_or_default()
            };
            let matching = (t.relations.iter().filter(|_| &t.name == ty)).flat_map(|r| side(r, 0));
            let matched = (t.relations.iter().filter(|r| &r.target == ty)).flat_map(|r| side(r, 1));
            let view = t
                .view
                .iter()
                .flat_map(|v| view_reads(v).unwrap_or_default());
            own.filter_map(|f| f.derived.as_ref())
                .flat_map(of)
                .chain(matching)
                .chain(matched)
                .chain(view.filter(|(source, _)| source == ty).flat_map(|v| v.1))
                .collect()
        }
        Declaration::ObjectSet(s) if &s.of == ty => of(&s.filter),
        Declaration::Trigger(t) => {
            let on = t.when.as_ref().filter(|_| &t.on == ty);
            let mut names = on.map(of).unwrap_or_default();
            names.extend(t.when.as_ref().map(|w| paired(w, ty)).unwrap_or_default());
            names
        }
        Declaration::Verb(v) if &v.on == ty => {
            let own = |c: &Condition| parsed(c).map(|e| crate::derive::verb_reads(&e).0);
            let of = |c| {
                named_in_verb(c, sets)
                    .or_else(|| own(c))
                    .unwrap_or_default()
            };
            let mut names: std::collections::BTreeSet<_> = v.conditions().flat_map(of).collect();
            if let VerbEffect::Write { set } = &v.effect {
                for a in set {
                    let value = parsed(&a.value).map(|e| crate::derive::verb_reads(&e).0);
                    names.extend(value.unwrap_or_default());
                }
            }
            names
        }
        _ => Default::default(),
    }
}

/// Leaves a write's answer the reactions it names to the reader `lake` is
/// described to (024): the triggers and object sets `describe` lists to
/// it, and of those only where it reads every field the condition names.
/// Being shown a definition is not reading what it reads, and naming a
/// reaction says that its condition held. A field hidden on some records
/// is not read: the reaction would say what it holds there (006).
pub fn named_reactions(lake: &LakeDescription, set_off: &mut lakelands_api::write::SetOff) {
    let read = |ty: &TypeName, n: &FieldName| {
        let fields = lake.types.iter().find(|t| &t.name == ty).map(|t| &t.fields);
        let told = |f: &&FieldDescription| f.access.reads() && f.hidden_where.is_empty();
        fields.is_some_and(|f| f.iter().filter(told).any(|f| &f.name == n))
    };
    let reads = |ty: &TypeName, c: Option<&Condition>| {
        let sets = |n: &str| {
            let named = lake.object_sets.iter().find(|d| d.name == n);
            named.map(|d| d.filter.clone())
        };
        let names = |c| named(c, &sets);
        c.is_none_or(|c| names(c).is_some_and(|names| names.iter().all(|n| read(ty, n))))
    };
    // A guard that pairs reads the fields of the type it pairs with, too.
    let pairs = |c: Option<&Condition>| {
        let paired = |e: Expr| {
            let all = e.pairings().unwrap_or_default();
            let ty = |p: &lakelands_api::expr::Pairing| TypeName::from(p.ty.as_str());
            all.iter().all(|p| p.theirs().all(|n| read(&ty(p), n)))
        };
        c.and_then(parsed).is_none_or(paired)
    };
    let fired = |t: &lakelands_api::TriggerName| {
        let mut named = lake.triggers.iter().filter(|d| &d.name == t);
        named.any(|d| reads(&d.on, d.when.as_ref()) && pairs(d.when.as_ref()))
    };
    set_off.fired.retain(fired);
    let listed = |s: &String| {
        let mut named = lake.object_sets.iter().filter(|d| &d.name == s);
        named.any(|d| reads(&d.of, Some(&d.filter)))
    };
    set_off.joined.retain(listed);
    set_off.left.retain(listed);
}

/// The fields a measure reads from its source's records: the paths inside
/// an aggregate's arguments. A name outside an aggregate is read from the
/// group, an earlier measure or a grouping field, and is no source field,
/// whatever the source holds under that name: a read that probed it there
/// would tell one kept from the field that it is declared (024, extended).
pub fn measure_reads(e: &Expr) -> std::collections::BTreeSet<FieldName> {
    let mut out = std::collections::BTreeSet::new();
    aggregated(e, false, &mut out);
    out
}

/// The paths inside an aggregate's arguments.
fn aggregated(e: &Expr, inside: bool, out: &mut std::collections::BTreeSet<FieldName>) {
    match e {
        Expr::Path { path } if inside => out.extend(path.first().cloned()),
        Expr::Call { func, .. } if func.is_aggregate() => {
            crate::expr::children(e).for_each(|a| aggregated(a, true, out));
        }
        _ => crate::expr::children(e).for_each(|a| aggregated(a, inside, out)),
    }
}

/// The fields of `ty` a condition's `in_force` calls read of it.
fn paired(c: &Condition, ty: &TypeName) -> std::collections::BTreeSet<FieldName> {
    let Some(e) = parsed(c) else {
        return Default::default();
    };
    let paired = e.pairings().unwrap_or_default();
    let of_ty = paired.into_iter().filter(|p| p.ty.as_str() == ty.as_str());
    of_ty
        .flat_map(|p| p.theirs().cloned().collect::<Vec<_>>())
        .collect()
}

/// A condition in its typed form; `None` when it does not parse.
pub(crate) fn parsed(c: &Condition) -> Option<Expr> {
    match c {
        Condition::Expr(e) => Some(e.clone()),
        Condition::Text(t) => crate::expr::parse(t).ok(),
    }
}

impl Sight<'_> {
    /// Whether its principal is told a host's setting declaration: a
    /// holder of `schema`, or one who may write the setting, writing
    /// `value` of `sys.setting` under a grant whose `only` there admits
    /// the setting's key and group (063, extended).
    pub fn setting_visible(&self, s: &SettingDecl) -> bool {
        let who = self.who();
        if who.grants.schema {
            return true;
        }
        let ty = TypeName::from(lakelands_api::seam::SETTING_TYPE);
        let Some(t) = self.force.ty(&ty) else {
            return false;
        };
        let value = t.fields.iter().find(|f| f.name.as_str() == "value");
        let writes = value.is_some_and(|f| field_access(who, t, f).writes());
        let text = |t: &str| Some(lakelands_api::Value::String(t.to_owned()));
        let admits = |(f, v): &(FieldName, lakelands_api::Value)| match f.as_str() {
            "key" => crate::rights::holds_value(text(&s.key).as_ref(), v),
            "group" => crate::rights::holds_value(s.group.as_deref().and_then(text).as_ref(), v),
            _ => false,
        };
        writes && crate::rights::own_only(who, &ty).iter().all(admits)
    }

    /// Whether its principal is shown the setting `key`, holding `value`
    /// and declared as `declared` says: a host's declaration as
    /// [`Self::setting_visible`] tells it, any other key to a reader of
    /// `sys.setting` that no `only` holds there, where its record is told
    /// whole (063). A refused `requires` names a part that reads a setting
    /// only where it is shown (006).
    pub fn setting_shown(
        &self,
        key: &str,
        value: Option<&lakelands_api::Value>,
        declared: Option<&SettingDecl>,
    ) -> bool {
        if let Some(s) = declared {
            return self.setting_visible(s);
        }
        let ty = TypeName::from(lakelands_api::seam::SETTING_TYPE);
        let whole = crate::rights::own_only(self.who(), &ty).is_empty();
        let value = value.cloned().unwrap_or_default();
        let told = self.setting(key, value.clone()).is_some_and(|v| v == value);
        whole && self.reads(&ty, &"value".into()) && told
    }

    /// Whether a function may be shown to its principal: it computes at
    /// least one field, and every type where it does is shown to it,
    /// which reads that field and every input, which the function reads
    /// from the fields of the same names.
    fn function_visible(&self, f: &FunctionDecl) -> bool {
        if self.who().grants.schema {
            return true;
        }
        let computed = |x: &&lakelands_api::ontology::FieldDecl| {
            x.function.as_deref() == Some(f.name.as_str())
        };
        let types = self.force.types();
        let mut uses = (types.iter())
            .flat_map(|t| t.fields.iter().filter(computed).map(move |x| (t, x)))
            .peekable();
        uses.peek().is_some()
            && uses.all(|(t, x)| {
                let read = std::iter::once(&x.name).chain(f.inputs.iter().map(|i| i.name()));
                self.ty(&t.name).is_ok() && self.reads_all(read, &t.name)
            })
    }
}

/// A type described for its writes alone: not there to a read (092).
fn unread(mut t: TypeDescription) -> TypeDescription {
    (t.may.find, t.may.get) = (false, false);
    t
}

/// What `pick` takes from each declaration, in declaration order.
fn each<'a, T>(declared: &'a [Declared], pick: impl FnMut(&'a Declared) -> Option<T>) -> Vec<T> {
    declared.iter().filter_map(pick).collect()
}

/// Whether `who` is shown `t`: its grants give it some access to the type
/// or to one of its fields, a `sensitive` field's raise not among them,
/// and it is shown every type that `t` is made of
/// (`docs/decisions/006-grants-not-roles.md`, extended): a link type is
/// the edges from its owner to its relation's target, and a view is its
/// sources' records computed, so one who is told the other does not exist
/// is told the same of what is made of it, whatever a grant on its own
/// name says. Each type is asked once,
/// so views an imported log holds in a cycle are judged by their grants
/// and the read that refuses the cycle is reached. `find` answers a type
/// by its name; the description and every door that asks before it names
/// a type ask this one function, through [`Sight::ty`], and so do the
/// judgement of a relation and the making of a sight.
///
/// `reading` asks whether it is shown to a read
/// (`docs/decisions/092-reading-is-judged-apart-from-writing.md`): a
/// `write_only` grant then counts as `none`, so a type keyed by a field its
/// principal may only write, or granted nothing but writes, is not there to
/// a read while a write is shown it, and the lake's default does not count
/// for a type whose fields are granted. A reading sight holds each type so
/// judged at `none` (`rights::hide_unread_types`), so its doors ask without
/// `reading`.
pub(crate) fn type_shown<'a>(
    t: &'a TypeDecl,
    find: &dyn Fn(&TypeName) -> Option<&'a TypeDecl>,
    who: &Principal,
    reading: bool,
) -> bool {
    let shows = |a: Access| match reading {
        true => a.appears(),
        false => a != Access::None,
    };
    // A type keyed by a field its principal may not know of is not shown:
    // every record key would hand out that field's value. A view's key is
    // judged where its values come from too (lakelands#782). To a read, a
    // key field it may only write is one it may not know of (092).
    let known = |t: &TypeDecl, key: &[FieldName]| {
        let mut key = t.fields.iter().filter(|f| key.contains(&f.name));
        key.all(|f| shows(field_access(who, t, f)))
    };
    // To a read, the lake's default does not count for a type whose fields
    // are granted and whose grant sets no default (092, the operator's
    // decision): one whose every field is granted `write_only` is read by
    // none. A field at `none` is granted nothing, as a reference the sight
    // holds there is not.
    let granted =
        |g: &lakelands_api::principal::TypeGrants| g.fields.values().any(|a| *a != Access::None);
    let typed = |t: &TypeDecl| match who.grants.types.get(&t.name) {
        Some(g) if reading && g.default.is_none() && granted(g) => Access::None,
        _ => type_access(who, &t.name),
    };
    let own = |t: &TypeDecl| {
        let fields = &mut t.fields.iter();
        let mut sources = t.key_sources().into_iter();
        known(t, &t.key_fields())
            && sources.all(|(s, key)| find(s).is_none_or(|s| known(s, &key)))
            && (shows(typed(t)) || fields.any(|f| shows(granted_access(who, t, f))))
    };
    let (mut asked, mut next) = (vec![&t.name], vec![t]);
    while let Some(t) = next.pop() {
        let owner = crate::links::link_type_parts(&t.name).map(|p| p.0);
        // A link type's `to` names its relation's target.
        let target = (owner.iter())
            .flat_map(|_| &t.fields)
            .find(|f| f.name.as_str() == crate::links::TO)
            .and_then(|f| f.ty.target.as_ref());
        let sources = (t.view.iter())
            .flat_map(|v| std::iter::once(&v.source).chain(v.merge.iter().map(|m| &m.source)));
        for o in owner.iter().chain(target).chain(sources).filter_map(find) {
            if asked.contains(&&o.name) {
                continue;
            }
            if !own(o) {
                return false;
            }
            asked.push(&o.name);
            next.push(o);
        }
    }
    own(t)
}

/// Whether `t`, kept from a principal, answers as a type not declared
/// rather than refused by name (120): it is marked `secret`, is a link
/// type (its name tells its relation), is made of a secret type, as
/// [`type_shown`] judges it, or is keyed by a reference into one (123: a
/// key is shown wherever its record is, so it cannot be hidden as a
/// field is); one not found counts as secret (fails closed). A reference
/// that is not a key is not followed: a reader not shown its target is
/// not shown the field.
pub(crate) fn secret<'a>(t: &'a TypeDecl, f: &dyn Fn(&TypeName) -> Option<&'a TypeDecl>) -> bool {
    let (mut asked, mut next) = (vec![&t.name], vec![t]);
    while let Some(t) = next.pop() {
        if t.secret || crate::links::is_link_type(&t.name) {
            return true;
        }
        let views = t.view.iter();
        let merges = views.clone().flat_map(|v| &v.merge).map(|m| &m.source);
        let keys = t.key_fields().into_iter();
        let keyed = keys.filter_map(|k| t.field(&k)?.ty.target.as_ref());
        for n in views.map(|v| &v.source).chain(merges).chain(keyed) {
            let Some(s) = f(n) else { return true };
            if !asked.contains(&n) {
                asked.push(n);
                next.push(s);
            }
        }
    }
    false
}

/// The types `t`'s sight and its fields' rest on, `t` first: what
/// [`type_shown`] judges it by, what it is made of, and the target of
/// every reference it holds, its own and its relations' link fields, as
/// `rights::hide_unshown_references` hides one to a type its
/// reader is not shown. One of them re-keyed may show a value of a field
/// that reader may not know of as a key (lakelands#913).
pub fn shown_by<'a>(
    t: &'a TypeDecl,
    find: &dyn Fn(&TypeName) -> Option<&'a TypeDecl>,
) -> Vec<&'a TypeName> {
    let (mut asked, mut next) = (vec![&t.name], vec![t]);
    while let Some(t) = next.pop() {
        let owner = crate::links::link_type_parts(&t.name).map(|p| p.0);
        let links = t.relations.iter().flat_map(|r| &r.fields);
        let targets = t
            .fields
            .iter()
            .chain(links)
            .filter_map(|f| f.ty.target.as_ref());
        let sources = t.key_sources().into_iter().map(|(s, _)| s);
        for o in owner.iter().chain(targets).chain(sources).filter_map(find) {
            if !asked.contains(&&o.name) {
                asked.push(&o.name);
                next.push(o);
            }
        }
    }
    asked
}

/// Whether `who` is shown relation `r` of `owner` (006, extended): it is
/// shown both ends, it may know of the reference field that carries it,
/// and of a derived relation it may know of every field the match pairs,
/// on both sides. A relation it is not shown is, to it, one the type does
/// not declare, at every door. A field it knows of and may not read leaves
/// the relation shown; a walk over it is refused (024, extended).
pub(crate) fn relation_shown<'a>(
    owner: &TypeDecl,
    r: &RelationDecl,
    find: crate::rights::Find<'_, 'a>,
    who: &Principal,
) -> bool {
    let Some(target) = find(&r.target) else {
        return false;
    };
    let known = |t: &TypeDecl, n: &FieldName| {
        let f = t.field(n);
        f.is_some_and(|f| field_access(who, t, f) != Access::None)
    };
    let [from, to] = r.derived.as_ref().map(Derived::reads).unwrap_or_default();
    type_shown(owner, &|n| find(n), who, false)
        && type_shown(target, find, who, false)
        && r.via.iter().all(|v| known(owner, v))
        && from.iter().all(|n| known(owner, n))
        && to.iter().all(|n| known(target, n))
}

/// Why a principal who may write a type is told it may make no record of it.
const CREATE_CLOSED: &str = "a create needs a value you may not send";

/// `t` with each `expr` function's expression in place of its name, and the
/// value types its fields name: what the record a create leaves is
/// computed from.
fn bare_inputs(t: &TypeDecl, declared: &[Declared]) -> (TypeDecl, Vec<ValueTypeDecl>) {
    let mut out = t.clone();
    for f in &mut out.fields {
        let function = declared.iter().find_map(|d| match &d.declaration {
            Declaration::Function(g) if Some(&g.name) == f.function.as_ref() => Some(g),
            _ => None,
        });
        if let Some(g) = function {
            f.derived = g.expr.clone();
        }
    }
    let named = |v: &&ValueTypeDecl| {
        t.fields
            .iter()
            .any(|f| f.ty.value_type.as_ref() == Some(&v.name))
    };
    let types = declared.iter().filter_map(|d| match &d.declaration {
        Declaration::ValueType(v) => Some(v),
        _ => None,
    });
    (out, types.filter(named).cloned().collect())
}

/// Whether no create `who` can send is taken (lakelands#1188), as far as
/// the declaration shows it: a constraint the record a create leaves
/// breaks is one no fields it may send can make hold ([`derive::stuck`]),
/// those it is granted of the authored ones; a field the create needs,
/// required with no `initial`, or a field of the key, which a create fills
/// from its key, is not one it may send; or a constraint
/// reads a field it may not read, which the write refuses whatever the
/// create holds. A create it cannot rule out leaves it open: the write is
/// the judge. `t` and `broken` are as [`derive::breaks`] takes and answers
/// them.
fn create_closed(
    who: &Principal,
    t: &TypeDecl,
    value_types: &[ValueTypeDecl],
    broken: &[(&ConstraintDecl, BTreeSet<FieldName>)],
) -> bool {
    let field = |n: &FieldName| t.field(n);
    let sends = |f: &FieldDecl| {
        matches!(f.authority, Authority::Authored | Authority::Shared)
            && field_access(who, t, f).writes()
    };
    let sendable = |n: &FieldName| field(n).is_some_and(sends);
    let unreadable = |n: &FieldName| field(n).is_some_and(|f| !field_access(who, t, f).reads());
    let hidden = t.constraints.iter().any(|c| {
        let e = c.holds.typed().ok();
        e.is_some_and(|e| derive::reads(&e).iter().any(unreadable))
    });
    // A field the store fills with the creating writer is never sent (084).
    let computed = |f: &FieldDecl| {
        f.derived.is_some() || f.function.is_some() || f.authority == Authority::Writer
    };
    let needed = |f: &&FieldDecl| f.required && f.initial.is_none() && !computed(f);
    let unsent = t.fields.iter().filter(needed).any(|f| !sends(f));
    // A create fills the key's fields from its key, as a write of them.
    let unkeyed = t.key.iter().any(|k| !sendable(k));
    let stuck = |(c, _): &&(&ConstraintDecl, BTreeSet<FieldName>)| {
        let e = c.holds.typed().ok();
        e.is_some_and(|e| derive::stuck(t, value_types, &e, &sendable))
    };
    hidden || unsent || unkeyed || broken.iter().any(|b| stuck(&b))
}

impl Sight<'_> {
    fn type_description(
        &self,
        t: &TypeDecl,
        d: &Declared,
        declared: &[Declared],
    ) -> Option<TypeDescription> {
        let (who, find) = (self.who(), &|n: &TypeName| self.force.ty(n));
        self.ty(&t.name).ok()?;
        // What a create that sends nothing but the key breaks (lakelands#1169):
        // told of a field to a reader shown the constraint too.
        let (resolved, value_types) = bare_inputs(t, declared);
        let broken = match t.view {
            None => derive::breaks(&resolved, &value_types),
            Some(_) => Vec::new(),
        };
        let told = |(c, _): &&(&ConstraintDecl, BTreeSet<FieldName>)| {
            let e = c.holds.typed().ok();
            e.is_some_and(|e| {
                self.reads_all(e.fields_read(), &t.name) && self.reads_stepping(t, &e)
            })
        };
        // Told of the fields that feed a broken constraint through the
        // derived ones, those a create may send, and one only verbs write
        // with no `initial`: one with an `initial` is a choice no create
        // changes, and the field asked for is another.
        let fed: BTreeSet<FieldName> = (broken.iter().filter(told))
            .flat_map(|(_, reads)| derive::leaves(&resolved, reads))
            .collect();
        let required = |f: &FieldDecl| {
            let asked = match f.authority {
                Authority::Authored | Authority::Shared => true,
                Authority::Verb => f.initial.is_none(),
                _ => false,
            };
            asked && fed.contains(&f.name)
        };
        let told = self.hidden_where(t);
        let mut hidden = told.clone();
        let fields: Vec<FieldDescription> = t
            .fields
            .iter()
            .map(|f| (f, field_access(who, t, f)))
            .filter(|(_, a)| *a != Access::None)
            .map(|(f, a)| FieldDescription {
                required_at_create: a.reads() && required(f),
                hidden_where: hidden.remove(&f.name).unwrap_or_default(),
                ..FieldDescription::of(f, a)
            })
            .collect();
        let is_view = t.view.is_some();
        // A link type's records are written through its relation's link
        // doors, never through `upsert` or `retire`.
        let is_link = crate::links::is_link_type(&t.name);
        // A holder of `only` writes its own records, and makes one only where
        // it writes every field its `only` names (051).
        let held = self.only_holder(t);
        // A holder of `writes_only` is offered only the writes its pairs
        // admit: none where they cannot be applied, and no verb that could
        // move a record off them (006).
        let writes = self.writes(t);
        let unwritable = writes == crate::rights::Admit::Nothing;
        let upsert = crate::rights::creates(who, t)
            && !unwritable
            && !is_view
            && !is_link
            && fields.iter().any(FieldDescription::authored_writable);
        let closed = create_closed(who, &resolved, &value_types, &broken);
        // Told only where it applies, so it names no field its reader may
        // not read (024): a set apart from the pairs of one value.
        let pairs = self
            .check_only(t)
            .map(|()| crate::rights::own_only(who, &t.name));
        let pairs = pairs.unwrap_or_default().into_iter();
        let (sets, one): (Vec<_>, Vec<_>) = pairs.partition(|p| p.1.is_array());
        let texts = |v: &lakelands_api::Value| {
            let each = v.as_array().into_iter().flatten();
            each.filter_map(|s| Some(s.as_str()?.to_owned())).collect()
        };
        let may = TypeRights {
            find: true,
            get: true,
            upsert,
            create: upsert && !closed,
            create_why: (upsert && closed).then(|| CREATE_CLOSED.to_owned()),
            // A type only its verbs retire is retired by calling one.
            retire: !is_link && !unwritable && t.retired_by.is_authors() && self.may_retire(t),
            link: t
                .relations
                .iter()
                .filter(|r| {
                    r.carried_by_links()
                        && r.authority == Authority::Authored
                        && self.relation(t, r)
                })
                .filter(|r| {
                    let lt = crate::links::link_type(&t.name, r);
                    let pairs = crate::rights::own_writes_only(who, &lt.name);
                    lt.fields
                        .iter()
                        .filter(|f| {
                            f.name.as_str() == crate::links::FROM
                                || f.name.as_str() == crate::links::TO
                        })
                        .all(|f| field_access(who, &lt, f).writes())
                        && self.writes(&lt) != crate::rights::Admit::Nothing
                        && (pairs.iter()).all(|(f, v)| crate::rights::create_holds(who, &lt, f, v))
                        // A link of a holder of `writes_only` is made by an
                        // end its pairs hold, which only such a type has.
                        && (!self.write_holder(&lt)
                            || [Some(t), self.force.ty(&r.target)]
                                .into_iter()
                                .flatten()
                                .any(|d| matches!(self.writes(d), crate::rights::Admit::Only(_))))
                })
                .map(|r| r.name.clone())
                .collect(),
            only: one.into_iter().collect(),
            only_any: sets.into_iter().map(|(f, v)| (f, texts(&v))).collect(),
            writes_only: match self.check_writes_only(t) {
                Ok(()) => crate::rights::own_writes_only(who, &t.name)
                    .into_iter()
                    .collect(),
                Err(_) => Default::default(),
            },
        };
        let verbs = each(declared, |d| match &d.declaration {
            Declaration::Verb(v)
                if v.on == t.name
                    && self.callable(t, v)
                    && (!held || v.risk == Risk::Low || self.pinnable(t, Some(v)))
                    && self.writes_by(t, v) =>
            {
                Some(v.name.clone())
            }
            _ => None,
        });
        let view = (t.view.clone()).filter(|v| self.view_visible(v));
        // The hash of the shape as it is shown (024, extended).
        let whole = d.schema_hash.as_deref().unwrap_or_default();
        let mut schema_hash = crate::rights::shown_hash(who, t, view.is_some(), whole, find);
        // A hiding is described, so it moves the hash (006).
        if !told.is_empty() {
            let held = serde_json::json!([schema_hash, told]);
            schema_hash = lakelands_api::canonical::sha256_hex(&held);
        }
        Some(TypeDescription {
            // Told to one who reads every field it reads, as a set's
            // condition is (lakelands#1119).
            constraints: (t.constraints.iter())
                .filter(|c| {
                    let e = c.holds.typed().ok();
                    e.is_some_and(|e| {
                        self.reads_all(e.fields_read(), &t.name) && self.reads_stepping(t, &e)
                    })
                })
                .cloned()
                .collect(),
            // Told to one who reads every field it names, as a
            // constraint is; a set with one hidden field is left out.
            unique: (t.unique.iter())
                .filter(|u| self.reads_all(&u.fields, &t.name))
                .cloned()
                .collect(),
            name: t.name.clone(),
            // `describe_type` fills them; `describe` names them once.
            value_types: Vec::new(),
            description: t.description.clone(),
            label: t.label.clone(),
            language: t.language.clone(),
            view: view.map(|mut v| {
                v.keep_measures(|n| fields.iter().any(|f| &f.name == n));
                *v
            }),
            annotations: t.annotations.clone(),
            relations: t
                .relations
                .iter()
                .filter(|r| self.relation(t, r))
                .map(|r| relation_description(&t.name, r, who))
                .collect(),
            access: TypeAccess {
                // The key its records carry (lakelands#782).
                key: t.key_fields().to_vec(),
                // A valid time over a field its reader may not know of is not
                // named (024, extended).
                valid_from: (t.valid_from.clone()).filter(|v| fields.iter().any(|f| &f.name == v)),
                valid_to: (t.valid_to.clone()).filter(|v| fields.iter().any(|f| &f.name == v)),
                // Over the fields as shown: a masked field is not searchable
                // to its reader, nor is one it may not know of sourced (024).
                searchable: fields.iter().any(|f| f.searchable),
                field_meta: t.field_meta,
            },
            may,
            verbs,
            lineage: TypeLineage {
                sourced: (fields.iter()).any(|f| {
                    matches!(f.authority, Authority::Source | Authority::Shared)
                        || !f.admits.is_empty()
                }),
                insert_only: t.insert_only,
                refusal_causes: t.refusal_causes.clone(),
                head_only: t.head_only,
                retired_by: t.retired_by,
                view_of: t.view.as_ref().map(|v| v.source.clone()),
                renamed: vec![],
            },
            lifecycle: TypeLifecycle {
                version: d.version,
                schema_hash,
                sorted: vec![],
                chosen: vec![],
                building: vec![],
                sorted_whole: vec![],
                indexed: vec![],
                kept: None,
                // Of the fields as shown, as the hash is (024, extended).
                value_types: (fields.iter())
                    .filter_map(|f| f.ty.value_type.as_ref())
                    .filter_map(|n| Some((n.clone(), version_of(declared, n)?)))
                    .collect(),
            },
            fields,
            thinned: Vec::new(),
            stranded: 0,
            cut: Vec::new(),
            series: Vec::new(),
        })
    }

    /// Whether its principal is shown `v` and may call it: `describe`
    /// lists it.
    pub fn verb_shown(&self, v: &VerbDecl) -> bool {
        self.verb_description(v).is_some()
    }

    fn verb_description(&self, v: &VerbDecl) -> Option<VerbDescription> {
        let t = self.force.ty(&v.on)?;
        // A verb that waits for review is proposed, and a holder of `only`
        // proposes none that could move its pairs (051). One on a type not
        // shown would name it.
        let held = self.only_holder(t) && !self.pinnable(t, Some(v));
        let refused = (held && v.risk != Risk::Low) || !self.writes_by(t, v);
        if self.ty(&v.on).is_err() || !self.callable(t, v) || refused {
            return None;
        }
        Some(VerbDescription {
            name: v.name.clone(),
            on: v.on.clone(),
            scope: v.scope,
            // The payload is the caller's own input: every field of it is its to
            // write.
            payload: v
                .payload
                .iter()
                .map(|f| FieldDescription::of(f, Access::Write))
                .collect(),
            risk: v.risk,
            external: matches!(v.effect, VerbEffect::External { .. }),
            retires: matches!(v.effect, VerbEffect::Retire),
            // Whether the host binds it is the store's to say.
            executor: match &v.effect {
                VerbEffect::External { executor } => Some(ExecutorDescription {
                    name: executor.clone(),
                    bound: false,
                }),
                _ => None,
            },
            description: v.description.clone(),
        })
    }
}

/// A relation as the principal may see it: a link field it may not read
/// is described by its shape alone, as a type's own field is — never by
/// what it is computed from, what it means or how the host marked it
/// (`docs/decisions/024-probing-a-field-needs-the-right-to-read-it.md`).
fn relation_description(t: &TypeName, r: &RelationDecl, who: &Principal) -> RelationDecl {
    let link = crate::links::link_type(t, r);
    let mut r = r.clone();
    // A link field the principal may not know of is not described at all.
    r.fields
        .retain(|f| field_access(who, &link, f) != Access::None);
    for f in &mut r.fields {
        if !field_access(who, &link, f).reads() {
            f.shape_alone();
        }
    }
    r
}

#[cfg(test)]
mod tests;
