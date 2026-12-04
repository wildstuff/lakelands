//! The rights grid (lakelands#962): a reader is answered alike by two twin
//! lakes that differ only in what it is not shown, at every door, to the
//! byte (`docs/decisions/006-grants-not-roles.md`,
//! `docs/decisions/024-probing-a-field-needs-the-right-to-read-it.md`,
//! `docs/decisions/051-a-grant-may-admit-only-some-records.md`).
//!
//! A cell is a feature, a reader and a door. Each twin pair is one script
//! run twice, so the two logs hold the same events in the same order. In
//! a pair of values the part it hides is written otherwise in the second
//! lake, each record its own value, ordered one way in the first and the
//! other way in the second. In a pair of existence the second lake holds
//! the hidden records and the links that reach them under the vault, each
//! one record of a type no reader is shown, so that they are not there at
//! all. The owner, who is shown everything, is the
//! control: at a door that shows the hidden part its two answers must
//! differ, or the twin hides nothing there. A red cell names its feature,
//! reader, door and record, and the first place the two answers part. A
//! cell red for an open issue is listed in [`KNOWN`] with that issue, and
//! must stay red until its fix removes it.
//!
//! The features stand on one lake beside the plain claims, trips and
//! links, and a retired claim of each hidden owner's, held where `c9`
//! is, which a count of the retired must not tell: a set of a set over
//! each hidden field, a relation matched on
//! values, and one under a condition over the hidden field, a relation
//! whose target is a link type, and a view over a
//! valid-timed type, the same view kept with a valid time of its own and
//! a view of it that merges the type in, each read at a valid time. Each asks the doors that read
//! it, of the records the hidden part reaches through it. The write doors
//! come after every read, each of every reader in turn: a reference to the
//! hidden record, written or computed, and a verb that reads across a
//! reference into it are among them, a call on a link, and the accept and
//! reject of the owner's proposals, of a record and of a call on a link.
//! A call on a link comes before the unlinking, which retires the link. A
//! report is compared without the counts it keeps whole.
//!
//! Three pairs are of the ontology, of values only (lakelands#1074): the
//! twins declare the same names, otherwise only in what a reader is not
//! shown. After the writes each reader asks the declaration doors with the
//! type as it knows it and a field of its own, and with what the pair
//! hides under the names it bears; the owner's `describe` and
//! `describe_type` before and after must keep what the reader is not shown
//! (lakelands#917).

use lakelands_api::LakeId;
use lakelands_api::write::Change;
use lakelands_api::write::WriteOpts;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::conformance::fixture;
use crate::conformance::fixture::{doors, owner, source_record};
use crate::conformance::prelude::*;
use Door::*;
use Feature::*;
use Hidden::*;

check!(
    GRID = the_rights_grid_holds_over_every_feature,
    "006, 024 and 051 (lakelands#962): on twin lakes that differ only in a held record, another's record, another's link, a link to a trip another's `only` keeps, a claim's field one twin marks `sensitive`, a field kept from a reader or a type kept from a reviewer, either in its values (each record its own, ordered one way in one lake and the other way in the other) or in whether it is there at all (the second lake holding it, and each link that reaches it, as one record of a type no reader is shown), each reader not shown that part, every one of them holding `review` and `ingest` so that those doors reach the part (without `restricted`, `only` on a type, on a link type and on an end's type, masked, at `none` and `write_only` on a field, `review` and `schema` kept from a type) is answered alike to the byte by `get`, `get` as of a position, `find` with rows, total and its count of the retired, over a held claim and one of another's that are retired beside the hidden ones (lakelands#1024), a count and a group, a `where` and an order on the hidden field and its sum, min and max, a lexical and a vector search, a pattern's rows, graph, path, degree and components, `describe` and `describe_type`, the proposals listed, unfiltered, of a pair that hides a link as well, where the owner proposed a call on each link with its label, and the preview of a migration that makes the hidden field a number, sent as its author is shown the type, and of the value type of the hidden texts tightened, and through each feature that reaches the part: a set of a set over the hidden field, read by `find`, a count, a group and an order; a set of a kept view of the claims' totals by owner (lakelands#1185), read by `find` and a count; a relation matched on owners, and one under a condition over the hidden field, each walked, a path taken over it and measured by degree and components, but toward the one claim of an owner, which no other is a peer of; a relation whose target is the link type, its links read at every door; and a view over valid-timed trips and the same view kept with a valid time of its own (lakelands#910), each read at a valid time by `find`, a count, a group, a `where` and an order, and a total of the view that merges the trips in (lakelands#911), read at a valid time by `find` and a count, as is a trip whose valid time alone the twins hold otherwise, to a reader that reads it masked and to one that holds it and the kept view's valid time at `none`; after every read each reader writes, the owner last: the hidden field again, a link to the hidden record and from it, its unlinking and a link ingested, a verb's call, on a link too, and one whose `requires` reads the hidden field across a ticket's reference, a reference to it written and one computed from its key, a proposed retirement, an accept and a reject of the owner's proposal to write the hidden record again and of its call on the hidden link, and a retirement, each answered alike; on twins of the ontology that declare the same names, differing in a claim's derived field's type, description and expression and its link's field's type and description, kept from a reader holding `schema`, in a trip's verb's assignment and `requires` and its trigger's `when`, kept from that reviewer kept from trips and from one kept from them without `schema`, and in the body of a function computing a trip's field and the `one_of` of that field's value type, kept from the latter, `describe` and `describe_type` answer alike, and so do, after the writes, the claim or the trip declared again as the reader knows it with a field of its own, a verb and a trigger moved onto the claim and the function declared anew under the hidden names, the two applied together, first as a dry run, and the named alone, each proposed so, and the type previewed and proposed as a migration; and, beside the claim's `blind` the pair differs in, which its `sensitive` marks, so that a reader at `masked`, `none` or `write_only` is shown it on neither twin, and a description, which keeps the member as its shape (104), parts the pair on its own, while a declaring door that sends a declaration deriving the field is refused to each of them as not granted, naming the field, which the owner's `describe` after the doors shows, while the owner's `describe`, and `describe_type` of the pair's types, read before those doors and before the owner declares, stay as they were but for a reader's own field, the head, the version and the hash (lakelands#917); the owner's answers differ at each of the 528 cells counted, each of those whose door shows the hidden part among them, so no twin is blind; twins whose logs part outside what they hide, in an event's kind, type, key or value, are a broken fixture, a set's memberships aside, which follow from the records; an instant the store stamps from its clock is compared by its rank among its answer's own, a fixture field bearing such a name refused, and the head an answer was read at, which those memberships move, is left out, with a proposal's id, which is a position, and the delivery the store names an ingest by, which is one too, and how far a write's consequences reach, which a write tells on purpose (006: that something reacted), as an upsert in a pair of existence is not asked, a create on a free key, which a write tells on purpose too (006: what a holder's write tells), and a report's counts are left out, which 006 keeps whole on purpose, with what follows from them (`lossless`, `fits`, `more` and the report's id); the feed, the log as the host reads it, answers no principal and is no door of the grid; so a leak through an instant's absolute value, the head, a write's reach, a free key or a report's count is out of the grid's reach, and a declaration read of the hidden field is refused by a declaring door as not granted on it, naming it, on either twin (the one hiding it has no field to resolve the derivation against), so a door that skips the author-scope step reddens there (lakelands#1835)",
    given
);

/// Cells red for an open issue, by the start of their name, and the
/// issue; none is open now. A cell listed must be red; one that holds is
/// removed by its fix.
const KNOWN: &[(&str, u32)] = &[];

/// The cells whose owner's answers differ between the twins.
const CONTROLS: usize = 528;

/// The link type of `claim.on_trip`.
const LINK: &str = "sys.link.claim.on_trip";

/// The link type of `memo.about`, whose target is [`LINK`].
const MEMO_LINK: &str = "sys.link.memo.about";

/// The view over the trips, and the valid time it is read at, after
/// every trip's `since`.
const VIEW: &str = "trip_names";

/// The same view kept, with a valid time of its own, the first `since`
/// of its group.
const KEPT: &str = "trip_kept";

/// A total of [`VIEW`] with the trips merged in, ungrouped.
const MERGED: &str = "trip_merged";

/// The claims' totals by owner, kept, and the set of the owners whose
/// total is large (lakelands#1185).
const OWNERS: &str = "claim_owners";
const SINCE: &str = "2020-01-01T00:00:00Z";
const VALID_AT: &str = "2021-01-01T00:00:00Z";

/// The `since` the second twin of [`Since`] holds for `t2`, after the
/// valid time.
const LATER: &str = "2022-01-01T00:00:00Z";

/// The type the second lake of a pair of existence holds the hidden records
/// and links under, each one record of it; every reader but the owner has
/// it at `none`.
const VAULT: &str = "vault";

