//! The find and get doors: a type's records, filtered, ordered and paged,
//! and one record by key.

use super::*;
use std::collections::HashMap;

use crate::purge::came_from;
use lakelands_api::engine::About;
use lakelands_api::seam::kept_name;
use lakelands_core::feed::Carries;

impl<'a> Reader<'a> {
    /// `find`.
    pub fn find(&self, ty: &TypeName, find: &Find) -> Result<Found> {
        // A page ordered first by a field the lake keeps no order index for
        // sorts the type: counted with its time, for `describe_type` to
        // tell, and never by a value (lakelands#1029).
        let whole = self.sorts_whole(ty, find);
        let started = std::time::Instant::now();
        let found = self.find_ordered(ty, find);
        if let (Some(field), Ok(_)) = (whole, &found) {
            let micros = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            let mut tally = lakelands_api::error::lock(&self.lake.sorted_whole);
            let (pages, took) = tally.entry((ty.clone(), field.clone())).or_default();
            (*pages, *took) = (*pages + 1, took.saturating_add(micros));
            drop(tally);
            self.lake.note_whole(ty, &field);
        } else if let Some(o) = find.order_by.first().filter(|o| o.by == OrderBy::Value) {
            // A page a kept view's key serves reads no order index, so the
            // field's index is not used
            // (`docs/decisions/103-a-filter-on-a-kept-view-narrows-by-the-group-key.md`
            // §A page in the group fields' order).
            if !self.served_by_key(ty, find) {
                self.lake.note_used(ty, &o.field);
            }
        }
        found
    }

    /// Whether `find`'s page of a kept view is read from the group key
    /// rather than an order index, under the filter and order a page in
    /// the remaining safe group fields' order admits (P3 of record 103).
    fn served_by_key(&self, ty: &TypeName, find: &Find) -> bool {
        let Ok(decl) = self.named_type(ty) else {
            return false;
        };
        // The page is the kept name's, whose key is the view's group
        // fields: the kept declaration is what `page_plain` reads.
        let Ok(Some((stored, _))) = self.kept(decl) else {
            return false;
        };
        let filter = find
            .filter
            .as_ref()
            .map(|c| self.named_sets(&decl.name, c, &[Place::Where]))
            .transpose();
        match filter {
            Ok(filter) => lakelands_core::engines::orders_by_group_key(
                &stored,
                filter.as_ref(),
                &find.order_by,
            ),
            Err(_) => false,
        }
    }

    /// The field a `find` orders first by, where the lake keeps no order
    /// index for it at the head: a type's own scalar field, by its value,
    /// on a page of records (041).
    fn sorts_whole(&self, ty: &TypeName, find: &Find) -> Option<FieldName> {
        let first = find.order_by.first().filter(|o| o.by == OrderBy::Value);
        let o = first.filter(|_| find.aggregate.is_none())?;
        let decl = (self.shape.ontology.ty(ty).ok()).filter(|d| d.view.is_none())?;
        let sortable =
            |f: &&FieldDecl| f.name == o.field && lakelands_api::seam::sortable(&f.ty.kind);
        let f = decl.fields.iter().find(sortable)?;
        let setting = self.shape.settings.get(&core_engines::sort_index_key(ty));
        let sorted = core_engines::sorted_fields(ty, decl, setting);
        // A field the lake chose an index for is not sorted whole, nor
        // one it is building.
        let chosen = self.view.chosen(ty).unwrap_or_default();
        let held = chosen.kept.contains(&f.name) || chosen.building.contains(&f.name);
        (!sorted.contains(&f.name) && !held).then(|| f.name.clone())
    }

    fn find_ordered(&self, ty: &TypeName, find: &Find) -> Result<Found> {
        let decl = self.named_type(ty)?.clone();
        // `brought_by` only counts; a view holds no provenance (lakelands#2198).
        if find.brought_by.is_some() {
            let paged = find.total || find.retired || find.cursor.is_some() || find.after.is_some();
            let paged = paged || find.offset.is_some() || !find.order_by.is_empty();
            if paged || !find.aggregate.as_ref().is_some_and(counts_only) {
                return Err(Error::invalid(Case::BroughtByCountsOnly));
            }
            if decl.view.is_some() {
                return Err(Error::invalid(Case::NoRecordsProvenance));
            }
        }
        // An aggregate and a count are over the set, under `whole_sets_only`
        // its whole or nothing (006).
        if find.aggregate.is_some() || find.total || find.retired {
            self.sight.check_whole_set(ty)?;
        }
        // A filter selects among the records, refused under
        // `key_or_listing_only` (109).
        if find.filter.is_some() {
            self.sight.check_key_or_listing(ty)?;
        }
        let params = self.bind_params(&decl, &find.params)?;
        for o in &find.order_by {
            if let Some((field, case)) = o.misfit() {
                let reason = Refusal::Invalid(Box::new(case.into()));
                return Err(Error::refused(field, reason));
            }
            // A view's records are computed at the read's position; none
            // has an event of its own to order by, nor a provenance (028,
            // extended).
            if o.by == OrderBy::Latest && decl.view.is_some() {
                let ty = Some(ty.clone());
                return Err(Error::invalid(Case::LatestNoChange { ty }));
            }
            if o.by != OrderBy::Value && decl.view.is_some() {
                let case = Case::NoRecordsProvenance;
                return Err(Error::invalid_at(&o.field, case));
            }
        }
        let filter = find
            .filter
            .as_ref()
            .map(|c| self.named_sets(&decl.name, c, &[Place::Where]))
            .transpose()?;
        let mut probed: Vec<FieldName> = filter
            .as_ref()
            .map(|e| core_derive::reads(e).into_iter().collect())
            .unwrap_or_default();
        let mut asked: Vec<(Expr, Vec<Place>)> = Vec::new();
        probed.extend(
            find.order_by
                .iter()
                .filter(|o| o.by != OrderBy::Latest)
                .map(|o| o.field.clone()),
        );
        if let Some(a) = &find.aggregate {
            let fields = a.measures.iter().flat_map(|m| m.field.iter().chain(&m.by));
            probed.extend(fields.cloned());
            // A field key probes its field; a named key, every field its
            // expression reads (024).
            let keys = aggregate::group_keys(&a.group_by).map_err(Error::invalid)?;
            for (name, expr) in keys {
                match expr {
                    None => probed.push(name),
                    Some(e) => {
                        let at = vec![Place::Group { name }];
                        let e = crate::declare::record_stands(decl.view.is_none(), e, &at)?;
                        probed.extend(core_derive::reads(&e));
                        asked.push((e, at));
                    }
                }
            }
        }
        self.sight.check_probe(&decl, probed.iter())?;
        for o in find.order_by.iter().filter(|o| o.by != OrderBy::Latest) {
            Self::steady_order(&decl, o.field.as_str())?;
            crate::declare::ordered_across(&self.shape.ontology, &decl, &o.field)?;
        }
        // What can never be evaluated is refused, once the reader is known
        // to read the fields it names (028, extended).
        for (e, at) in filter
            .iter()
            .map(|e| (e.clone(), vec![Place::Where]))
            .chain(asked)
        {
            crate::declare::evaluates(&e, &decl, &at)?;
            crate::declare::compared_across(&self.shape.ontology, &decl, &e)?;
        }
        let asked = find
            .after
            .as_ref()
            .map(|a| self.resume_after(&decl, find, a))
            .transpose()?;
        let skip = self.offset(find)?;
        if let Some(a) = &find.aggregate {
            // Counting alone holds no record: the count answers it.
            if counts_only(a) {
                let n = match &find.brought_by {
                    Some(source) => self.count_brought_by(&decl, filter.as_ref(), source)?,
                    None => self.count(&decl, filter.as_ref())?,
                };
                let n = Value::String(n.to_string());
                let values = a.measures.iter().map(|m| (m.name.clone(), n.clone()));
                return Ok(Found::Groups {
                    rows: vec![Group {
                        by: BTreeMap::new(),
                        values: values.collect(),
                        stranded: false,
                    }],
                    thinned: self.thinned(&decl)?,
                    stranded: self.stranded(ty),
                });
            }
            return self.aggregated(&decl, filter.as_ref(), a);
        }
        let limit = self.limit(find.limit, false)?;
        let find_read = read_of((&find.filter, &find.order_by, find.at.valid_at));
        let after = match &find.cursor {
            Some(c) => {
                let state = resume(c, "find", Some(ty), &params)?;
                let after = state.after.clone();
                // A cursor holds one sort value per key of the order its
                // first page was read in; under another number of keys it
                // places no page, and is refused before anything compares.
                if after
                    .as_ref()
                    .is_some_and(|(v, _)| v.len() != find.order_by.len())
                {
                    return Err(Error::invalid(Case::CursorOtherOrder));
                }
                same_read(&state, &find_read)?;
                after
            }
            None => asked,
        };
        let row = |r: StoredRecord| ((Self::sort_values(&find.order_by, &r), r.key.clone()), r);
        let mut keyed: Vec<(SortKey, StoredRecord)> = if let Some((stored, whole)) =
            self.kept(&decl)?
        {
            // A kept view's page is the engine's, as a stored type's.
            let faces = self.differing(&stored, &decl.name, whole)?;
            let faces = faces.into_iter().filter_map(|(_, w)| w);
            let differ = whole.then(|| faces.collect::<Vec<_>>());
            let page = |after, want| {
                let (f, o) = (filter.as_ref(), &find.order_by);
                self.kept_rows(&stored, &decl.name, f, o, differ.as_deref(), after, want)
            };
            let after = Self::skipped(&find.order_by, after, skip, &page)?;
            page(after, limit + 1)?.into_iter().map(row).collect()
        } else if decl.view.is_some()
            || self
                .sight
                .narrows_reading(&decl.name, find.order_by.iter().map(|o| &o.field))
        {
            // A view's records are computed from its source, whole, and
            // settings a reader may not be told, and a field a hiding
            // lowers, are ordered as told.
            let all = self.records(&decl, filter.as_ref())?;
            let mut keyed: Vec<_> = all.into_iter().map(row).collect();
            keyed.sort_by(|a, b| Self::compare((&find.order_by, Some(&decl)), &a.0, &b.0));
            if let Some(after) = &after {
                keyed.retain(|(k, _)| {
                    Self::compare((&find.order_by, Some(&decl)), k, after) == Ordering::Greater
                });
            }
            keyed.drain(..skip.min(keyed.len()));
            keyed
        } else {
            let page = |after, want| self.page(&decl, filter.as_ref(), &find.order_by, after, want);
            let after = Self::skipped(&find.order_by, after, skip, &page)?;
            let rows = page(after, limit + 1)?;
            rows.into_iter().map(row).collect()
        };
        let more = keyed.len() > limit;
        keyed.truncate(limit);
        let next_cursor = keyed.last().filter(|_| more).map(|(k, _)| {
            encode(&CursorState {
                at: self.position,
                after: Some(k.clone()),
                offset: 0,
                params: params.clone(),
                door: "find".into(),
                ty: Some(ty.clone()),
                of: find_read.clone(),
                now: Some(self.now),
                stage: None,
                unranked: None,
            })
        });
        let rows = keyed
            .into_iter()
            .filter_map(|(_, r)| self.sight.visible(&decl, &r, find.with_meta))
            .collect();
        // Counted at the same position, so every page of a walk agrees.
        let total = (find.total)
            .then(|| self.count(&decl, filter.as_ref()))
            .transpose()?;
        let retired = (find.retired)
            .then(|| self.retired_count(&decl, filter.as_ref(), total))
            .transpose()?;
        Ok(Found::Records {
            rows,
            next_cursor,
            total,
            retired,
            thinned: self.thinned(&decl)?,
            stranded: self.stranded(ty),
        })
    }