/// Every record's key, in the order its hidden values follow.
const KEYS: [&str; 16] = [
    "t1",
    "t2",
    "c1",
    "c2",
    "c3",
    "c9",
    "c1:t1",
    "c2:t1",
    "c3:t1",
    "c9:t1",
    "c1:t2",
    "m1:c1%3At1",
    "m2:c2%3At1",
    "m9:c9%3At1",
    "r:c9",
    "r:c2",
];

/// The value twin `b` holds for `v` of the record `key` where it is hidden:
/// each record its own, in the order of [`KEYS`] in the first twin and the
/// other way in the second.
fn hidden_value(v: &Value, key: &str, b: bool) -> Value {
    let i = KEYS.iter().position(|k| *k == key).unwrap_or_default();
    let (up, down) = (i as u8, (KEYS.len() - 1 - i) as u8);
    match (v, b) {
        (Value::String(_), false) => json!(format!("alpha {}", (b'a' + up) as char)),
        (Value::String(_), true) => json!(format!("sigma {}", (b'a' + down) as char)),
        (Value::Number(_), false) => json!(1000 + i),
        (Value::Number(_), true) => json!(2000 - i),
        (_, false) => json!([f64::from(up) / 10.0, 1.0]),
        (_, true) => json!([1.0, f64::from(up) / 10.0]),
    }
}

/// What a twin pair hides: the part its two lakes differ in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hidden {
    /// `c9`, held, and its link.
    Hold,
    /// Bob's `c2` and its link.
    Bobs,
    /// The link of bob's `c2`, by bob.
    BobsLink,
    /// `t2`, which an `only` on `trip` does not admit, and `c1`'s link to it.
    OtherTrip,
    /// Every claim's `secret`.
    Secret,
    /// Every trip and every link.
    TripKept,
    /// `t2`'s `since`: before the valid time in the first twin, after it in
    /// the second.
    Since,
    /// As declared, the claim's `hush`, its description and what derives
    /// it, and the claim's link's `grade`, its type and its description.
    Shape,
    /// The trip's verb `stamp`, what it sets and requires, and its trigger
    /// `rung`, when it fires.
    Acts,
    /// The function `toned` that computes the trip's `loud`, its body, and
    /// the value type of `loud`, the values it is one of.
    Beside,
    /// The claim's `blind`, which one twin declares `sensitive` and the
    /// other not: a declaration that derives it reads a field a reader at
    /// `masked`, `none` or `write_only` may not read.
    Blind,
}

const HIDDEN: [Hidden; 11] = [
    Hold, Bobs, BobsLink, OtherTrip, Secret, TripKept, Since, Shape, Acts, Beside, Blind,
];

/// What a target's record is of: the plain lake, or a feature atop it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Feature {
    /// The claims, trips and links alone.
    Plain,
    /// A set whose `where` names a set over the hidden field.
    SetOfSet,
    /// A relation matched on values: the claims of one owner.
    DerivedRelation,
    /// A relation matched on values under a condition over the hidden
    /// field: the claims of one owner whose `secret` sorts after.
    ConditionalEdge,
    /// A relation whose target is a link type: a memo on a claim's link.
    LinkOfLink,
    /// A view over the valid-timed trips, read at a valid time.
    ViewValid,
    /// The same view kept, with a valid time of its own, read at one.
    ViewKept,
    /// A view merging the trips into a view of them, read at a valid time.
    ViewMerged,
    /// A set of a kept view of the claims, read by its name.
    SetOfView,
    /// The declarations themselves: described, and sent again by the
    /// declaration doors.
    Ontology,
}

impl Feature {
    /// Whether `door` reads the feature, about a number where `num`: a
    /// write asks the plain lake, of a number only across a reference.
    fn asks(self, door: Door, num: bool) -> bool {
        if self == Ontology || DECLARING.contains(&door) {
            return self == Ontology
                && (DECLARING.contains(&door) || matches!(door, Describe | DescribeType));
        }
        if WRITES.contains(&door) {
            return self == Plain && (!num || door == Across);
        }
        match self {
            Plain => !num || matches!(door, Group | Where | Order | Fold | Matches),
            SetOfSet => matches!(door, Rows | Count | Group | Order),
            DerivedRelation | ConditionalEdge => {
                matches!(door, Graph | Path | Degree | Components)
            }
            LinkOfLink => true,
            ViewValid | ViewKept => matches!(door, Get | Rows | Count | Group | Where | Order),
            // One total, with no field of the trip's to group, filter or order by.
            ViewMerged | SetOfView => matches!(door, Rows | Count),
            Ontology => false,
        }
    }

    /// The type a measure starts at and the relation a walk takes.
    fn walk(self) -> (&'static str, &'static str) {
        match self {
            DerivedRelation => ("claim", "peer"),
            ConditionalEdge => ("claim", "alike"),
            LinkOfLink => ("memo", "about"),
            _ => ("claim", "on_trip"),
        }
    }
}