    /// How many records `filter` selects that `source` brought, by the
    /// purge's rule over each as `find` with `with_meta` shows it.
    fn count_brought_by(
        &self,
        decl: &TypeDecl,
        filter: Option<&Expr>,
        source: &lakelands_api::SourceId,
    ) -> Result<u64> {
        let mut n = 0;
        self.each_member(decl, filter, COUNT_PAGE, |r| {
            let shown = self.sight.visible(decl, r, true);
            n += u64::from(shown.is_some_and(|r| came_from(&r.fields, &r.meta, source)));
            Ok(())
        })?;
        Ok(n)
    }

    /// The rows `find` skips before its page: none unless it names an
    /// `offset`, which is refused beside a cursor, an `after` or an
    /// aggregate (each already says where the answer starts, or has no
    /// rows), and past the lake's `max_offset` as too large; `total` and
    /// `retired` are refused beside an aggregate too
    /// (`docs/decisions/045-a-table-reads-a-page-and-its-total.md`).
    fn offset(&self, find: &Find) -> Result<usize> {
        if find.total && find.aggregate.is_some() {
            return Err(Error::invalid(Case::TotalWithAggregate));
        }
        if find.retired && find.aggregate.is_some() {
            return Err(Error::invalid(Case::RetiredWithAggregate));
        }
        let Some(skip) = find.offset else {
            return Ok(0);
        };
        let beside = [
            (find.cursor.is_some(), "cursor"),
            (find.after.is_some(), "after"),
            (find.aggregate.is_some(), "aggregate"),
        ];
        if let Some((_, other)) = beside.iter().find(|(given, _)| *given) {
            let other = (*other).to_owned();
            return Err(Error::invalid(Case::OffsetBeside { other }));
        }
        let max = self.lake.limits.max_offset;
        if skip > max {
            return Err(Error::refused(
                Some("offset".into()),
                Refusal::TooLarge { max },
            ));
        }
        Ok(skip as usize)
    }

    /// The sort position after the first `skip` rows `page` reads in
    /// `order` after `after`, read a page at a time and dropped, so an
    /// offset holds a page whatever it skips.
    fn skipped(
        order: &[Order],
        mut after: Option<SortKey>,
        mut skip: usize,
        page: &impl Fn(Option<SortKey>, usize) -> Result<Vec<StoredRecord>>,
    ) -> Result<Option<SortKey>> {
        while skip > 0 {
            let want = skip.min(COUNT_PAGE);
            let rows = page(after.clone(), want)?;
            if let Some(last) = rows.last() {
                after = Some((Self::sort_values(order, last), last.key.clone()));
            }
            if rows.len() < want {
                break;
            }
            skip -= want;
        }
        Ok(after)
    }

    /// The sort position a caller's `after` names, each value in its
    /// field's canonical form, so it resumes exactly where a cursor holding
    /// the same row would. Refused as invalid, naming the member, beside a
    /// cursor or an aggregate, with a value count other than `order_by`'s,
    /// or with a value the key's field cannot hold.
    fn resume_after(&self, decl: &TypeDecl, find: &Find, a: &ReadAfter) -> Result<SortKey> {
        if find.cursor.is_some() {
            return Err(Error::invalid(Case::AfterWithCursor));
        }
        if find.aggregate.is_some() {
            return Err(Error::invalid(Case::AfterWithAggregate));
        }
        if a.values.len() != find.order_by.len() {
            let (values, keys) = (a.values.len(), find.order_by.len());
            return Err(Error::invalid(Case::AfterCount { values, keys }));
        }
        let mut values = Vec::with_capacity(a.values.len());
        for (i, (v, o)) in a.values.iter().zip(&find.order_by).enumerate() {
            let unfit = |why: Case| {
                let (index, field, why) = (i, o.field.clone(), Box::new(why));
                Error::invalid_at(&o.field, Case::AfterUnfit { index, field, why })
            };
            let v = match (o.by, v) {
                (_, Value::Null) => Value::Null,
                (OrderBy::Latest, Value::Number(n)) if n.is_u64() => v.clone(),
                (OrderBy::Latest, _) => {
                    return Err(unfit(Case::PositionNotInteger));
                }
                (OrderBy::KnownAt | OrderBy::SeenAt, Value::String(t)) => {
                    let value = || Case::NotDateTime { value: t.clone() };
                    let t = Timestamp::parse(t).map_err(|_| unfit(value()))?;
                    Value::String(t.to_string())
                }
                (OrderBy::KnownAt | OrderBy::SeenAt, _) => {
                    return Err(unfit(Case::InstantNotText));
                }
                (OrderBy::Value, v) => match decl.field(&o.field) {
                    Some(f) => {
                        let vt =
                            f.ty.value_type
                                .as_ref()
                                .and_then(|n| self.shape.ontology.value_types.get(n.as_str()))
                                .map(|e| &e.decl);
                        lakelands_core::value::check(v, &f.ty, vt).map_err(unfit)?
                    }
                    None => v.clone(),
                },
            };
            values.push(v);
        }
        Ok((values, a.key.clone()))
    }