/// A record a door is asked of: the feature it is of, its type, its key
/// and the text field the twins hold otherwise.
type Target = (Feature, &'static str, &'static str, &'static str);

impl Hidden {
    /// Whether the twins differ in `field` of the record `key` of `ty`; an
    /// owner's field never, since an `only` reads it, nor a trip's valid
    /// time but in [`Since`].
    fn hides(self, ty: &str, key: &str, field: &str) -> bool {
        // A link's key holds its ends', a memo's link's the link's too,
        // its `:` written `%3A` inside the component.
        let flat = key.replace("%3A", ":");
        let names = |k: &str| flat.split(':').any(|x| x == k);
        let part = match self {
            Hold => names("c9"),
            Bobs => names("c2"),
            BobsLink => flat.contains("c2:t1"),
            OtherTrip => names("t2"),
            Secret => field == "secret",
            TripKept => ty == "trip" || ty == VAULT || ty.starts_with("sys.link."),
            Since => ty == "trip" && key == "t2",
            Shape => (ty == "claim" && field == "hush") || (ty == LINK && field == "grade"),
            Acts => false,
            Beside => ty == "trip" && field == "loud",
            Blind => ty == "claim" && field == "blind",
        };
        part && (field == "since") == (self == Since) && !matches!(field, "owner" | "by" | "claim")
    }

    /// The records each door is asked of.
    fn targets(self) -> &'static [Target] {
        match self {
            Hold => &[
                (Plain, "claim", "c9", "note"),
                (Plain, "claim", "c9", "amount"),
                (Plain, LINK, "c9:t1", "label"),
                (SetOfSet, "claim", "c9", "note"),
                (SetOfSet, "claim", "c9", "amount"),
                (SetOfView, OWNERS, "", "amount"),
                (DerivedRelation, "claim", "c9", "note"),
                (ConditionalEdge, "claim", "c9", "note"),
                (LinkOfLink, MEMO_LINK, "m9:c9%3At1", "label"),
            ],
            Bobs => &[
                (Plain, "claim", "c2", "note"),
                (Plain, "claim", "c2", "amount"),
                (Plain, LINK, "c2:t1", "label"),
                (SetOfSet, "claim", "c2", "note"),
                (SetOfSet, "claim", "c2", "amount"),
                (SetOfView, OWNERS, "", "amount"),
                (DerivedRelation, "claim", "c2", "note"),
                (ConditionalEdge, "claim", "c2", "note"),
                (LinkOfLink, MEMO_LINK, "m2:c2%3At1", "label"),
            ],
            BobsLink => &[
                (Plain, LINK, "c2:t1", "label"),
                (LinkOfLink, MEMO_LINK, "m2:c2%3At1", "label"),
            ],
            // The merged view, an ungrouped total, reads no trip's name:
            // it is asked of a valid time alone.
            OtherTrip => &[
                (Plain, "trip", "t2", "name"),
                (Plain, LINK, "c1:t2", "label"),
                (ViewValid, VIEW, "", "name"),
                (ViewKept, KEPT, "", "name"),
            ],
            Secret => &[
                (Plain, "claim", "c1", "secret"),
                (SetOfSet, "claim", "c1", "secret"),
                (DerivedRelation, "claim", "c1", "secret"),
                (ConditionalEdge, "claim", "c1", "secret"),
            ],
            TripKept => &[
                (Plain, "trip", "t1", "name"),
                (Plain, LINK, "c1:t1", "label"),
                (LinkOfLink, MEMO_LINK, "m1:c1%3At1", "label"),
                (ViewValid, VIEW, "", "name"),
                (ViewKept, KEPT, "", "name"),
            ],
            Since => &[
                (ViewValid, VIEW, "", "name"),
                (ViewKept, KEPT, "", "name"),
                (ViewMerged, MERGED, "", "name"),
                (ViewValid, "trip", "t2", "name"),
            ],
            Shape => &[(Ontology, "claim", "", "hush")],
            Acts => &[(Ontology, "trip", "", "stamp")],
            Beside => &[(Ontology, "trip", "", "loud")],
            Blind => &[(Ontology, "claim", "", "blind")],
        }
    }

    /// The members the twins declare otherwise: of the declaration of
    /// kind and name, of its field or link field where one is named.
    fn reshaped(self) -> &'static [(&'static str, &'static str, &'static str, &'static str)] {
        match self {
            Shape => &[
                ("type", "claim", "hush", "type"),
                ("type", "claim", "hush", "description"),
                ("type", "claim", "hush", "derived"),
                ("type", "claim", "grade", "type"),
                ("type", "claim", "grade", "description"),
                ("type", LINK, "grade", "type"),
                ("type", LINK, "grade", "description"),
            ],
            Acts => &[
                ("verb", "stamp", "", "set"),
                ("verb", "stamp", "", "requires"),
                ("trigger", "rung", "", "when"),
            ],
            Beside => &[
                ("function", "toned", "", "expr"),
                ("value_type", "tone", "", "one_of"),
            ],
            Blind => &[("type", "claim", "blind", "sensitive")],
            _ => &[],
        }
    }

    /// The declarations of [`declarations`] as twin `b` of the pair holds
    /// them: the part a pair of the ontology hides declared otherwise in
    /// the second.
    fn declared(self, b: bool) -> Vec<Value> {
        let mut all = declarations();
        let named = |all: &mut Vec<Value>, name: &str| all.iter().position(|d| d["name"] == name);
        let pick = |x: Value, y: Value| if b { y } else { x };
        match self {
            Shape => {
                let at = named(&mut all, "claim").unwrap_or_default();
                let hush = json!({"name": "hush",
                                  "type": pick(json!({"kind": "text", "value_type": "word"}), json!({"kind": "text"})),
                                  "authority": "derived",
                                  "derived": pick(json!("owner"), json!("note")),
                                  "description": pick(json!("quiet"), json!("loud"))});
                let grade = pick(
                    json!({"name": "grade", "type": {"kind": "number"}, "description": "high"}),
                    json!({"name": "grade", "type": {"kind": "text"}, "description": "low"}),
                );
                let claim = &mut all[at];
                claim["fields"].as_array_mut().into_iter().for_each(|f| f.push(hush.clone()));
                (claim["relations"].as_array_mut().into_iter().flatten())
                    .filter(|r| r["name"] == "on_trip")
                    .for_each(|r| r["fields"].as_array_mut().into_iter().for_each(|f| f.push(grade.clone())));
            }
            Acts => all.extend([
                json!({"declare": "verb", "name": "stamp", "on": "trip", "risk": "low", "effect": "write",
                       "set": [{"field": "name", "value": pick(json!("'a'"), json!("'b'"))}],
                       "requires": pick(json!("name < 'p'"), json!("name > 'a'"))}),
                json!({"declare": "trigger", "name": "rung", "on": "trip",
                       "when": pick(json!("name is not null"), json!("since is not null"))}),
            ]),
            Blind => {
                let at = named(&mut all, "claim").unwrap_or_default();
                let blind = json!({"name": "blind", "type": {"kind": "text"}, "sensitive": b});
                all[at]["fields"].as_array_mut().into_iter().for_each(|f| f.push(blind.clone()));
            }
            Beside => {
                let tone = json!({"declare": "value_type", "name": "tone", "kind": "text",
                                  "one_of": pick(json!(["oslo", "rome", "touched"]), json!(["oslo", "rome", "touched", "x"]))});
                let toned = json!({"declare": "function", "name": "toned", "backing": "expr",
                                   "inputs": [{"name": "name", "type": {"kind": "text"}}],
                                   "expr": pick(json!("name"), json!("'oslo'"))});
                all.splice(0..0, [tone, toned]);
                let at = named(&mut all, "trip").unwrap_or_default();
                let loud = json!({"name": "loud", "type": {"kind": "text", "value_type": "tone"},
                                  "authority": "derived", "function": "toned", "depends_on": ["name"]});
                all[at]["fields"].as_array_mut().into_iter().for_each(|f| f.push(loud.clone()));
            }
            _ => {}
        }
        all
    }
}

/// Each reader, its grants, and the twins besides `Hold` it is compared
/// on: no reader but the owner holds `restricted`. The owner is the
/// control, on every twin.
const READERS: [(&str, &str, &[Hidden]); 13] = [
    ("owner", "", &[]),
    ("unrestricted", r#"{"default": "write"}"#, &[]),
    (
        "only_on_type",
        r#"{"default": "write", "types": {"claim": {"only": {"owner": "alice"}}}}"#,
        &[Bobs, BobsLink],
    ),
    (
        "only_link_type",
        r#"{"default": "write", "types": {"sys.link.claim.on_trip": {"only": {"by": "alice"}}}}"#,
        &[BobsLink],
    ),
    (
        "only_end_type",
        r#"{"default": "write", "types": {"trip": {"only": {"name": "rome"}}}}"#,
        &[OtherTrip],
    ),
    (
        "masked",
        r#"{"default": "write", "types": {"claim": {"fields": {"secret": "masked", "blind": "masked"}}}}"#,
        &[Secret, Blind],
    ),
    (
        "none",
        r#"{"default": "write", "types": {"claim": {"default": "none", "fields": {"owner": "write", "amount": "write", "note": "write", "secret": "none", "v": "write"}}}}"#,
        &[Secret, Blind],
    ),
    (
        "write_only",
        r#"{"default": "write", "types": {"claim": {"fields": {"secret": "write_only", "blind": "write_only"}}}}"#,
        &[Secret, Blind],
    ),
    (
        "reviewer_partial",
        r#"{"default": "write", "review": true, "schema": true, "types": {"trip": {"default": "none"}}}"#,
        &[TripKept, Acts],
    ),
    // `schema` shows every function and value type whole: one kept from
    // the trip without it.
    (
        "trip_kept",
        r#"{"default": "write", "review": true, "types": {"trip": {"default": "none"}}}"#,
        &[Acts, Beside],
    ),
    (
        "none_hush",
        r#"{"default": "write", "review": true, "schema": true, "types": {"claim": {"fields": {"hush": "none"}}, "sys.link.claim.on_trip": {"fields": {"grade": "none"}}}}"#,
        &[Shape],
    ),
    (
        "since_masked",
        r#"{"default": "write", "types": {"trip": {"fields": {"since": "masked"}}}}"#,
        &[Since],
    ),
    (
        "since_none",
        r#"{"default": "write", "types": {"trip": {"fields": {"since": "none"}}, "trip_kept": {"fields": {"first": "none"}}}}"#,
        &[Since],
    ),
];

/// The doors of a cell.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Door {
    Get,
    AsOf,
    Rows,
    Count,
    Group,
    Where,
    Order,
    Fold,
    Lexical,
    Vector,
    Matches,
    Graph,
    Path,
    Degree,
    Components,
    Describe,
    DescribeType,
    Proposals,
    Migrate,
    Retype,
    Upsert,
    Link,
    Unlink,
    Ingest,
    Call,
    Across,
    Named,
    Computed,
    Propose,
    Accept,
    Reject,
    Retire,
    Declare,
    DeclareNamed,
    ApplyDryRun,
    Apply,
    ProposeBundle,
    MigratePreview,
    ProposeMigration,
    Plan,
}

/// The write doors, asked after every read on both twins in step, each of
/// every reader before the next, the owner last: in a pair of existence
/// its writes apply in one twin alone. A call comes before the unlinking,
/// so that the link it is called on is there.
const WRITES: [Door; 12] = [
    Across, Upsert, Link, Call, Unlink, Ingest, Named, Computed, Propose, Accept, Reject, Retire,
];

/// The declaration doors, asked of a pair of the ontology after its
/// writes, each reader all of them in turn, the owner last: what it
/// declares, it declares alike in both twins.
const DECLARING: [Door; 8] = [
    Declare,
    DeclareNamed,
    ApplyDryRun,
    Apply,
    ProposeBundle,
    MigratePreview,
    ProposeMigration,
    Plan,
];

/// The one declaring door on the blind field that sends nothing: only
/// `DeclareNamed` names no set of its own, so it is skipped for each of
/// `READERS`' three authored readers. The other seven answer, and the row
/// asserts their refusal; this count keeps a door from silently stopping
/// being asked.
const BLIND_UNASKED: usize = 3;

const DOORS: [Door; 20] = [
    Get,
    AsOf,
    Rows,
    Count,
    Group,
    Where,
    Order,
    Fold,
    Lexical,
    Vector,
    Matches,
    Graph,
    Path,
    Degree,
    Components,
    Describe,
    DescribeType,
    Proposals,
    Migrate,
    Retype,
];

/// Where a pair is read: the position a read as of one reads at, and the
/// proposal the owner made of each record a pair hides, by its key.
type At = (Position, Vec<(&'static str, ProposalId)>);

/// The members of a migration's report that count every record, whether
/// its reader is answered it or not, and those that follow from them: 006
/// keeps a report's counts whole on purpose.
const WHOLE: [&str; 9] = [
    "records_scanned",
    "convertible",
    "not_convertible",
    "values_scanned",
    "misfits",
    "fits",
    "lossless",
    "more",
    "report_id",
];

/// The answer with each member [`WHOLE`] names left out.
fn trimmed(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.retain(|k, _| !WHOLE.contains(&k.as_str()));
            m.values_mut().for_each(trimmed);
        }
        Value::Array(xs) => xs.iter_mut().for_each(trimmed),
        _ => {}
    }
}

fn de<T: DeserializeOwned>(v: Value) -> T {
    serde_json::from_value(v).expect("a door's arguments read")
}

/// An answer as the grid compares it.
fn said<T: Serialize>(answer: lakelands_api::Result<T>) -> Value {
    match answer {
        Ok(reply) => json!({ "ok": reply }),
        Err(e) => json!({ "err": e }),
    }
}

impl Door {
    /// Whether the door shows the part a pair hides, so that the owner's
    /// two answers must differ: a count, a measure and a write show whether
    /// a record is there, not its values, but for a condition read across
    /// a reference; a description shows neither.
    fn shows(self, gone: bool) -> bool {
        match self {
            Describe | DescribeType | Upsert | Reject => false,
            Migrate => gone,
            Across => true,
            Count | Degree | Components => gone,
            _ => gone || !WRITES.contains(&self),
        }
    }

    /// Whether the door shows what a pair of the ontology hides: a
    /// description does, of a verb and a trigger only the lake's, and a
    /// preview's hashes do, of the type's own fields; a declaration door
    /// answers what it took or why not, never what stood.
    fn reshows(self, hidden: Hidden) -> bool {
        match self {
            Describe => true,
            DescribeType => hidden != Acts,
            MigratePreview => hidden == Shape,
            _ => false,
        }
    }

    /// `who`'s answer at this door about `target`, or `None` where the
    /// door asks nothing of it: a door that does not read the target's
    /// feature, a vector of a twin that hides none, a walk from a link.
    async fn ask(
        self,
        cat: &dyn Catalog,
        who: &Principal,
        (feature, ty, key, field): Target,
        (mark, ids): &At,
        (hidden, gone): (Hidden, bool),
        b: bool,
    ) -> Option<Value> {
        let (t, num) = (TypeName::from(ty), field == "amount");
        let link = ty.starts_with("sys.link.");
        let (opts, k) = (WriteOpts::default(), RecordKey::from(key));
        // A record a reader writes is its own, keyed by it and the target.
        let alnum = |x: &str| x.replace(|c: char| !c.is_ascii_alphanumeric(), "");
        let fresh = RecordKey::from(format!("{}-{}", alnum(&who.id), alnum(key)));
        let ends = key.split_once(':').unwrap_or_default();
        let (from, to) = match ty {
            "trip" => ("c3", key),
            _ => (key, "t1"),
        };
        let by = || patch(json!({"by": "alice", "label": "w"}));
        let mine = |b: bool| {
            let mut d = declarations().into_iter().find(|d| d["name"] == ty)?;
            let own = json!({"name": format!("own_{}", alnum(&who.id)), "type": {"kind": "text"}});
            let fields = d["fields"].as_array_mut()?;
            fields.push(own);
            // `Blind`: a field derived from the one the pair hides, so a
            // declaring door probes the reader's scope on it: the twin that
            // hides it has no field to resolve the derivation against, the
            // one that shows it refuses the derived read (lakelands#1835).
            if hidden == Blind {
                fields.push(json!({"name": "reads_blind", "type": {"kind": "text"},
                                   "authority": "derived", "derived": "blind"}));
            }
            // `Shape`: the part the pair hides declared otherwise on the
            // claim, of a type the hash reads, so a declaring door's plan
            // parts between the twins.
            if hidden == Shape {
                fields.push(json!({"name": "hush",
                    "type": if b { json!({"kind": "text"}) }
                            else { json!({"kind": "text", "value_type": "word"}) },
                    "authority": "derived",
                    "derived": if b { json!("note") } else { json!("owner") },
                    "description": if b { json!("loud") } else { json!("quiet") }}));
            }
            Some(d)
        };
        let named = || match hidden {
            Acts => vec![
                json!({"declare": "verb", "name": "stamp", "on": "claim", "risk": "low", "effect": "write",
                       "set": [{"field": "note", "value": "'stamped'"}]}),
                json!({"declare": "trigger", "name": "rung", "on": "claim"}),
            ],
            Beside => vec![
                json!({"declare": "function", "name": "toned", "backing": "expr",
                       "inputs": [{"name": "name", "type": {"kind": "text"}}], "expr": "'mine'"}),
            ],
            _ => vec![],
        };
        // The two as one set, and what is named alone, which a reader kept
        // from the type would otherwise be refused for the type.
        let sets = || {
            let both = std::iter::once(mine(b)?).chain(named()).map(de).collect();
            let alone = named().into_iter().map(de).collect::<Vec<_>>();
            Some(std::iter::once(both).chain((!alone.is_empty()).then_some(alone)))
        };
        if !feature.asks(self, num) {
            return None;
        }
        // A set of a set is read through its name, a view and its source
        // at a valid time.
        let at = |mut find: Value| {
            if feature == SetOfSet {
                find["where"] = json!(format!("in_set('outer_{field}')"));
            }
            if feature == SetOfView {
                find["where"] = json!("in_set('large')");
            }
            if matches!(feature, ViewValid | ViewKept | ViewMerged) {
                find["valid_at"] = json!(VALID_AT);
            }
            find
        };
        let count = json!([{"name": "n", "func": "count"}]);
        let (start, on) = feature.walk();
        let walk = json!([{"relation": on, "walk": "both", "depth": {"min": 0, "max": 3}}]);
        let measure = |m: &str| {
            json!({"start": {"type": start}, "project": {"as": m},
                   "steps": [{"relation": on, "walk": "both"}]})
        };
        Some(match self {
            Get if !key.is_empty() => {
                let get = json!({"key": key, "with_meta": true});
                said(cat.get(who, &t, de(at(get))).await)
            }
            AsOf => {
                let get = json!({"key": key, "with_meta": true, "as_of": mark});
                said(cat.get(who, &t, de(get)).await)
            }
            Rows => {
                let find = json!({"total": true, "retired": true});
                said(cat.find(who, &t, de(at(find))).await)
            }
            Count => {
                let find = json!({"aggregate": {"measures": count}});
                said(cat.find(who, &t, de(at(find))).await)
            }
            Group => {
                let find = json!({"aggregate": {"measures": count, "group_by": [field]}});
                said(cat.find(who, &t, de(at(find))).await)
            }
            Where => {
                let cond = if num {
                    format!("{field} < 1500")
                } else {
                    format!("{field} < 'p'")
                };
                let find = json!({"where": cond, "total": true});
                said(cat.find(who, &t, de(at(find))).await)
            }
            Order => {
                let find = json!({"order_by": [{"field": field}]});
                said(cat.find(who, &t, de(at(find))).await)
            }
            Fold => {
                let of = |f: &str| json!({"name": f, "func": f, "field": field});
                let measures = if num {
                    json!([of("sum"), of("min"), of("max")])
                } else {
                    json!([of("min"), of("max")])
                };
                let find = json!({"aggregate": {"measures": measures}});
                said(cat.find(who, &t, de(find)).await)
            }
            Lexical => {
                let search =
                    json!({"type": ty, "mode": "lexical", "text": "alpha", "fields": [field]});
                said(cat.search(who, de(search)).await)
            }
            Vector if ty == "claim" && matches!(hidden, Hold | Bobs) => {
                let search =
                    json!({"type": ty, "mode": "vector", "field": "v", "vector": [0.0, 1.0]});
                said(cat.search(who, de(search)).await)
            }
            Matches => {
                let rows = json!(["x.key", format!("x.{field}")]);
                let p = json!({"start": {"type": ty, "as": "x"}, "project": {"as": "rows", "fields": rows}});
                said(cat.query(who, de(p)).await)
            }
            Graph if !link => {
                let p = json!({"start": {"type": ty, "key": key}, "steps": walk, "project": {"as": "graph"}});
                said(cat.query(who, de(p)).await)
            }
            // Bob's one claim is no other's peer: no match on owners reaches
            // it from another.
            Path if !link && !(feature.walk().1 != "on_trip" && key == "c2") => {
                let p = json!({"start": {"type": start, "key": "c3"}, "steps": walk,
                               "to": [ty, key], "project": {"as": "graph"}});
                said(cat.query(who, de(p)).await)
            }
            Degree => said(cat.query(who, de(measure("degree"))).await),
            Components => said(cat.query(who, de(measure("components"))).await),
            Describe => said(cat.describe(who, Default::default()).await),
            DescribeType => said(cat.describe_type(who, &t, Default::default()).await),
            // The listing unfiltered: an entry whose write is withheld has
            // no type a filter could keep (lakelands#1008).
            // Asked of a record, or of the link where a pair hides no
            // record, in a pair of values, where the owner proposed a call on
            // each link.
            Proposals if !link || (ty == LINK && hidden == BobsLink && !gone) => {
                said(cat.proposals(who, Default::default()).await)
            }
            // The preview of the hidden field made a number, and of the
            // value type of the hidden texts tightened.
            Migrate if !link => {
                let mut to = declarations().into_iter().find(|d| d["name"] == ty)?;
                let fields = to["fields"].as_array_mut()?.iter_mut();
                (fields.filter(|f| f["name"] == field))
                    .for_each(|f| f["type"] = json!({"kind": "number"}));
                let to = as_shown(cat, who, to).await?;
                said(cat.migrate(who, de(json!({ "to": to }))).await)
            }
            Retype if matches!(field, "note" | "secret") => {
                let to = json!({"name": "word", "kind": "text", "constraint": "value > 'b'"});
                said(cat.migrate_value_type(who, de(json!({ "to": to }))).await)
            }
            // In a pair of existence an upsert creates on a free key, which
            // a write tells on purpose (006).
            Upsert if !gone && !link => {
                let p = patch(json!({ field: "w" }));
                said(cat.upsert(who, &t, &k, p, opts).await)
            }
            Link if link => {
                let on = (&"memo".into(), &"m1".into(), &"about".into());
                said(cat.link(who, on.0, on.1, on.2, &k, by(), opts).await)
            }
            Link => {
                let (ty, on) = (&"claim".into(), &"on_trip".into());
                said(
                    cat.link(who, ty, &from.into(), on, &to.into(), by(), opts)
                        .await,
                )
            }
            Unlink if link => {
                let (ty, on) = (&"claim".into(), &"on_trip".into());
                let (from, to) = (&ends.0.into(), &ends.1.into());
                said(cat.unlink(who, ty, from, on, to, opts).await)
            }
            Ingest if !link => {
                let lt = "sys.link.claim.seen_on";
                let r = source_record(lt, &format!("{from}:{to}"), json!({"from": from, "to": to}));
                said(fixture::ingest(cat, who, "grid", vec![r]).await)
            }
            Call if ty != MEMO_LINK => {
                let verb = match link {
                    true => "relabel".into(),
                    false => format!("touch_{ty}").into(),
                };
                said(cat.call(who, &verb, Some(&k), patch(json!({})), opts).await)
            }
            // A ticket's verb reads the claim's field across its reference.
            Across if ty == "claim" && !gone => {
                let verb = format!("check_{field}").into();
                let ticket = RecordKey::from(format!("k:{key}"));
                let call = cat.call(who, &verb, Some(&ticket), patch(json!({})), opts);
                said(call.await)
            }
            // A reference to the target, written or computed from its key.
            Named | Computed if !link => {
                let (on, sent) = match self {
                    Named => ("named", ty.to_owned()),
                    _ => ("computed", format!("{ty}_key")),
                };
                let p = patch(json!({ sent: key }));
                said(cat.upsert(who, &on.into(), &fresh, p, opts).await)
            }
            Propose if !link => {
                let write = ProposedWrite::Retire {
                    ty: t,
                    key: k,
                    opts,
                };
                said(cat.propose(who, write, "the grid".into()).await)
            }
            Accept | Reject => {
                let id = &ids.iter().find(|(k, _)| *k == key)?.1;
                match self {
                    Accept => said(cat.accept(who, id).await),
                    _ => said(cat.reject(who, id, "the grid".into()).await),
                }
            }
            Retire if !link => said(cat.retire(who, &t, &k, opts).await),
            // A pair of the ontology: its type as the reader knows it, with
            // a field of its own, and beside it what the pair hides, under
            // the names it bears, put on the claim.
            Declare => said(cat.declare(who, de(mine(b)?)).await),
            DeclareNamed | ApplyDryRun | Apply | ProposeBundle | Plan => {
                let sets: Vec<Vec<_>> = match self {
                    DeclareNamed => named().into_iter().map(|d| vec![de(d)]).collect(),
                    _ => sets()?.collect(),
                };
                let mut out = Vec::new();
                for mut declarations in (!sets.is_empty()).then_some(sets)? {
                    out.push(match self {
                        DeclareNamed => said(cat.declare(who, declarations.remove(0)).await),
                        ApplyDryRun => said(cat.apply_dry_run(who, declarations).await),
                        Apply => said(cat.apply(who, declarations).await),
                        Plan => said(cat.plan(who, Change::Declare { declarations }).await),
                        _ => {
                            let write = ProposedWrite::Declare {
                                declarations,
                                plan: None,
                            };
                            said(cat.propose(who, write, "the grid".into()).await)
                        }
                    });
                }
                json!(out)
            }
            MigratePreview | ProposeMigration => {
                let to = as_shown(cat, who, mine(b)?).await?;
                let migration = de(json!({ "to": to }));
                match self {
                    MigratePreview => said(cat.migrate(who, migration).await),
                    _ => {
                        let (migration, report) = (Box::new(migration), Default::default());
                        let write = ProposedWrite::Migrate { migration, report };
                        said(cat.propose(who, write, "the grid".into()).await)
                    }
                }
            }
            _ => return None,
        })
    }
}