    /// `find`'s aggregate over the records `filter` holds for, folded into
    /// their groups as they are read.
    fn aggregated(&self, decl: &TypeDecl, filter: Option<&Expr>, a: &Aggregate) -> Result<Found> {
        let named = |e: Said| {
            Error::invalid(e.within(Place::Aggregate {
                name: decl.name.clone(),
            }))
        };
        let mut grouping = aggregate::grouping(a, self.now)
            .map_err(named)?
            .over(Some(decl));
        let mut done = false;
        // A link's ends are judged a page at a time, as a count reads them:
        // the window's keys are answered by the engine, which holds no
        // end, so a window over them would count links a page refuses.
        if self.kept(decl)?.is_none() && decl.view.is_none() && !self.sight.judges_ends(decl) {
            // A window's aggregate gathers the window's keys, sorts them
            // and reads them by key; past `limits.window_keys` it takes
            // the other side, having lost only the counts
            // (`docs/decisions/097-a-read-in-a-window-walks-its-window.md`
            // §The window's road, §Past the bounds).
            let bounded = self.with_bound(decl, filter);
            let push = bounded.filter(|e| !self.store_only(decl, e));
            let admit = self.sight.admit(&decl.name);
            match admit.scanned() {
                None => done = true,
                Some((equal, equal_any)) => {
                    let ceiling = u64::from(self.lake.limits.window_keys);
                    let scan = Scan {
                        filter: push,
                        equal,
                        equal_any,
                        valid_at: self.valid_at_for(decl),
                        retired: self.retired.get(),
                        restricted: self.sight.sees_restricted(),
                        ..Default::default()
                    };
                    if let Some((window, Some(first))) = self.window_choice(decl, &scan, ceiling)? {
                        done = self.window_aggregate(
                            decl,
                            &window,
                            &scan,
                            first,
                            ceiling,
                            &mut grouping,
                        )?;
                    }
                }
            }
        }
        if !done {
            self.each_member(decl, filter, COUNT_PAGE, |r| {
                grouping.add((&r.fields, Some(&r.meta)), Some(self.told()));
                Ok(())
            })?;
        }
        let mut groups = aggregate::answer(grouping, a).map_err(named)?;
        // A sum, minimum, maximum, first or last of a decimal field whose
        // value type declares a scale answers at that scale, so a sum over
        // nothing is `0.00` and not `0`.
        for m in &a.measures {
            if matches!(m.func, AggFunc::Count | AggFunc::Avg) {
                continue;
            }
            let Some(scale) = m
                .field
                .as_ref()
                .and_then(|f| decl.field(f))
                .and_then(|f| f.ty.value_type.as_ref())
                .and_then(|vt| self.shape.ontology.value_types.get(vt.as_str()))
                .and_then(|vt| vt.decl.scale)
            else {
                continue;
            };
            for g in &mut groups {
                if let Some(Value::String(s)) = g.values.get_mut(&m.name)
                    && let Ok(mut d) = s.parse::<rust_decimal::Decimal>()
                    && d.scale() <= scale
                {
                    d.rescale(scale);
                    *s = d.to_string();
                }
            }
        }
        Ok(Found::Groups {
            rows: groups,
            thinned: self.thinned(decl)?,
            stranded: self.stranded(&decl.name),
        })
    }