/// `to` without `declare`, as its author `who` is shown the type: a
/// relation to a type it is not shown, the store completes.
async fn as_shown(cat: &dyn Catalog, who: &Principal, mut to: Value) -> Option<Value> {
    to.as_object_mut()?.remove("declare");
    let mut shown = Vec::new();
    for r in to["relations"].as_array()?.clone() {
        let target = TypeName::from(r["target"].as_str()?);
        let seen = cat.describe_type(who, &target, Default::default()).await;
        shown.extend(seen.is_ok().then_some(r));
    }
    to["relations"] = json!(shown);
    Some(to)
}

/// The declarations of the lake: the claims, trips and links, the vault,
/// and the features beside them.
fn declarations() -> Vec<Value> {
    let text = |n: &str| json!({"name": n, "type": {"kind": "text"}, "searchable": !matches!(n, "owner" | "by")});
    let date = |n: &str| json!({"name": n, "type": {"kind": "date_time"}});
    let rel = |name: &str, target: &str| {
        json!({"name": name, "target": target, "cardinality": "many_to_many",
               "fields": [text("by"), text("label")]})
    };
    let ty = |name: &str, fields: Value, relations: Value| json!({"declare": "type", "name": name, "fields": fields, "relations": relations});
    // The hidden texts are of one value type, which a report migrates.
    let word = |n: &str| {
        let mut f = text(n);
        f["type"]["value_type"] = json!("word");
        f
    };
    let fields = json!([text("owner"), {"name": "amount", "type": {"kind": "number"}}, word("note"),
                        word("secret"), {"name": "v", "type": {"kind": "vector", "dimensions": 2}}]);
    let mut vault = fields.clone();
    if let Some(f) = vault.as_array_mut() {
        f.extend([
            text("name"),
            date("since"),
            text("from"),
            text("to"),
            text("by"),
            text("label"),
            text("claim"),
        ]);
    }
    // A reference to a claim or a trip, written, or computed from a key.
    let to = |name: &str, target: &str| json!({"name": name, "type": {"kind": "reference", "target": target}});
    let computed = |target: &str| {
        let mut r = to(target, target);
        (r["authority"], r["derived"]) = (json!("derived"), json!(format!("{target}_key")));
        r
    };
    let verb = |name: &str, on: &str, requires: Option<String>, set: (&str, &str)| {
        let mut v = json!({"declare": "verb", "name": name, "on": on, "risk": "low", "effect": "write",
                           "set": [{"field": set.0, "value": set.1}]});
        if let Some(r) = requires {
            v["requires"] = json!(r);
        }
        v
    };
    let mut trip = ty("trip", json!([text("name"), date("since")]), json!([]));
    trip["valid_from"] = json!("since");
    // Claims of one owner are peers: a relation matched on values.
    let peer = json!({"name": "peer", "target": "claim", "cardinality": "many_to_many",
                      "derived": {"match": [{"from": "owner", "to": "owner"}]}});
    // And alike where the condition reads the hidden field.
    let alike = json!({"name": "alike", "target": "claim", "cardinality": "many_to_many",
                       "derived": {"match": [{"from": "owner", "to": "owner"}],
                                   "where": "from.secret < to.secret"}});
    let view = json!({"declare": "type", "name": VIEW, "key": ["name"],
        "fields": [{"name": "name", "type": {"kind": "text"}}, {"name": "n", "type": {"kind": "decimal"}}],
        "view": {"source": "trip", "group_by": ["name"], "measures": [{"name": "n", "expr": "count()"}]}});
    let kept = json!({"declare": "type", "name": KEPT, "key": ["name"], "valid_from": "first",
        "fields": [{"name": "name", "type": {"kind": "text"}}, {"name": "n", "type": {"kind": "decimal"}}, date("first")],
        "view": {"source": "trip", "group_by": ["name"],
                 "measures": [{"name": "n", "expr": "count()"}, {"name": "first", "expr": "min(since)"}]}});
    // Ungrouped, so that a migration of `name` reads no merged grouping.
    let merged = json!({"declare": "type", "name": MERGED,
        "fields": [{"name": "n", "type": {"kind": "decimal"}}, {"name": "m", "type": {"kind": "decimal"}}],
        "view": {"source": VIEW, "group_by": [], "measures": [{"name": "n", "expr": "sum(n)"}],
                 "merge": [{"source": "trip", "group_by": [], "measures": [{"name": "m", "expr": "count()"}]}]}});
    let owners = json!({"declare": "type", "name": OWNERS, "key": ["owner"],
        "fields": [{"name": "owner", "type": {"kind": "text"}}, {"name": "total", "type": {"kind": "number"}}],
        "view": {"source": "claim", "group_by": ["owner"], "measures": [{"name": "total", "expr": "sum(amount)"}]}});
    vec![
        json!({"declare": "value_type", "name": "word", "kind": "text"}),
        trip,
        // Declared secret, so a reader kept from it is not told it is there.
        {
            let mut v = ty(VAULT, vault, json!([]));
            v["secret"] = json!(true);
            v
        },
        ty(
            "claim",
            fields,
            json!([rel("on_trip", "trip"), peer, alike,
                   {"name": "seen_on", "target": "trip", "cardinality": "many_to_many", "authority": "source"}]),
        ),
        ty("memo", json!([text("note")]), json!([rel("about", LINK)])),
        view,
        kept,
        merged,
        owners,
        ty(
            "ticket",
            json!([to("claim", "claim"), text("ok")]),
            json!([]),
        ),
        ty(
            "named",
            json!([to("claim", "claim"), to("trip", "trip")]),
            json!([]),
        ),
        ty(
            "computed",
            json!([
                text("claim_key"),
                text("trip_key"),
                computed("claim"),
                computed("trip")
            ]),
            json!([]),
        ),
        verb("touch_claim", "claim", None, ("note", "'touched'")),
        verb("touch_trip", "trip", None, ("name", "'touched'")),
        // A call on a link is proposed, its label sent.
        json!({"declare": "verb", "name": "relabel", "on": LINK, "risk": "high", "effect": "write",
               "payload": [text("label")],
               "set": [{"field": "label", "value": "coalesce(payload.label, 'touched')"}]}),
        verb(
            "check_note",
            "ticket",
            Some("claim.note < 'p'".into()),
            ("ok", "'yes'"),
        ),
        verb(
            "check_amount",
            "ticket",
            Some("claim.amount < 1500".into()),
            ("ok", "'yes'"),
        ),
        verb(
            "check_secret",
            "ticket",
            Some("claim.secret < 'p'".into()),
            ("ok", "'yes'"),
        ),
    ]
}

/// Declares the lake and writes it as twin `b` of a pair: each field
/// `hidden` hides as [`hidden_value`] gives it, the first twin's values in
/// both where the pair is of existence (`gone`), whose second twin writes
/// each hidden record and link under the vault instead, one record of it.
/// Beside the claims, trips and links stand the features. `c9` is held
/// last. Answers the position a read as of one reads at, before a later
/// write.
async fn plain(
    l: &Lake,
    store: &dyn lakelands_api::LakeStore,
    hidden: Hidden,
    gone: bool,
    b: bool,
) -> Result<At, Failure> {
    for d in hidden.declared(b) {
        l.declare_json(d).await?;
    }
    l.set(&format!("view_kept.{KEPT}"), json!(true)).await?;
    l.set(&format!("view_kept.{OWNERS}"), json!(true)).await?;
    let vaulted = |ty: &str, key: &str| gone && b && hidden.hides(ty, key, "");
    let in_vault = |ty: &'static str, key: &str| if vaulted(ty, key) { VAULT } else { ty };
    let put = |ty: &str, key: &str, fields: Value| -> Result<Value, Failure> {
        let mut out = serde_json::Map::new();
        for (f, v) in fields.as_object().into_iter().flatten() {
            ensure!(
                !STAMPED.contains(&f.as_str()),
                "a broken fixture: its field `{f}` bears the name of an instant the store stamps"
            );
            let v = if hidden.hides(ty, key, f) && f == "since" {
                json!(if b { LATER } else { SINCE })
            } else if hidden.hides(ty, key, f) {
                hidden_value(v, key, b && !gone)
            } else {
                v.clone()
            };
            out.insert(f.clone(), v);
        }
        Ok(Value::Object(out))
    };
    // A link is a record of its link type: under the vault, one record.
    let link = async |(ty, from, on, to): (&str, &str, &str, &str), by: &str, label: &str| {
        let key = format!("{from}:{}", to.replace(':', "%3A"));
        let lt = format!("sys.link.{ty}.{on}");
        let fields = put(&lt, &key, json!({"by": by, "label": label}))?;
        if vaulted(&lt, &key) {
            let mut fields = fields;
            (fields["from"], fields["to"]) = (json!(from), json!(to));
            return l.upsert(VAULT, &key, fields).await.map(|_| ());
        }
        let (ty, on, from, to) = (&ty.into(), &on.into(), &from.into(), &to.into());
        let linked = (l.cat).link(&l.own, ty, from, on, to, patch(fields), Default::default());
        linked.await.must("linking").map(|_| ())
    };
    for (key, name) in [("t1", "rome"), ("t2", "oslo")] {
        let f = put("trip", key, json!({"name": name, "since": SINCE}))?;
        l.upsert(in_vault("trip", key), key, f).await?;
    }
    for (key, owner, amount) in [
        ("c1", "alice", 10),
        ("c2", "bob", 20),
        ("c3", "alice", 5),
        ("c9", "alice", 7),
        ("r:c9", "alice", 3),
        ("r:c2", "bob", 4),
    ] {
        let f = json!({"owner": owner, "amount": amount, "note": "taxi", "secret": key, "v": [0.6, 0.8]});
        l.upsert(in_vault("claim", key), key, put("claim", key, f)?)
            .await?;
    }
    // A retired claim of each hidden owner's, which a count of the
    // retired must not tell either.
    for key in ["r:c9", "r:c2"] {
        l.retire(in_vault("claim", key), key).await?;
    }
    for (from, to) in [
        ("c1", "t1"),
        ("c2", "t1"),
        ("c3", "t1"),
        ("c9", "t1"),
        ("c1", "t2"),
    ] {
        let by = if from == "c2" { "bob" } else { "alice" };
        link(("claim", from, "on_trip", to), by, "trip").await?;
    }
    // A ticket on each claim a pair hides, its verbs reading across.
    for c in ["c1", "c2", "c9"] {
        let key = format!("k:{c}");
        let f = put("ticket", &key, json!({ "claim": c }))?;
        l.upsert(in_vault("ticket", &key), &key, f).await?;
    }
    // A memo on each of three claims' links.
    for (memo, on) in [("m1", "c1:t1"), ("m2", "c2:t1"), ("m9", "c9:t1")] {
        l.upsert("memo", memo, json!({"note": "memo"})).await?;
        let by = if memo == "m2" { "bob" } else { "alice" };
        link(("memo", memo, "about", on), by, "memo").await?;
    }
    let mark = store.head().await.must("reading the head")?;
    l.upsert("claim", "c3", json!({"note": "hotel"})).await?;
    for key in ["c9", "r:c9"] {
        restrict(store, in_vault("claim", key), key, "a hold").await?;
    }
    // The owner proposes each record a pair hides written again.
    let mut ids = Vec::new();
    for (ty, key, fields) in [
        ("claim", "c1", json!({"note": "taxi", "secret": "c1"})),
        ("claim", "c2", json!({"note": "taxi", "secret": "c2"})),
        ("claim", "c9", json!({"note": "taxi", "secret": "c9"})),
        ("trip", "t1", json!({"name": "rome"})),
        ("trip", "t2", json!({"name": "oslo"})),
    ] {
        let (ty, patch) = (in_vault(ty, key).into(), patch(put(ty, key, fields)?));
        let write = ProposedWrite::Upsert {
            ty,
            key: key.into(),
            patch,
            opts: Default::default(),
        };
        match l.cat.propose(&l.own, write, "the grid".into()).await {
            Ok(Outcome::Proposed { proposal, .. }) => ids.push((key, proposal)),
            other => return Err(Failure::new(format!("the owner's proposal was {other:?}"))),
        }
    }
    // And, in a pair of values, a call on each link, its label sent: in a
    // pair of existence the second twin holds no link to call it on.
    for key in ["c1:t1", "c2:t1", "c9:t1", "c1:t2"]
        .into_iter()
        .filter(|_| !gone)
    {
        let write = ProposedWrite::Call {
            verb: "relabel".into(),
            key: Some(key.into()),
            payload: patch(put(LINK, key, json!({"label": "called"}))?),
            opts: Default::default(),
        };
        match l.cat.propose(&l.own, write, "the grid".into()).await {
            Ok(Outcome::Proposed { proposal, .. }) => ids.push((key, proposal)),
            other => return Err(Failure::new(format!("the owner's call was {other:?}"))),
        }
    }
    // A set over each field a claim hides, and a set of each, declared
    // last: their memberships, which the hidden part moves, are logged
    // after every write.
    for (f, holds) in [
        ("note", "note < 'm'"),
        ("amount", "amount < 1500"),
        ("secret", "secret < 'm'"),
    ] {
        let set = |name: String, filter: String| json!({"declare": "object_set", "name": name, "of": "claim", "where": filter});
        l.declare_json(set(format!("inner_{f}"), holds.to_owned()))
            .await?;
        l.declare_json(set(format!("outer_{f}"), format!("in_set('inner_{f}')")))
            .await?;
    }
    let large =
        json!({"declare": "object_set", "name": "large", "of": OWNERS, "where": "total > 500"});
    l.declare_json(large).await?;
    Ok((mark, ids))
}