    /// Whether this reader may read records of `ty` by key: the gate of
    /// [`Self::get`] before any key, its view's parameters apart (119).
    pub fn may_read(&self, ty: &TypeName) -> Result<()> {
        self.named_type(ty).map(drop)
    }

    /// The record `key` of `ty` as the head holds it, retired or not, where
    /// [`Self::get`] answers it to this reader, who then follows its
    /// changes and so hears of its retirement.
    fn may_follow(&self, ty: &TypeName, key: &RecordKey) -> Option<StoredRecord> {
        let get = Get {
            key: key.clone(),
            with_meta: false,
            params: Default::default(),
            at: Default::default(),
        };
        let decl = self.named_type(ty).ok()?;
        let retired = self.retired.replace(true);
        let held = self.held_by_key(decl, &get);
        self.retired.set(retired);
        let held = held.ok().flatten()?;
        self.sight.visible(decl, &held, false).map(|_| held)
    }

    /// `get`.
    pub fn get(&self, ty: &TypeName, get: &Get) -> Result<Record> {
        let decl = self.named_type(ty)?.clone();
        self.held_by_key(&decl, get)?
            .and_then(|r| self.sight.visible(&decl, &r, get.with_meta))
            .ok_or_else(|| Error::NotFound {
                missing: Missing::Record {
                    ty: ty.clone(),
                    key: get.key.clone(),
                },
            })
    }

    /// The record `get` names of the type `decl` declares, before its
    /// fields are judged.
    fn held_by_key(&self, decl: &TypeDecl, get: &Get) -> Result<Option<StoredRecord>> {
        let ty = &decl.name;
        self.bind_params(decl, &get.params)?;
        let stored = if let Some(kept) = self.kept(decl)? {
            self.kept_by_key(ty, kept, std::slice::from_ref(&get.key))?
                .pop()
        } else if decl.view.is_some() {
            let found = (self.records(decl, None)?.into_iter()).find(|r| r.key == get.key);
            // A group the view left out is refused, naming the innermost
            // view that left one out; a view that left none out itself
            // but read through one that did cannot say a key is not there.
            let omitted = self.omitted.borrow();
            let own = omitted.iter().find(|(v, _)| v == ty);
            let left = (own.is_none_or(|(_, keys)| keys.contains(&get.key)))
                .then(|| omitted.first().map(|(ty, _)| ty.clone()))
                .flatten();
            drop(omitted);
            if let (None, Some(ty)) = (&found, left) {
                let position = self.position;
                return Err(Error::invalid(Case::StrandedAtHeadOnly { ty, position }));
            }
            found
        } else {
            let held = self.at_read(ty, self.view.get(ty, &get.key)?.into_iter().collect())?;
            let ends = self.admitted_ends(decl, &held)?;
            let mut held = held.into_iter().zip(ends);
            let found = held.find(|(r, ends)| *ends && self.live(decl, r));
            // A key a thinning took is refused, naming its horizon (102).
            if found.is_none()
                && let Some(before) = self.view.thinned_at(ty, &get.key)?
            {
                let (ty, key) = (ty.clone(), get.key.clone());
                return Err(Error::invalid(Case::Thinned { ty, key, before }));
            }
            found.map(|(r, _)| r)
        };
        // A read that admits retired records ([`Self::may_follow`]) answers
        // one as it was held, which `visible` would take for not there.
        Ok(stored.map(|mut r| {
            r.retired &= !self.retired.get();
            r
        }))
    }

    /// What a judged poll asks of this reader.
    pub fn follower(&self) -> Result<Follower<'_, 'a>> {
        Ok(Follower {
            reader: self,
            renames: self.lake.renames(Some(self.view.as_ref()))?,
            types: HashMap::new(),
            records: HashMap::new(),
        })
    }
}

/// A reader of the change feed: which events it is told, every type and
/// record judged once
/// (`docs/decisions/004-the-change-feed-is-the-log.md` §A poll is judged
/// as its reader).
pub struct Follower<'r, 'a> {
    reader: &'r Reader<'a>,
    renames: Vec<Renamed>,
    types: HashMap<TypeName, bool>,
    records: HashMap<(TypeName, RecordKey), Option<StoredRecord>>,
}

impl Follower<'_, '_> {
    /// Whether it is told an event at `at`: it may read each type the event
    /// is `about` and get each record, and the event `carries` nothing the
    /// reader is not shown. An event about no type is the lake's, told only
    /// to one who reads everything.
    pub fn follows(&mut self, at: Position, about: &[About], carries: &Carries<'_>) -> bool {
        about.iter().all(|a| match (&a.ty, &a.key) {
            (None, _) => false,
            (Some(ty), None) => self.reads(ty),
            (Some(ty), Some(key)) => self.record(ty, key).is_some(),
        }) && self.shown(at, carries)
    }

    fn reads(&mut self, ty: &TypeName) -> bool {
        let read = || self.reader.may_read(ty).is_ok();
        *self.types.entry(ty.clone()).or_insert_with(read)
    }

    fn record(&mut self, ty: &TypeName, key: &RecordKey) -> Option<&StoredRecord> {
        if !self.reads(ty) {
            return None;
        }
        let of = (ty.clone(), key.clone());
        let judged = || self.reader.may_follow(ty, key);
        self.records.entry(of).or_insert_with(judged).as_ref()
    }

    /// Whether what an event at `at` carries is what the reader is shown at
    /// the head. A name a later migration took from a field, or from its
    /// type, is held: what bears it now is another.
    fn shown(&mut self, at: Position, carries: &Carries<'_>) -> bool {
        let reader = self.reader;
        let sight = &reader.sight;
        let moved = |r: &Renamed, ty: &TypeName, f: &FieldName| {
            r.at > at
                && r.ty == *ty
                && (r.to.is_some() || r.renames.iter().any(|(old, _)| old == f))
        };
        match carries {
            Carries::Nothing => true,
            Carries::Reason => sight.sees_restricted(),
            Carries::Fields { ty, key, fields } => {
                let kept = |f: &FieldName| !self.renames.iter().any(|r| moved(r, ty, f));
                fields.iter().all(|(f, _)| kept(f))
                    && reader.named_type(ty).is_ok_and(|decl| {
                        let held = self.record(ty, key);
                        held.is_some_and(|r| sight.shows_change(decl, r, fields.iter().copied()))
                    })
            }
            Carries::Filled {
                ty,
                fields,
                rekeyed,
            } => {
                let shown = |f: &FieldName| {
                    !self.renames.iter().any(|r| moved(r, ty, f))
                        && (reader.named_type(ty).ok())
                            .and_then(|d| Some((d, d.field(f)?)))
                            .is_some_and(|(d, f)| sight.shows_everywhere(d, f))
                };
                fields.iter().all(shown)
                    && rekeyed.iter().all(|k| self.record(&k.ty, &k.to).is_some())
            }
            Carries::ValuesOf { value_type, types } => types.iter().all(|ty| {
                reader.named_type(ty).is_ok_and(|d| {
                    let of = |f: &&FieldDecl| f.ty.value_type.as_ref() == Some(*value_type);
                    let mut of = d.fields.iter().filter(of).peekable();
                    of.peek().is_some() && of.all(|f| sight.shows_everywhere(d, f))
                })
            }),
        }
    }
}