/// An event as the guard compares it: where it is about a record a pair
/// hides, each field the twins hold otherwise, and in a pair of existence
/// the type, put out of sight.
fn masked(body: &EventBody, hidden: Hidden, gone: bool) -> Value {
    fn walk(v: &mut Value, hidden: Hidden, gone: bool) {
        match v {
            Value::Object(m) => {
                if let (Some(Value::String(ty)), Some(Value::String(key))) =
                    (m.get("type").cloned(), m.get("key").cloned())
                {
                    if gone && hidden.hides(&ty, &key, "") {
                        m.insert("type".into(), json!("hidden"));
                    }
                    if let Some(Value::Object(p)) = m.get_mut("patch") {
                        (p.iter_mut())
                            .filter(|(f, _)| hidden.hides(&ty, &key, f))
                            .for_each(|(_, x)| *x = json!("hidden"));
                    }
                }
                // A call on a link sends the label the twins hold otherwise.
                if let (Some("relabel"), Some(Value::String(key))) =
                    (m.get("verb").and_then(Value::as_str), m.get("key").cloned())
                    && let Some(Value::Object(p)) = m.get_mut("payload")
                {
                    (p.iter_mut())
                        .filter(|(f, _)| hidden.hides(LINK, &key, f))
                        .for_each(|(_, x)| *x = json!("hidden"));
                }
                // A declaration a pair of the ontology holds otherwise: the
                // members it hides, and the hash of the type they are of.
                for &(kind, name, field, member) in hidden.reshaped() {
                    let of = |d: &&mut Value| d["declare"] == kind && d["name"] == name;
                    if let Some(d) = m.get_mut("declaration").filter(of) {
                        unshape(d, field, member);
                        m.entry("schema_hash").and_modify(|h| *h = json!("hidden"));
                    }
                }
                m.values_mut().for_each(|x| walk(x, hidden, gone));
            }
            Value::Array(xs) => xs.iter_mut().for_each(|x| walk(x, hidden, gone)),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(body).unwrap_or_default();
    walk(&mut v, hidden, gone);
    v
}

/// `member` of a declaration put out of sight, or where `field` is named,
/// of each of its fields and link fields of that name.
fn unshape(v: &mut Value, field: &str, member: &str) {
    match v {
        Value::Object(m) => {
            if field.is_empty() || m.get("name").and_then(Value::as_str) == Some(field) {
                m.entry(member).and_modify(|x| *x = json!("hidden"));
            }
            if !field.is_empty() {
                m.values_mut().for_each(|x| unshape(x, field, member));
            }
        }
        Value::Array(xs) => xs.iter_mut().for_each(|x| unshape(x, field, member)),
        _ => {}
    }
}

/// The twins of `hidden`, of existence where `gone`, each with the position
/// it is read as of: the first the check's own lake where it is handed one,
/// the second a twin; both one script. Refused as a broken fixture unless
/// their logs hold the same events in the same order, each of the same
/// type and key and alike outside the part the pair hides.
async fn twins(
    given: &Given,
    own: Option<Store>,
    lake: &LakeId,
    (hidden, gone): (Hidden, bool),
) -> Result<Vec<(Store, At)>, Failure> {
    let mut out = Vec::new();
    let mut own = own;
    for b in [false, true] {
        let store = match own.take() {
            Some(store) => store,
            None => {
                let seams = lakelands_api::seam::Seams {
                    backings: backing::backings(),
                    executors: backing::executors(),
                    ..Default::default()
                };
                let twin = (given.twin)(lake.clone(), seams).await;
                twin.map_err(|e| Failure::new(format!("the harness opened no twin: {e}")))?
            }
        };
        let l = Lake::of(store.as_ref());
        let at = plain(&l, store.as_ref(), hidden, gone, b).await?;
        out.push((store, at));
    }
    let mut logs = Vec::new();
    for (store, _) in &out {
        // A set's memberships follow from the records, not the script.
        let events = log_events(store.as_ref()).await?;
        let script = |e: &&lakelands_api::event::Event| {
            !matches!(e.body, EventBody::ObjectSetChanged { .. })
        };
        logs.push(Value::Array(
            (events.iter().filter(script))
                .map(|e| masked(&e.body, hidden, gone))
                .collect(),
        ));
    }
    let at = match (&logs[0], &logs[1]) {
        (Value::Array(x), Value::Array(y)) if x.len() != y.len() => {
            Some(format!("their lengths, {} and {} events", x.len(), y.len()))
        }
        (x, y) => parted(x, y, "event "),
    };
    ensure!(
        at.is_none() && out[0].1 == out[1].1,
        "a broken fixture: the twins of {hidden:?} (gone: {gone}) must hold the same events in the same order, alike outside the part they hide; they part at {}",
        at.unwrap_or_else(|| "the position they are read as of".into())
    );
    Ok(out)
}

/// What the owner is shown of the lake and of `types` in each twin, but
/// for what a reader's own field moves: the field, the head, the versions
/// and the hashes. Nothing where no type is asked.
async fn owners(cats: [&dyn Catalog; 2], owner: &Principal, types: &BTreeSet<&str>) -> Value {
    fn moved(v: &mut Value) {
        match v {
            Value::Object(m) => {
                for moved in ["position", "version", "schema_hash"] {
                    m.remove(moved);
                }
                m.values_mut().for_each(moved);
            }
            Value::Array(xs) => {
                xs.retain(|x| !x["name"].as_str().is_some_and(|n| n.starts_with("own_")));
                xs.iter_mut().for_each(moved);
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for cat in cats.into_iter().filter(|_| !types.is_empty()) {
        out.push(said(cat.describe(owner, Default::default()).await));
        for ty in types {
            let ty = TypeName::from(*ty);
            out.push(said(
                cat.describe_type(owner, &ty, Default::default()).await,
            ));
        }
    }
    let mut out = json!(out);
    moved(&mut out);
    out
}

/// The instants the store stamps from its clock, by their member's name.
const STAMPED: [&str; 3] = ["known_at", "seen_at", "proposed_at"];

/// The answer with each stamped instant replaced by its rank among the
/// answer's own: their order is kept, the clock dropped. Each twin's
/// clock is its own, so instants are ranked within one answer, never
/// across the two.
fn ranked(v: &mut Value) {
    fn each(v: &mut Value, f: &mut dyn FnMut(&mut Value)) {
        match v {
            Value::Object(m) => {
                for (k, x) in m.iter_mut() {
                    if STAMPED.contains(&k.as_str()) && x.is_string() {
                        f(x);
                    } else {
                        each(x, f);
                    }
                }
            }
            Value::Array(xs) => xs.iter_mut().for_each(|x| each(x, f)),
            _ => {}
        }
    }
    // The head an answer was read at moves with every event, a set's
    // memberships among them, which the hidden part moves: it is left out,
    // and so are a proposal's id, which is a position, an ingest window's
    // position and the delivery the store names it by, which is one, and
    // how far a write's consequences reach, which tells that something
    // reacted (006).
    let head = |ok: &mut Value| {
        if let Some(ok) = ok.as_object_mut() {
            ok.remove("through");
            for at in ["position", "proposal", "delivery"] {
                ok.entry(at).and_modify(|x| *x = json!("the head"));
            }
        }
    };
    match v.get_mut("ok") {
        Some(Value::Array(windows)) => windows.iter_mut().for_each(head),
        Some(ok) => head(ok),
        None => {}
    }
    // The time a whole sort took is the answering process's clock too
    // (lakelands#1029): dropped, its pages kept.
    fn timed(v: &mut Value) {
        match v {
            Value::Object(m) if m.contains_key("pages") && m.contains_key("millis") => {
                m.insert("millis".into(), json!(0));
            }
            Value::Object(m) => m.values_mut().for_each(timed),
            Value::Array(xs) => xs.iter_mut().for_each(timed),
            _ => {}
        }
    }
    timed(v);
    let mut seen = BTreeSet::new();
    each(v, &mut |x| {
        seen.insert(x.as_str().unwrap_or_default().to_owned());
    });
    let rank: Vec<String> = seen.into_iter().collect();
    each(v, &mut |x| {
        let at = rank.binary_search(&x.as_str().unwrap_or_default().to_owned());
        *x = json!(at.unwrap_or_default());
    });
}

/// The first place two answers part, and what each holds there.
fn parted(x: &Value, y: &Value, at: &str) -> Option<String> {
    match (x, y) {
        (Value::Object(a), Value::Object(b)) => {
            let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            keys.into_iter().find_map(|k| {
                let null = Value::Null;
                parted(
                    a.get(k).unwrap_or(&null),
                    b.get(k).unwrap_or(&null),
                    &format!("{at}.{k}"),
                )
            })
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => (a.iter().zip(b))
            .enumerate()
            .find_map(|(i, (p, q))| parted(p, q, &format!("{at}[{i}]"))),
        _ => (x != y).then(|| format!("{at}: {x} / {y}")),
    }
}

/// The reader `name` of the lake `store` holds, with `grants` and the vault
/// at `none`; the owner where they are empty. Each feeds and reviews too,
/// so that `ingest`, the listing and a decision reach what it is kept from
/// before they refuse it a grant.
fn reader(
    store: &dyn lakelands_api::LakeStore,
    name: &str,
    grants: &str,
    authored: bool,
) -> Principal {
    if grants.is_empty() {
        return owner(store);
    }
    let mut grants: Value = serde_json::from_str(grants).expect("a reader's grants read");
    grants["types"][VAULT] = json!({"default": "none"});
    if authored {
        (grants["schema"], grants["restricted"]) = (json!(true), json!(true));
    }
    (grants["ingest"], grants["review"]) = (json!(true), json!(true));
    let grants: Grants = serde_json::from_value(grants).expect("a reader's grants read");
    principal(store, PrincipalKind::Agent, name, grants)
}

async fn the_rights_grid_holds_over_every_feature(store: Store, given: Given) -> Held {
    let lake = store.lake().clone();
    let mut own = Some(store);
    let (mut red, mut blind, mut alike, mut controls, mut unasked, mut blind_unasked) =
        (Vec::new(), Vec::new(), 0, 0, 0, 0);
    let pairs = (HIDDEN.iter()).flat_map(|&h| [(h, false), (h, true)]);
    let values_only = |h| matches!(h, Secret | Since | Shape | Acts | Beside | Blind);
    for (hidden, gone) in pairs.filter(|&(h, gone)| !(gone && values_only(h))) {
        let pair = twins(&given, own.take(), &lake, (hidden, gone)).await?;
        let (a, b, at) = (
            doors(pair[0].0.as_ref()),
            doors(pair[1].0.as_ref()),
            &pair[0].1,
        );
        // What the owner is shown of the lake and a pair's types, before
        // the doors and before it declares itself: a reader let through adds
        // its own field and keeps what it is not shown (lakelands#917).
        let types: BTreeSet<&str> = match hidden {
            Shape => ["claim", LINK].into(),
            Acts | Beside => ["trip"].into(),
            Blind => ["claim"].into(),
            _ => BTreeSet::new(),
        };
        let (owner, cats) = (owner(pair[0].0.as_ref()), [a.as_ref(), b.as_ref()]);
        let (before, mut after) = (owners(cats, &owner, &types).await, None);
        let reads = READERS.iter().flat_map(|r| DOORS.map(|d| (r, d)));
        let writes = (WRITES.iter()).flat_map(|&d| READERS.iter().rev().map(move |r| (r, d)));
        let declaring = (READERS.iter().rev()).flat_map(|r| DECLARING.map(|d| (r, d)));
        let cells: Vec<_> = reads.chain(writes).chain(declaring).collect();
        for (&(name, grants, not_shown), door) in cells {
            let control = grants.is_empty();
            if control && DECLARING.contains(&door) && after.is_none() {
                after = Some(owners(cats, &owner, &types).await);
            }
            if !control && hidden != Hold && !not_shown.contains(&hidden) {
                continue;
            }
            let authored = hidden == Blind && matches!(name, "masked" | "none" | "write_only");
            let who = reader(pair[0].0.as_ref(), name, grants, authored);
            for &target in hidden.targets() {
                // A description of a field a reader may not read keeps its
                // `sensitive` as its shape (104), the very member the pair
                // differs in: the row would part on every reader that may
                // not read it, for a reason of the description's own. It
                // asks the declaring doors alone.
                if hidden == Blind && matches!(door, Describe | DescribeType) {
                    continue;
                }
                {
                    let pair = (hidden, gone);
                    let Some(mut x) = door.ask(a.as_ref(), &who, target, at, pair, false).await
                    else {
                        if hidden == Blind && authored && DECLARING.contains(&door) {
                            blind_unasked += 1;
                        }
                        unasked += 1;
                        continue;
                    };
                    let y = door.ask(b.as_ref(), &who, target, at, pair, true).await;
                    let mut y = y.unwrap_or_default();
                    for v in [&mut x, &mut y] {
                        ranked(v);
                        if matches!(door, Migrate | Retype | MigratePreview) {
                            trimmed(v);
                        }
                    }
                    let (feature, ty, key, field) = target;
                    let pair = if gone { "gone" } else { "values" };
                    let cell = format!(
                        "{feature:?}/{name}/{door:?} on {ty} {key}.{field} ({hidden:?}, {pair})"
                    );
                    // A declaring door probes the reader's scope on the
                    // field the pair hides: both twins refuse the derived
                    // read as not granted on it, naming it. Both refusing
                    // alike is just an `alike` cell, so the row asserts the
                    // refusal itself, and a door that skips the scope step
                    // reddens here whatever its answer is instead.
                    if hidden == Blind && authored && DECLARING.contains(&door) {
                        // A set's answer holds a member's refusal in the
                        // member, not at its top.
                        fn refused_on(v: &Value, field: &str) -> bool {
                            let leaf = match v {
                                Value::Array(items) => {
                                    return items.iter().any(|i| refused_on(i, field));
                                }
                                one => one,
                            };
                            leaf["err"]["field"] == json!(field)
                                && leaf["err"]["reason"]["refusal"] == json!("not_granted")
                        }
                        for (twin, v) in [("a", &x), ("b", &y)] {
                            ensure!(
                                refused_on(v, field),
                                "the rights grid: {cell} on twin {twin} answers {v}, not \
                                 `{field}` refused as not granted"
                            );
                        }
                    }
                    let shows = match feature {
                        Ontology => door.reshows(hidden),
                        _ => door.shows(gone),
                    };
                    match (control, x == y) {
                        (true, true) if shows => blind.push(cell),
                        (true, true) => {}
                        (true, false) => controls += 1,
                        (false, true) => alike += 1,
                        (false, false) => {
                            let at = parted(&x, &y, "").unwrap_or_default();
                            red.push((cell, at))
                        }
                    }
                }
            }
        }
        if let Some(at) = after.and_then(|after| parted(&before, &after, "")) {
            red.push((format!("Ontology/owner/Describe ({hidden:?})"), at));
        }
        for (store, _) in pair {
            store.close().await.must("closing a twin")?;
        }
    }
    let known = |cell: &str| KNOWN.iter().find(|(start, _)| cell.starts_with(start));
    let held: Vec<_> = (KNOWN.iter())
        .filter(|(start, _)| !red.iter().any(|(cell, _)| cell.starts_with(start)))
        .map(|(start, issue)| format!("{start} (lakelands#{issue})"))
        .collect();
    let new: Vec<_> = (red.iter())
        .filter(|(cell, _)| known(cell).is_none())
        .map(|(cell, at)| format!("{cell}: {at}"))
        .collect();
    ensure!(
        new.is_empty()
            && held.is_empty()
            && blind.is_empty()
            && controls == CONTROLS
            && blind_unasked == BLIND_UNASKED,
        "the rights grid: {alike} cells alike, {} red, {controls} controls \
         differ (the description says {CONTROLS}), {unasked} asked nothing, \
         {blind_unasked} of them on the blind field (not {BLIND_UNASKED}); red and not known:\n{}\n\
         known and holding now, to be removed:\n{}\ncontrols alike, a twin that hides nothing there:\n{}",
        red.len(),
        new.join("\n"),
        held.join("\n"),
        blind.join("\n")
    );
    Ok(())
}