/// What a read says of the records a thinning took
/// (`docs/decisions/102-a-thinned-series-keeps-its-roll-ups.md` §A read
/// says what it can no longer answer). The acts and the stranded marks
/// are read at the head, whatever the read's position, and never as a
/// value.
impl Reader<'_> {
    /// The acts that thinned `decl`'s type, or a view's sources through
    /// every view between, oldest first.
    pub(super) fn thinned(&self, decl: &TypeDecl) -> Result<Vec<lakelands_api::read::ThinnedAct>> {
        let (mut acts, mut seen, mut next) = (Vec::new(), BTreeSet::new(), vec![decl.name.clone()]);
        while let Some(ty) = next.pop() {
            let o = &self.shape.ontology;
            match o.ty(&ty).ok().and_then(|d| d.view.as_deref()) {
                _ if !seen.insert(ty.clone()) => {}
                Some(v) => next.extend(
                    (v.merge.iter().map(|m| &m.source))
                        .chain([&v.source])
                        .cloned(),
                ),
                None => acts.extend(self.view.thinned_acts(&ty)?),
            }
        }
        acts.sort_by_key(|a| a.through);
        Ok(acts)
    }

    /// The groups of the kept view `view` stranded at the head on this
    /// reader's face, each with the copy of the time-zone database a make
    /// carried it under, where one did. None unless a source was thinned.
    pub(super) fn stranded_marks(
        &self,
        view: &TypeName,
    ) -> Result<BTreeMap<RecordKey, Option<String>>> {
        let mut marks = BTreeMap::new();
        let decl = self.named_type(view)?;
        if self.thinned(decl)?.is_empty() {
            return Ok(marks);
        }
        let head = self.lake.engine.view(None)?;
        if kept::state(head.as_ref(), view)?.is_none_or(|s| s.stranded == [0, 0]) {
            return Ok(marks);
        }
        let (face, kept) = (usize::from(self.sight.sees_restricted()), kept_name(view));
        // A holder is told only of the groups its pairs admit (051).
        let admit = self.sight.admit(view);
        crate::lake::walk(head.as_ref(), &kept, false, |r| {
            // A stranded group may be bare, so its pairs are held on the
            // kept record's group fields, not on what a page would show.
            if let Some(cut) = kept::mark(&r, face)
                && admit.holds(&r.fields)
            {
                marks.insert(r.key, cut);
            }
            Ok(())
        })?;
        Ok(marks)
    }

    /// `records`, a computation of `view`, without the groups stranded at
    /// the head: their members are gone, so a computation answers them
    /// short, and a stranded group answers at the head alone. Which were
    /// left out is kept for the page and for `get`.
    pub(super) fn unstranded(
        &self,
        view: &TypeName,
        mut records: Vec<StoredRecord>,
    ) -> Result<Vec<StoredRecord>> {
        let marks = self.stranded_marks(view)?;
        if !marks.is_empty() {
            records.retain(|r| !marks.contains_key(&r.key));
            let keys = marks.into_keys().collect();
            self.omitted.borrow_mut().push((view.clone(), keys));
        }
        Ok(records)
    }

    /// The page's `stranded`: the groups of `ty` a computation left out,
    /// or else those of the views it read through.
    fn stranded(&self, ty: &TypeName) -> Option<u64> {
        let omitted = self.omitted.borrow();
        let count = |(_, keys): &(TypeName, BTreeSet<RecordKey>)| keys.len() as u64;
        let own = omitted.iter().find(|(v, _)| v == ty).map(count);
        own.or_else(|| omitted.iter().map(count).reduce(|a, b| a + b))
    }
}

/// Whether an aggregate is one or more plain `count()` measures, ungrouped.
fn counts_only(a: &Aggregate) -> bool {
    a.group_by.is_empty()
        && !a.measures.is_empty()
        && a.measures
            .iter()
            .all(|m| m.func == AggFunc::Count && m.field.is_none() && m.by.is_none())
}
