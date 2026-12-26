#!/usr/bin/env python3
"""An independent check of the log-format test vectors.

It shares no code with Lakelands: its own RFC 8785 serialiser (members
sorted by UTF-16 code units, the ECMAScript number form), SHA-256 and
zlib from the standard library, and the rules of docs/log-format.md read as text.
Run it from this directory: `python3 verify.py`. It needs Python 3.10 or
later (`zip(strict=True)`). It prints one line per check and exits
non-zero on the first mismatch.

A release reads each log format from `OLDEST` below up to the one it
writes, `FORMAT`: every line of a lake carries one of them as `v`, from
position 0, and `lake_created` says the same number as its `format`. A
line in a format outside that range is refused, and so is one below the
format of an event before it: a lake's formats never fall
(docs/decisions/054-a-lake-is-written-in-one-format-a-release.md). A
lake an older release wrote, which a writer's open carried up, holds its
older events in the older format and the event that carried it up in
this one, and is read as it stands.

Given a directory, `python3 verify.py <dir>` checks a lake's log as an
export or a SQLite lake directory holds it instead, reading only
`<dir>/log/` (log-format §4.2): canonical lines each ending in a line
feed, each event restored from its line, its frame and the event before
it (log-format §1.2) or from its block inflated by zlib (§1.5), an
append's blocks running to its end, and every break of that form
refused, each commit line holding exactly the index lines of the group
it closes (§4.2), positions
consecutive from 0 and naming their files in 20 digits,
the hash chain from 64 zeros, every checkpoint against the position,
the hash and the digests of the files before it, over their restored
events, every line in a format from `OLDEST` to `FORMAT` and none below
an earlier line's, `cause`
and `on_behalf_of` never inside `context`, `asked_through` only from format 26,
`upstream` only on a
`record_ingested` event, `sealed` only on a `record_ingested` or an
`output_recorded` and always with its box on a `record_ingested`,
and every `known_at` in its one form and never before the `known_at`
before it (log-format §1.3). It prints one line per file and the last
position and hash, or the position where the files stop being the log,
and exits non-zero there.

`python3 verify.py --stamp N` is a release's format step: it rewrites
the vectors in place as the same lake's log in format N, and `FORMAT`
below with them, then checks what it wrote. See `stamp`.
"""

import hashlib
import json
import struct
import base64
import math
import re
import sys
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent


def es_number(f):
    """A finite double in ECMAScript Number.prototype.toString form."""
    if not math.isfinite(f):
        raise ValueError("canonical JSON has no NaN or infinity")
    if f == 0:
        return "0"
    sign = "-" if f < 0 else ""
    # repr() gives the shortest round-trip digits; rebuild them as
    # digits and a decimal exponent n, the value being 0.digits * 10^n.
    mantissa, _, exp = repr(abs(f)).partition("e")
    whole, _, frac = mantissa.partition(".")
    digits = (whole + frac).lstrip("0")
    n = len(whole) + (int(exp) if exp else 0) - (len(whole + frac) - len((whole + frac).lstrip("0")))
    digits = digits.rstrip("0")
    k = len(digits)
    if k <= n <= 21:
        body = digits + "0" * (n - k)
    elif 0 < n <= 21:
        body = digits[:n] + "." + digits[n:]
    elif -6 < n <= 0:
        body = "0." + "0" * (-n) + digits
    else:
        e = n - 1
        es = ("+" if e >= 0 else "") + str(e)
        body = digits + "e" + es if k == 1 else digits[0] + "." + digits[1:] + "e" + es
    return sign + body


def es_string(s):
    out = ['"']
    short = {'"': '\\"', "\\": "\\\\", "\b": "\\b", "\t": "\\t", "\n": "\\n", "\f": "\\f", "\r": "\\r"}
    for c in s:
        if c in short:
            out.append(short[c])
        elif ord(c) < 0x20:
            out.append("\\u%04x" % ord(c))
        else:
            out.append(c)
    out.append('"')
    return "".join(out)


def jcs(v):
    """RFC 8785 canonical form, as text."""
    if v is None:
        return "null"
    if v is True:
        return "true"
    if v is False:
        return "false"
    if isinstance(v, int):
        if abs(v) > 2**53 - 1:
            raise ValueError(f"the integer {v} in it is beyond ±(2^53 − 1), which not every reader reads exactly")
        return str(v)
    if isinstance(v, float):
        return es_number(v)
    if isinstance(v, str):
        return es_string(v)
    if isinstance(v, list):
        return "[" + ",".join(jcs(x) for x in v) + "]"
    if isinstance(v, dict):
        names = sorted(v, key=lambda k: k.encode("utf-16-be"))
        return "{" + ",".join(es_string(k) + ":" + jcs(v[k]) for k in names) + "}"
    raise TypeError(type(v))


def canonical(v):
    return jcs(v).encode("utf-8")


def sha(b):
    return hashlib.sha256(b).hexdigest()


def content_id(*parts):
    return sha(b"\x00".join(parts))[:32]


def key_component(value):
    """A key field's value as a key-string component (log-format §2.3)."""
    if isinstance(value, bool):
        text = "true" if value else "false"
    elif isinstance(value, (int, float)):
        text = jcs(value)
    else:
        text = value
    return text.replace("%", "%25").replace(":", "%3A")


def check(ok, what):
    print(("ok   " if ok else "FAIL ") + what)
    if not ok:
        sys.exit(1)


def canon(event, refuse):
    """The event's canonical bytes. A value that has none (an integer
    beyond ±(2^53 − 1), log-format §1.2; a number that is not finite) is
    a verdict where the event stands: `refuse` says it and exits."""
    try:
        return canonical(event)
    except ValueError as e:
        refuse(f"the line has no canonical form: {e}")


# The formats this release reads, the oldest and the one it writes;
# `--stamp N` rewrites the second.
OLDEST = 23
FORMAT = 32


def vector_base64(x):
    """Whether `x` is a vector as format 31 writes it: the canonical base64
    of its finite little-endian `f32`s."""
    if not isinstance(x, str) or BASE64.fullmatch(x) is None:
        return False
    raw = base64.b64decode(x)
    return (len(raw) % 4 == 0 and base64.b64encode(raw).decode() == x
            and all(math.isfinite(f) for (f,) in struct.iter_unpack("<f", raw)))


def reads_format(v):
    """Whether `v` is a format this release reads: the oldest it names up
    to the one it writes (log-format §6)."""
    return type(v) is int and OLDEST <= v <= FORMAT


ZEROS = "0" * 64
ONE_FORM = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}\.[0-9]{6}Z")


# The members a frame never holds, and those it holds one level into.
UNFRAMED = ("hash", "id", "position", "prev", "v")
NESTED = ("body", "sealed")


def with_frame(read, members, need):
    """The event a line `read` holds under a frame holding `members`: each
    member added, those under `body` and `sealed` one level deep, and none
    the line holds already."""
    event = dict(read)
    for name, value in members.items():
        if name in NESTED:
            held = event.setdefault(name, {})
            need(isinstance(held, dict), f"the line holds `{name}`, which its frame holds")
            event[name] = held = dict(held)
            for inner, x in value.items():
                need(inner not in held, f"the line holds `{name}.{inner}`, which its frame holds")
                held[inner] = x
        else:
            need(name not in event, f"the line holds `{name}`, which its frame holds")
            event[name] = value
    return event


def restored(lines, need, before=None):
    """Each event the lines of one segment hold, restored (log-format §1.2),
    in order: a frame's members added to the lines it covers, those under
    `body` and `sealed` one level deep, and a `position` or a `prev` a line
    leaves out derived from the event before it, which a line that holds
    them must name. Each line is JSON and canonical; `need` says a break
    and exits. `before` is the position and hash of the event before the
    lines, where they do not begin a segment."""
    frame, left = None, 0
    for line in lines:
        try:
            read = json.loads(line.decode("utf-8"))
        except ValueError as e:
            need(False, f"the line is JSON ({e})")
        need(canon(read, lambda why: need(False, why)) == line, "the line is canonical")
        # A line's format is read before anything else in it, a frame
        # line's as an event's: a line of another format is refused for
        # that, under a frame or not (log-format §1.2 and §6).
        v = read.get("v")
        need(reads_format(v), f"it is written in log format {v}, which this release does not read; it reads {OLDEST} to {FORMAT}")
        if "events" in read or "frame" in read:
            need(left == 0, "a frame line stands among the lines a frame covers")
            n, members = read.get("events"), read.get("frame")
            need(set(read) == {"events", "frame", "v"} and type(v) is int
                 and type(n) is int and n >= 1 and isinstance(members, dict)
                 and not any(k in UNFRAMED for k in members)
                 and all(isinstance(members.get(k, {0: 0}), dict) and members.get(k, {0: 0}) for k in NESTED),
                 "a frame line holds `events` from 1, `frame` and `v` alone, and its frame no member a frame never holds")
            frame, left = read, n
            continue
        # A frame line's format is the format of every line it covers
        # (log-format §1.5): one of another is refused as the frame's.
        if left:
            need(v == frame.get("v"), f"a frame of log format {frame.get('v')} covers an event of format {v}: a frame holds its events' format")
        if before is None:
            need("position" in read and "prev" in read, "a segment's first event line holds its `position` and its `prev`")
        event = with_frame(read, frame["frame"] if left else {}, need)
        if before is not None:
            event.setdefault("position", before[0] + 1)
            event.setdefault("prev", before[1])
        if before is not None:
            need(event.get("position") == before[0] + 1, f"position {event.get('position')} is not the position after {before[0]}")
            need(event.get("prev") == before[1], "the line's `prev` does not name the hash of the event before it")
        if left:
            left -= 1
        before = (event.get("position"), event.get("hash"))
        yield event
    need(left == 0, f"the segment ends with {left} of a frame's lines still to come")


# What `restored` says of each break of `framed.json`, by the code of the
# flaw it is refused for.
BREAKS = {
    "frame_in_frame": "a frame line stands among the lines a frame covers",
    "framed_twice": "which its frame holds",
    "frame_short": "of a frame's lines still to come",
    "not_a_frame": "a frame line holds `events` from 1",
    "frame_other": "a frame holds its events' format",
    "position": "is not the position after",
    "prev_hash": "does not name the hash of the event before it",
    "start_unheld": "a segment's first event line holds its `position` and its `prev`",
}


class Refused(Exception):
    """A break `restored` found, with what it says."""


def refusal(lines, after):
    """Where `restored` refuses `lines` after the event `after` (none: at
    a segment's start), the index of the line it refuses or None at their
    end, and what it says; None where it reads them all."""
    at = {"line": None}

    def counted():
        for i, line in enumerate(lines):
            at["line"] = i
            yield line
        at["line"] = None

    def need(ok, why):
        if not ok:
            raise Refused(why)

    try:
        list(restored(counted(), need, after and (after["position"], after["hash"])))
    except Refused as e:
        return at["line"], str(e)
    return None


def same(a, b):
    """Whether two JSON values are one value: compared as canonical bytes,
    so that `true` is not `1`."""
    return canonical(a) == canonical(b)


def writer_form(events):
    """The lines of a frame of `events`, one append's (log-format §1.2),
    which a writer puts inside a block less what the block decides (§1.5):
    where they are two or more, a frame line holding exactly the members
    every one of them holds with one value, top-level and one level into `body` and `sealed`, none a frame never holds; and
    each event's line, its event less what the frame holds and less its
    `position` and `prev`, which only a segment's first event line holds,
    the `lake_created` at position 0 or a `checkpoint`."""
    v = events[0]["v"]
    framed = len(events) >= 2 and all(e["v"] == v for e in events)
    shared = {}
    for name, value in events[0].items() if framed else ():
        if name in UNFRAMED:
            continue
        if name in NESTED and isinstance(value, dict):
            common = {k: x for k, x in value.items()
                      if all(isinstance(e.get(name), dict) and k in e[name] and same(e[name][k], x) for e in events[1:])}
            if common:
                shared[name] = common
        elif all(name in e and same(e[name], value) for e in events[1:]):
            shared[name] = value
    lines = [canonical({"events": len(events), "frame": shared, "v": v})] if framed else []
    for event in events:
        line = dict(event)
        if not (event["position"] == 0 or event["body"]["kind"] == "checkpoint"):
            del line["position"], line["prev"]
        for name, value in shared.items():
            if name in NESTED and isinstance(value, dict):
                held = {k: x for k, x in line[name].items() if k not in value}
                if held:
                    line[name] = held
                else:
                    del line[name]
            else:
                del line[name]
        lines.append(canonical(line))
    return lines


def annotated(body):
    """Whether a declaration the event body carries holds a non-empty
    `annotations`: on a type, its fields, its relations and their link
    fields, a verb's payload fields or a function's inputs."""
    def decl(d):
        maps = [d.get("annotations")]
        for f in d.get("fields", []) + d.get("payload", []) + d.get("inputs", []):
            maps.append(f.get("annotations"))
        for r in d.get("relations", []):
            maps.append(r.get("annotations"))
            maps.extend(f.get("annotations") for f in r.get("fields", []))
        return any(maps)
    kind = body.get("kind")
    if kind == "declared":
        return decl(body["declaration"])
    if kind == "migrated":
        return decl(body["migration"]["to"])
    if kind == "write_proposed":
        w = body.get("write", {})
        if w.get("write") == "declare":
            return any(decl(d) for d in w["declarations"])
        if w.get("write") == "migrate":
            return decl(w["migration"]["to"])
    return False


def shows(what):
    """Name a check by what its line shows; `check` prints the name."""
    def named(f):
        f.__doc__ = what
        return f
    return named


def declaration(e):
    """The declaration a `declared` event carries, or none."""
    return e["body"].get("declaration", {}) if e["body"].get("kind") == "declared" else {}


def proposed(e, write):
    """The write a `write_proposed` event carries, when it is a `write`."""
    w = e["body"].get("write", {}) if e["body"].get("kind") == "write_proposed" else {}
    return w if w.get("write") == write else None


def derived(e):
    """The derived expressions of a declared type's fields."""
    return [f.get("derived", "") for f in declaration(e).get("fields", [])]


def ingest_id(e):
    """An ingest event's id from its members, `upstream` not among them, and
    its box, if it has one, under `v2` (log-format §3)."""
    b, boxed = e["body"], e.get("sealed", {}).get("box")
    parts = [e["source"].encode(), b["type"].encode(), b["key"].encode(), str(b["version"] - 1).encode(), canonical(b["patch"])]
    if boxed is None:
        return content_id(b"lakelands:ingest:v1", *parts)
    return content_id(b"lakelands:ingest:v2", *parts, boxed.encode())


def quarantined_id(e):
    """A `record_quarantined`'s id (log-format §3): its id's source,
    delivery and index, the version before, the cells, the box under
    `body.sealed` or nothing, and the refusal, under
    `lakelands:quarantined:v1`."""
    b = e["body"]
    i, boxed = b["id"], b.get("sealed", {}).get("box", "")
    return content_id(b"lakelands:quarantined:v1", i["source"].encode(), i["delivery"].encode(), str(i["index"]).encode(),
                      str(b["version"] - 1).encode(), canonical(b["cells"]), boxed.encode(), canonical(b["refusal"]))


def quarantined(e, delivery, version):
    """Whether the event is a `record_quarantined` of `erp`'s invoice
    `INV-9`, id `erp`, `q-1`, 0, at `version` in the call's `delivery`,
    refused for `zz`, its id made right."""
    b = e["body"]
    return (b["kind"] == "record_quarantined" and e.get("source") == "erp" and e.get("delivery") == delivery
            and b["id"] == {"source": "erp", "delivery": "q-1", "index": 0} and b["version"] == version
            and b["cells"].get("zz") == "x" and b["refusal"]["reason"]["code"] == "unknown_field"
            and quarantined_id(e) == e["id"])


def closes(e, source, delivery, why):
    """Whether the event is a `quarantine_closed` of the id `source`,
    `delivery`, 0, as `why`."""
    b = e["body"]
    return (b["kind"] == "quarantine_closed" and b["id"] == {"source": source, "delivery": delivery, "index": 0}
            and b["why"] == why and "delivery" not in e and "sealed" not in e)


def box_form(e):
    """Whether a box holds the members `sealed` names, as a verifier without
    the key tells (log-format §1.4): none of them in the patch, and the box
    padded base64 of at least the 16 bytes of the tag."""
    s, patch = e.get("sealed", {}), e["body"].get("patch", {})
    boxed = s.get("box")
    return (isinstance(boxed, str) and BASE64.fullmatch(boxed) is not None and len(boxed) >= 24
            and bool(s.get("fields")) and not any(f in patch for f in s["fields"]))


# The base64 a sealed value is written in (058), and the kinds that carry one.
BASE64 = re.compile(r"(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?")
SEALS = ("record_ingested", "output_recorded")
BY_A_WIDTH = re.compile(r"date_bucket\([^,]+, [0-9.]+[dhms],")
# What each line of `further.json` is there to show, by its `shows`.
SHOWS = {
    "rekeyed": shows("a `migrated` event with `rekeyed`")(
        lambda e: e["body"]["kind"] == "migrated" and bool(e["body"].get("rekeyed"))),
    "upstream": shows("an ingest that names its upstream lake and position, which its id leaves out")(
        lambda e: e["body"]["kind"] == "record_ingested" and e.get("upstream") == {"lake": "upstream-lake", "position": 42}
        and ingest_id(e) == e["id"]),
    "date_bucket": shows("a declared type whose derived field calls `date_bucket`")(
        lambda e: any("date_bucket(" in d for d in derived(e))),
    "proposed_declare": shows("a proposed set of declarations")(
        lambda e: bool((proposed(e, "declare") or {}).get("declarations"))),
    "proposed_migrate": shows("a proposed migration with its preflight's report")(
        lambda e: (proposed(e, "migrate") or {}).get("report", {}).get("lossless") is True),
    "proposed_migrate_recomputed": shows("a proposed migration whose report counts the live records it computes again")(
        lambda e: (proposed(e, "migrate") or {}).get("report", {}).get("recomputed") == 1),
    "proposed_plan": shows("a proposed set of declarations carrying its plan")(
        lambda e: any(t.get("recomputed") and t.get("unlive")
                      for t in ((proposed(e, "declare") or {}).get("plan") or {}).get("types", []))),
    "annotations": shows("a declaration carrying annotations")(
        lambda e: e["body"]["kind"] == "declared" and annotated(e["body"])),
    "derived_relation": shows("a declared type with a derived relation")(
        lambda e: any("derived" in r for r in declaration(e).get("relations", []))),
    "max_depth": shows("a declared trigger with `max_depth`")(
        lambda e: declaration(e).get("declare") == "trigger" and "max_depth" in declaration(e)),
    "retired_guard": shows("a declared trigger whose guard calls `retired`")(
        lambda e: declaration(e).get("declare") == "trigger" and "retired()" in declaration(e).get("when", "")),
    "view_params": shows("a declared view with parameters, one of which its `where` reads")(
        lambda e: bool(declaration(e).get("view", {}).get("params")) and "param(" in declaration(e)["view"].get("where", "")),
    "verb_on_type": shows("a declared verb on its type")(
        lambda e: declaration(e).get("declare") == "verb" and declaration(e).get("scope") == "type"),
    "verb_called_on_type": shows("a verb called on its type, with no `key`")(
        lambda e: e["body"]["kind"] == "verb_called" and "key" not in e["body"]),
    "view_merge": shows("a declared view that merges a source")(
        lambda e: bool(declaration(e).get("view", {}).get("merge"))),
    "value_type": shows("a declared value type")(
        lambda e: declaration(e).get("declare") == "value_type"),
    "proposed_tightening": shows("a proposed migration of a value type with its preflight's report")(
        lambda e: "report" in (proposed(e, "migrate_value_type") or {})
        and not proposed(e, "migrate_value_type").get("renames")),
    "floor": shows("a declared type whose derived field calls `floor`")(
        lambda e: any("floor(" in d for d in derived(e))),
    "date_bucket_by_width": shows("a declared type whose derived field calls `date_bucket` by a width")(
        lambda e: any(BY_A_WIDTH.search(d) for d in derived(e))),
    "in_set": shows("a declared object set whose `where` calls `in_set`")(
        lambda e: declaration(e).get("declare") == "object_set" and "in_set(" in declaration(e).get("where", "")),
    "relation_renames": shows("a `migrated` event whose migration renames a relation")(
        lambda e: e["body"]["kind"] == "migrated" and bool(e["body"]["migration"].get("relation_renames"))),
    "view_kept": shows("a `view_kept.` setting at its first version, which carries `made`")(
        lambda e: e["body"]["kind"] == "record_upserted" and e["body"]["type"] == "sys.setting"
        and e["body"]["key"].startswith("view_kept.") and e["body"]["version"] == 1 and e["body"].get("made") is True),
    "made_again": shows("a record made again: `made` at a version above 1")(
        lambda e: e["body"]["kind"] == "record_upserted" and e["body"]["version"] > 1 and e["body"].get("made") is True),
    "restated": shows("a proposed migration whose report holds `restated`")(
        lambda e: bool((proposed(e, "migrate") or {}).get("report", {}).get("restated"))),
    "initial": shows("a declared type whose field declares `initial`")(
        lambda e: any("initial" in f for f in declaration(e).get("fields", []))),
    "with_the_set": shows("a declaration that carries `with_the_set`")(
        lambda e: e["body"]["kind"] == "declared" and e["body"].get("with_the_set") is True),
    "value_type_migrated": shows("a `value_type_migrated` that renames a value")(
        lambda e: e["body"]["kind"] == "value_type_migrated" and bool(e["body"].get("renames"))),
    "proposed_renames": shows("a proposed migration of a value type that carries `renames`")(
        lambda e: bool((proposed(e, "migrate_value_type") or {}).get("renames"))),
    "pinned": shows("a proposed upsert that carries `pinned`")(
        lambda e: proposed(e, "upsert") is not None and e["body"].get("pinned") is True),
    "date_field": shows("a declared type with a field of the kind `date`")(
        lambda e: any(f["type"]["kind"] == "date" for f in declaration(e).get("fields", []))),
    "date_value_type": shows("a declared value type over the kind `date`")(
        lambda e: declaration(e).get("declare") == "value_type" and declaration(e).get("kind") == "date"),
    "date_value": shows("a record holding a date, a string of ten characters")(
        lambda e: e["body"]["kind"] == "record_upserted"
        and any(isinstance(x, str) and re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", x) for x in e["body"]["patch"].values())),
    "output_carried": shows("a recorded output that carries its `output`")(
        lambda e: e["body"]["kind"] == "output_recorded" and "output" in e["body"] and "output_at" not in e["body"]),
    "output_named": shows("a recorded output that names its output by `output_at`")(
        lambda e: e["body"]["kind"] == "output_recorded" and "output_at" in e["body"] and "output" not in e["body"]),
    "erasable": shows("a declared type with a field declared `erasable`")(
        lambda e: any(f.get("erasable") is True for f in declaration(e).get("fields", []))),
    "sealed_ingest": shows("an ingest whose `sealed` box holds the members it names, its id made with the box among its parts")(
        lambda e: e["body"]["kind"] == "record_ingested" and box_form(e) and ingest_id(e) == e["id"]),
    "sealed_output": shows("a recorded output sealed under the key of the source `sealed` names")(
        lambda e: e["body"]["kind"] == "output_recorded" and "source" in e.get("sealed", {})
        and isinstance(e["body"].get("output"), str) and BASE64.fullmatch(e["body"]["output"]) is not None),
    "set_across": shows("a declared object set whose `where` reads across an edge")(
        lambda e: declaration(e).get("declare") == "object_set" and "shelf.capacity" in declaration(e).get("where", "")),
    "trigger_across": shows("a declared trigger whose `when` reads across an edge and asks `exists`")(
        lambda e: declaration(e).get("declare") == "trigger" and "exists(shelf)" in declaration(e).get("when", "")
        and "shelf.capacity" in declaration(e)["when"]),
    "constraints": shows("a declared type with a constraint that admits at ingest and one that reads `previous`")(
        lambda e: [c.get("at_ingest", "refuse") for c in declaration(e).get("constraints", [])] == ["admit", "refuse"]
        and "previous(" in declaration(e)["constraints"][1]["holds"]),
    "source_forgotten": shows("a `source_forgotten` naming the source, the versions of its key and the act it belongs to")(
        lambda e: e["body"]["kind"] == "source_forgotten" and e["body"].get("source") == "crm"
        and e["body"].get("keys") == ["1"] and e["body"].get("act") == e["position"]
        and "sealed" not in e),
    "verb_authority": shows("a declared type with a field only its verbs write, `authority: verb`")(
        lambda e: any(f.get("authority") == "verb" for f in declaration(e).get("fields", []))),
    "admits": shows("a declared type with an authored field that admits a named source")(
        lambda e: any(f.get("authority") == "authored" and f.get("admits") == ["samples"]
                      for f in declaration(e).get("fields", []))),
    "verb_granted": shows("a declared verb kept to the callers granted it, `granted`")(
        lambda e: declaration(e).get("declare") == "verb" and declaration(e).get("granted") is True),
    "verb_preconditions": shows("a declared verb whose `requires` reads the call's payload and that names a precondition")(
        lambda e: declaration(e).get("declare") == "verb" and declaration(e).get("requires") == "payload.amount > 0"
        and [p.get("name") for p in declaration(e).get("preconditions", [])] == ["not_overpaid"]),
    "proposed_records": shows("a `write_proposed` whose write is `records`, a change to the records a condition selects, with its plan")(
        lambda e: e["body"]["kind"] == "write_proposed" and e["body"]["write"].get("write") == "records"
        and e["body"]["write"].get("where") == "title = 'open'" and e["body"]["write"].get("to") == {"set": {"title": "closed"}}
        and e["body"]["write"]["plan"]["records"]["selected"] == 2),
    "setting_declared": shows("a declared host setting with its type, unit, meaning and group")(
        lambda e: declaration(e).get("declare") == "setting" and declaration(e).get("key") == "vat_rate"
        and declaration(e).get("type") == {"kind": "decimal"} and declaration(e).get("group") == "operator"),
    "setting_group": shows("a `sys.setting` record carrying the `group` stamped from its declaration")(
        lambda e: e["body"]["kind"] == "record_upserted" and e["body"]["type"] == "sys.setting"
        and e["body"]["patch"].get("group") == "operator"),
    "setting_dated": shows("a `sys.setting` record holding a period from a date, `periods` whole and no `from` or `period`")(
        lambda e: e["body"]["kind"] == "record_upserted" and e["body"]["type"] == "sys.setting"
        and e["body"]["patch"] == {"periods": [{"from": "2027-01-01", "value": "0.21"}]}),
    "setting_corrected": shows("the correction of a period, `periods` whole again")(
        lambda e: e["body"]["kind"] == "record_upserted" and e["body"]["type"] == "sys.setting"
        and e["body"]["patch"] == {"periods": [{"from": "2027-01-01", "value": "0.2"}]}),
    "setting_at": shows("a declared type whose derived field calls `setting` with a date")(
        lambda e: "net * setting('vat_rate', sold_on)" in derived(e)),
    "delivery": shows("an ingest in the delivery its caller named, its id made without it")(
        lambda e: e["body"]["kind"] == "record_ingested" and e.get("delivery") == "batch-7" and ingest_id(e) == e["id"]),
    "withdrawn": shows("a declared withdrawal of a trigger, at the version after the one it withdraws")(
        lambda e: declaration(e) == {"declare": "withdraw", "kind": "trigger", "name": "shelved"}
        and e["body"]["version"] == 2),
    "retired_by_verbs": shows("a declared type whose records only its verbs retire, `retired_by: verbs`")(
        lambda e: declaration(e).get("retired_by") == "verbs"),
    "retire_effect": shows("a declared verb whose effect is `retire`")(
        lambda e: declaration(e).get("declare") == "verb" and declaration(e).get("effect") == "retire"),
    "untyped_input": shows("a declared function whose input states no `type`, which a type binds as a field of any kind")(
        lambda e: declaration(e).get("declare") == "function" and declaration(e).get("inputs")
        and all("type" not in i for i in declaration(e)["inputs"])),
    "values_removed": shows("a `values_removed` taking back one delivery of a source")(
        lambda e: e["body"]["kind"] == "values_removed" and e["body"].get("source") == "erp"
        and e["body"].get("selection") == {"delivery": "batch-7"} and "before" not in e["body"]),
    "removal_retires": shows("the `record_retired` of a record only the delivery taken back wrote")(
        lambda e: e["body"]["kind"] == "record_retired" and e["body"].get("key") == "INV-2"),
    "quarantined": shows("a `record_quarantined` of the delivery that first quarantined it, its id made under `lakelands:quarantined:v1`")(
        lambda e: quarantined(e, "q-1", 1)),
    "quarantined_again": shows("the next version of a quarantined record, its envelope naming its own call's delivery and its id the first's")(
        lambda e: quarantined(e, "q-2", 2)),
    "quarantined_sealed": shows("a `record_quarantined` whose erasable cell is sealed in one box in its payload, the box among its id's parts")(
        lambda e: e["body"]["kind"] == "record_quarantined" and e.get("source") == "hr" and "sealed" not in e
        and e["body"]["sealed"]["fields"] == ["email"] and "email" not in e["body"]["cells"]
        and BASE64.fullmatch(e["body"]["sealed"]["box"]) is not None and quarantined_id(e) == e["id"]),
    "resubmission_lands": shows("the ingest of a resubmission that lands")(
        lambda e: e["body"]["kind"] == "record_ingested" and e.get("delivery") == "q-4" and ingest_id(e) == e["id"]),
    "closed_resubmitted": shows("a `quarantine_closed` as `resubmitted`, in its resubmission's append")(
        lambda e: closes(e, "erp", "q-1", "resubmitted") and e.get("source") == "erp"),
    "closed_dismissed": shows("a `quarantine_closed` as `dismissed`, alone, its envelope naming the source")(
        lambda e: closes(e, "hr", "q-3", "dismissed") and e.get("source") == "hr" and e["origin"] == "authored"),
    "quarantined_constraint": shows("a `record_quarantined` refused `constraint`")(
        lambda e: e["body"]["kind"] == "record_quarantined" and e["body"]["refusal"]["reason"]["refusal"] == "constraint"
        and quarantined_id(e) == e["id"]),
    "lands": shows("an ingest naming no resubmission that lands a quarantined record's key")(
        lambda e: e["body"]["kind"] == "record_ingested" and e["body"]["key"] == "INV-10" and ingest_id(e) == e["id"]),
    "closed_landed": shows("a `quarantine_closed` as `landed`, the store's, in the append that landed its key")(
        lambda e: closes(e, "erp", "q-5", "landed") and e["writer"] == "system:lakelands"),
    "quarantined_removed": shows("a `record_quarantined` a removal takes back")(
        lambda e: e["body"]["kind"] == "record_quarantined" and e.get("delivery") == "q-7" and quarantined_id(e) == e["id"]),
    "removes_quarantined": shows("a `values_removed` of a delivery that landed nothing")(
        lambda e: e["body"]["kind"] == "values_removed" and e["body"].get("selection") == {"delivery": "q-7"}),
    "closed_removed": shows("a `quarantine_closed` as `removed`, in the removal's append")(
        lambda e: closes(e, "erp", "q-7", "removed") and e["writer"] == "system:lakelands"),
    "erased_record": shows("a `values_erased` of one record, every hand's values, naming no key")(
        lambda e: e["body"]["kind"] == "values_erased" and e["writer"] == "system:lakelands"
        and e["body"].get("selection") == {"record": {"type": "invoice", "key": "INV-10"}}
        and "keys" not in e["body"] and "apart" not in e["body"]),
    "erased_field": shows("a `values_erased` of one field of one record")(
        lambda e: e["body"]["kind"] == "values_erased"
        and e["body"].get("selection") == {"record": {"type": "invoice", "key": "INV-9", "field": "amount"}}
        and "keys" not in e["body"] and "apart" not in e["body"]),
    "erased_quarantined": shows("a `values_erased` of a quarantined id, every version of it")(
        lambda e: e["body"]["kind"] == "values_erased"
        and e["body"].get("selection") == {"quarantined": {"source": "erp", "delivery": "q-1", "index": 0}}),
    "erased_keys": shows("a `values_erased` that destroys a version of a source's key and a key apart")(
        lambda e: e["body"]["kind"] == "values_erased" and e["body"].get("keys") == ["1"]
        and e["body"].get("apart") == ["a1"] and "record" in e["body"].get("selection", {})),
    "delivery_own": shows("an ingest in the store's own delivery, `d` and the position of its call's first event")(
        lambda e: e["body"]["kind"] == "record_ingested" and e.get("delivery") == f"d{e['position']}"
        and ingest_id(e) == e["id"]),
    "removed_before": shows("a `values_removed` taking back what a source wrote before a time, naming the first position it does not reach")(
        lambda e: e["body"]["kind"] == "values_removed" and e["body"].get("source") == "erp"
        and set(e["body"].get("selection", {})) == {"written_before"} and e["body"].get("before") == e["position"]
        and "keys" not in e["body"]),
    "sealed_apart": shows("an ingest of a delivery sealed apart, whose `sealed` names a version and the delivery's own key in `apart`")(
        lambda e: e["body"]["kind"] == "record_ingested" and e.get("sealed", {}).get("apart") == ["a1"]
        and e.get("delivery") == "late" and ingest_id(e) == e["id"] and box_form(e)),
    "sealed_apart_output": shows("a recorded output sealed under a version composed with a delivery's key apart")(
        lambda e: e["body"]["kind"] == "output_recorded" and e.get("sealed", {}).get("apart") == ["a1"]
        and "source" in e["sealed"] and BASE64.fullmatch(e["body"].get("output", "")) is not None),
    "removed_apart": shows("a `values_removed` that destroys a delivery's key apart and no version")(
        lambda e: e["body"]["kind"] == "values_removed" and e["body"].get("apart") == ["a1"]
        and "keys" not in e["body"]),
    "removed_seen_before": shows("a `values_removed` taking back what a source says it observed before a time, naming no position")(
        lambda e: e["body"]["kind"] == "values_removed" and e["body"].get("source") == "erp"
        and set(e["body"].get("selection", {})) == {"seen_before"} and "before" not in e["body"]
        and "keys" not in e["body"] and "apart" not in e["body"]),
    "removed_deliveries": shows("a `values_removed` taking back a set of a source's deliveries, its ids in order, naming no position")(
        lambda e: e["body"]["kind"] == "values_removed" and e["body"].get("source") == "erp"
        and e["body"].get("selection") == {"deliveries": ["batch-7", "d68"]} and "before" not in e["body"]
        and "keys" not in e["body"] and "apart" not in e["body"]),
    "removal_apart_retires": shows("the `record_retired` of a record only the delivery sealed apart wrote")(
        lambda e: e["body"]["kind"] == "record_retired" and e["body"].get("key") == "c5"),
    "removal_by_time_retires": shows("the `record_retired` of a record only what was taken back by time wrote")(
        lambda e: e["body"]["kind"] == "record_retired" and e["body"].get("key") == "INV-3"),
    "retired_date_record": shows("a `record_retired` of a record that holds a date, one version on")(
        lambda e: e["body"]["kind"] == "record_retired" and e["body"]["type"] == "due" and e["body"]["version"] == 2),
    "function_risk": shows("a declared function whose backing reaches outside the lake, declared above `low` risk")(
        lambda e: declaration(e).get("declare") == "function" and declaration(e).get("backing") != "expr"
        and declaration(e).get("risk") in ("medium", "high")),
    "computed_by_function": shows("a declared type with a field computed by a function")(
        lambda e: declaration(e).get("declare") == "type"
        and any(f.get("function") for f in declaration(e).get("fields", []))),
    "computed_write": shows("a write of a type that a function computes a field of, which makes its call due")(
        lambda e: e["body"]["kind"] == "record_upserted" and e["body"]["type"] == "alert"),
    "proposed_compute": shows("a proposed call of a function: the record, the field and the call's digest on that record as the write at its cause made it, with no inputs, and that write as its cause")(
        lambda e: (proposed(e, "compute") or {}).get("input") == sha(canonical({
            "call": sha(canonical({"function": "notify", "inputs": {"subject": "disk full"},
                                   "config": {"url": "https://notify.example/send"}})),
            "record": ["alert", "a1"], "made": 55}))
        and "inputs" not in proposed(e, "compute") and e.get("cause") == 55),
    "trigger_change_guard": shows("a declared trigger whose guard reads `created()`, strict, naming the kinds of change that fire it")(
        lambda e: declaration(e).get("declare") == "trigger" and declaration(e).get("when") == "created()"
        and declaration(e).get("when_strict") is True and declaration(e).get("on_changes") == ["upserted", "ingested"]),
    "slip_write": shows("an authored write that makes a slip, for the principal its envelope names beside its writer, on the occasion and the door its context names")(
        lambda e: e["body"]["kind"] == "record_upserted" and e["body"]["type"] == "slip" and e["body"]["made"] is True
        and e.get("on_behalf_of") == "human:reader" and "on_behalf_of" not in e["context"]
        and e["context"].get("occasion") == "live" and e["context"].get("asked_through") == "mcp_stdio"),
    "fired_change": shows("a `trigger_fired` of a trigger whose guard reads `created()`, naming the kind of change at its cause, and that the change made the record")(
        lambda e: e["body"]["kind"] == "trigger_fired" and e["body"].get("change") == "upserted"
        and e["body"].get("created") is True and e["body"]["trigger"] == "slip_made" and e.get("cause") == 61),
    "reaction_write": shows("a reaction one deeper than the write it reacts to, naming the firing as its cause")(
        lambda e: e["body"]["kind"] == "record_upserted" and e["context"] == {"depth": 1, "origin": "reactive"}
        and e.get("cause") == 62),
    "trigger_dropped": shows("a `trigger_dropped` at the trigger's own bound, in place of a firing")(
        lambda e: e["body"]["kind"] == "trigger_dropped" and e["body"]["trigger"] == "slip_made"
        and e["body"]["depth"] == 1 and e["body"]["max_depth"] == 1 and e["body"]["bound"] == "trigger"
        and e.get("cause") == 63),
}
# The one misplaced member each line of `misplaced` carries.
MISPLACED = {
    "upstream_on_another_kind": shows("`upstream` on an event that is not a `record_ingested`, which a reader refuses")(
        lambda e: "upstream" in e and e["body"]["kind"] != "record_ingested"),
    "cause_in_context": shows("`cause` inside `context`, which a reader refuses")(
        lambda e: "cause" in e["context"]),
    "on_behalf_of_in_context": shows("`on_behalf_of` inside `context`, which a reader refuses")(
        lambda e: "on_behalf_of" in e["context"] and "on_behalf_of" not in e),
    "sealed_on_another_kind": shows("`sealed` on an event that is neither a `record_ingested` nor an `output_recorded`, which a reader refuses")(
        lambda e: "sealed" in e and e["body"]["kind"] not in SEALS),
    "delivery_on_another_kind": shows("`delivery` on an event that is not a `record_ingested`, which a reader refuses")(
        lambda e: "delivery" in e and e["body"]["kind"] != "record_ingested"),
    "output_twice": shows("both `output` and `output_at`, which a reader refuses")(
        lambda e: e["body"]["kind"] == "output_recorded" and "output" in e["body"] and "output_at" in e["body"]),
    "sealed_for_another_source": shows("`sealed` on a `record_ingested` naming another source than its envelope, which a reader refuses")(
        lambda e: e["body"]["kind"] == "record_ingested" and e["sealed"].get("source", e.get("source")) != e.get("source")),
    "sealed_without_box": shows("`sealed` on a `record_ingested` with no box, the patch not holding its member, which a reader refuses")(
        lambda e: e["body"]["kind"] == "record_ingested" and "box" not in e["sealed"] and "email" not in e["body"]["patch"]),
}


# A block's first line (log-format §1.5): what `block` holds, and what a
# line inside it leaves out, which the block decides.
BLOCK = ("end", "events", "first", "hash", "prev", "raw", "stored")
LEFT_OUT = ("hash", "position", "prev", "v")


def decided_id(e):
    """The id an event's members decide (log-format §3): an ingest's or a
    quarantined record's; any other event's is none."""
    kind = e["body"].get("kind")
    if kind == "record_ingested":
        return ingest_id(e)
    if kind == "record_quarantined":
        return quarantined_id(e)
    return None


def block_form(events):
    """The lines a writer of this format puts inside a block of `events`,
    one append's (log-format §1.5): the writer's form of them (§1.2), and
    each event's line leaving out `hash`, `v` and an `id` its members
    decide as well."""
    lines = writer_form(events)
    framed = len(lines) > len(events)
    out = lines[:1] if framed else []
    for event, line in zip(events, lines[1:] if framed else lines, strict=True):
        line = {k: x for k, x in json.loads(line).items() if k not in LEFT_OUT}
        if decided_id(event) == event["id"]:
            del line["id"]
        out.append(canonical(line))
    return out


def units(raw, need):
    """Each unit of a segment file's bytes, in order: a line, with None, or
    a block's first line read and its stored bytes. A block's stored bytes
    follow its first line's line feed and end with one of their own."""
    at = 0
    while at < len(raw):
        end = raw.find(b"\n", at)
        need(end >= 0, "the file ends inside a line")
        line, at = raw[at:end], end + 1
        # A group's commit line (log-format §4.2) holds no event;
        # `commit_lines` checks it.
        if line.startswith(COMMIT):
            continue
        if not line.startswith(b'{"block":'):
            yield line, None
            continue
        try:
            head = json.loads(line.decode("utf-8"))
        except ValueError as e:
            need(False, f"the line is JSON ({e})")
        need(canon(head, lambda why: need(False, why)) == line, "the line is canonical")
        need(reads_format(head.get("v")), f"it is written in log format {head.get('v')}, which this release does not read; it reads {OLDEST} to {FORMAT}")
        b = head.get("block")
        need(set(head) == {"block", "v"} and isinstance(b, dict) and set(b) == set(BLOCK)
             and all(type(b[k]) is int and b[k] >= 0 for k in ("end", "events", "first", "raw", "stored"))
             and b["events"] >= 1 and b["end"] >= b["first"] + b["events"] - 1
             and all(isinstance(b[k], str) for k in ("hash", "prev")),
             "a block's first line holds `block` and `v` alone, `block` its `end`, `events` from 1, "
             "`first`, `hash`, `prev`, `raw` and `stored`")
        z = raw[at:at + b["stored"]]
        need(len(z) == b["stored"] and raw[at + b["stored"]:at + b["stored"] + 1] == b"\n",
             "the block's `stored` bytes and a line feed follow its first line")
        at += b["stored"] + 1
        yield head, z


def block_events(head, z, need, before):
    """The events a block restores (log-format §1.5), after the event
    `before`: its stored bytes inflated by zlib to its `raw` bytes of
    lines, a frame line first where it holds one, and each event from its
    line, the frame's members, `position` and `prev` from the event before
    it, `v` from the block, the `id` its members decide where the line
    leaves it out, and its hash over all of that; the last hash is the
    block's `hash`. Answers the events and the inflated lines."""
    b = head["block"]
    need(before is not None, "a segment's first event is a line, never a block")
    need(b["first"] == before[0] + 1, f"the block's first position {b['first']} is not the position after {before[0]}")
    need(b["prev"] == before[1], "the block's `prev` does not name the hash of the event before it")
    try:
        raw = zlib.decompress(z)
    except zlib.error as e:
        need(False, f"the block's bytes do not inflate by zlib ({e})")
    need(len(raw) == b["raw"] and raw.endswith(b"\n"), "the block inflates to the `raw` bytes of lines its first line names")
    lines, members, events = raw[:-1].split(b"\n"), {}, []
    prev = b["prev"]
    for i, line in enumerate(lines):
        try:
            read = json.loads(line.decode("utf-8"))
        except ValueError as e:
            need(False, f"a block's line is JSON ({e})")
        need(canon(read, lambda why: need(False, why)) == line, "a block's line is canonical")
        if i == 0 and ("events" in read or "frame" in read):
            need(set(read) == {"events", "frame", "v"} and read["v"] == head["v"] and read["events"] == b["events"]
                 and isinstance(read["frame"], dict) and not any(k in UNFRAMED for k in read["frame"]),
                 "a block's frame line holds `events`, the block's, `frame` and `v` alone")
            members = read["frame"]
            continue
        need("events" not in read and "frame" not in read, "a frame line stands among a block's event lines")
        need(not any(k in read for k in LEFT_OUT), "a block's line holds `hash`, `position`, `prev` or `v`, which the block decides")
        event = with_frame(read, members, need)
        event.update(position=b["first"] + len(events), prev=prev, v=head["v"])
        if "id" not in event:
            event["id"] = decided_id(event)
            need(event["id"] is not None, "a block's line leaves out an `id` its members do not decide")
        event["hash"] = prev = sha(canonical({k: x for k, x in event.items() if k != "hash"}))
        events.append(event)
    need(len(events) == b["events"], f"the block holds {len(events)} events and names {b['events']}")
    need(prev == b["hash"], "the block's last event does not hash to the block's `hash`")
    return events, lines


def segment_events(raw, need):
    """Each event a segment file's bytes restore, in order: its lines as
    `restored` reads them, and its blocks as `block_events` does; an
    append's blocks run unbroken to its `end`, and a file that ends
    before it holds an append cut short (log-format §1.5)."""
    units_of, held, before, open_end = units(raw, need), [], None, None

    def lines():
        for unit, z in units_of:
            if z is not None:
                held.append((unit, z))
                return
            need(open_end is None, f"a line stands inside an append that ends at {open_end}")
            yield unit

    while True:
        for event in restored(lines(), need, before):
            before = (event["position"], event["hash"])
            yield event
        if not held:
            break
        unit, z = held.pop()
        need(open_end in (None, unit["block"]["end"]), f"an append's blocks end before its last position {open_end}")
        events, _ = block_events(unit, z, need, before)
        yield from events
        before = (events[-1]["position"], events[-1]["hash"])
        open_end = unit["block"]["end"] if unit["block"]["end"] > before[0] else None
    need(open_end is None, f"an append's blocks end before its last position {open_end}")


COMMIT = b'["c",'

# How the blocks lake's units fall into appends, each closed by a commit
# line in `committed/`: the four lines that make the lake, two appends of
# a line, the delivery's two blocks, and an append of a line.
GROUPS = (4, 1, 1, 2, 1)


def spans(raw, events):
    """Each unit of a segment file's bytes `units` reads, with the events
    `events` (the segment's, as `segment_events` restores them) it holds:
    its offset, its bytes with their line feed, the length an index line
    names, its events and whether it is a block. A commit line holds none
    and is answered as itself, a frame line on a line of its own as a unit
    of no event."""
    at, taken = 0, 0
    while at < len(raw):
        start, end = at, raw.index(b"\n", at)
        line, at = raw[start:end], end + 1
        if line.startswith(COMMIT):
            yield start, raw[start:at], len(line), None, False
            continue
        if line.startswith(b'{"block":'):
            b = json.loads(line.decode("utf-8"))["block"]
            at += b["stored"] + 1
            n, block = b["events"], True
        else:
            read = json.loads(line.decode("utf-8"))
            n, block = (0 if "body" not in read and ("events" in read or "frame" in read) else 1), False
        yield start, raw[start:at], at - start - 1, events[taken:taken + n], block
        taken += n


def index_lines(group, first, full=False):
    """The index lines of a group of units `spans` answers in the segment
    starting at `first` (log-format §4.2): for each event `["e", position,
    fence, offset, length, id, prev, hash]`, the offset and length its
    line's or its block's, `id` empty (a block that restores decides its
    ids), `prev` only on the segment's first event, and `hash` on a line's
    event and on a block's last. With `full`, a block's events name their
    id and hash each, the form an engine writes for a block that does not
    restore as it was handed."""
    out = []
    for at, _, length, events, block in group:
        for j, e in enumerate(events):
            whole = full and block
            out.append(["e", e["position"], e["fence"], at, length, e["id"] if whole else "",
                        e["prev"] if e["position"] == first else "",
                        e["hash"] if whole or not block or j == len(events) - 1 else ""])
    return out


def commit_of(lines):
    """The commit line of a group with the index lines `lines`."""
    return COMMIT + json.dumps(lines, separators=(",", ":"), ensure_ascii=False).encode("utf-8") + b"]"


def commit_lines(raw, events, first, need):
    """Check each commit line of a segment file's bytes against the group
    it closes (log-format §4.2): it holds `"c"` and its group's index
    lines, the first naming where a line or block after the commit line
    before it begins, and they are, in the one form `commit_of` writes,
    exactly the index lines of the units from there to the commit line.
    `need(ok, why, position)` says a break at the group's first position
    and exits."""
    pending = []
    for at, unit, length, held, block in spans(raw, events):
        if held is not None:
            pending.append((at, unit, length, held, block))
            continue
        here = next((u[3][0]["position"] for u in pending if u[3]), events[-1]["position"] + 1 if events else first)
        line = unit[:-1]
        try:
            read = json.loads(line.decode("utf-8"))
        except ValueError:
            read = None
        lines = read[1] if isinstance(read, list) and len(read) == 2 and read[0] == "c" else None
        need(isinstance(lines, list) and lines and all(isinstance(x, list) and len(x) == 8 for x in lines),
             "a commit line holds `\"c\"` and its group's index lines", here)
        starts = [u[0] for u in pending]
        need(lines[0][3] in starts and type(lines[0][3]) is int,
             f"the commit line's first index line names offset {lines[0][3]}, where no line or block of its group begins", here)
        group = pending[starts.index(lines[0][3]):]
        here = next((u[3][0]["position"] for u in group if u[3]), here)
        need(all(u[3] for u in group), "a commit line's group holds a frame line on a line of its own", here)
        want, full = index_lines(group, first), index_lines(group, first, True)
        need(len(lines) == len(want) and all(x in (w, f) for x, w, f in zip(lines, want, full))
             and line == commit_of(lines),
             "the commit line does not hold its group's index lines: each event's position, fence, offset, length, id, prev and hash", here)
        pending = []


def committed(raw):
    """The blocks lake's segment file `raw` with a commit line closing each
    of its appends (`GROUPS`), as a file-based engine of format 30 writes
    it (log-format §4.2), and the same file with the second group's commit
    line naming, as its one event's hash, the hash of the event before it."""
    events = list(segment_events(raw, lambda ok, why: ok or sys.exit(f"FAIL blocks: {why}")))
    units, out, groups = list(spans(raw, events)), b"", []
    if len(units) != sum(GROUPS):
        sys.exit(f"FAIL committed: the blocks lake holds {len(units)} units, and its appends {sum(GROUPS)}")
    for n in GROUPS:
        group = []
        for _, unit, length, held, block in units[:n]:
            group.append((len(out), unit, length, held, block))
            out += unit
        units = units[n:]
        groups.append(index_lines(group, events[0]["position"]))
        out += commit_of(groups[-1]) + b"\n"
    bad = [list(x) for x in groups[1]]
    bad[0][7] = events[bad[0][1] - 1]["hash"]
    return out, out.replace(commit_of(groups[1]), commit_of(bad), 1)


def verify_dir(root):
    """Check the segment files under `root/log/` alone; see the module doc."""
    log = root / "log"
    files = sorted(p for p in log.iterdir() if p.suffix == ".jsonl") if log.is_dir() else []
    check(bool(files), f"{root}/log holds segment files")
    position, prev, known_at = 0, ZEROS, ""
    # The formats a lake holds never fall: each line's is the floor for
    # those after it (log-format §6).
    floor = OLDEST
    sealed = []
    # The fence before (log-format §4).
    fence = 0

    def need(ok, why):
        if not ok:
            print(f"FAIL position {position}: {why}")
            sys.exit(1)

    for i, path in enumerate(files):
        first = position
        need(len(path.stem) == 20 and path.stem.isdigit() and int(path.stem) == first,
             f"{path.name} is the file starting at {first}, named in 20 digits")
        raw = path.read_bytes()
        need(raw, f"{path.name} holds an event")
        need(raw.endswith(b"\n"), f"{path.name} ends in a line feed")
        # The segment's digest is over its events as restored (§4.2).
        digested, held = hashlib.sha256(), []
        for event in segment_events(raw, need):
            held.append(event)
            digested.update(canonical(event) + b"\n")
            need(event.get("position") == position, f"the line is position {event.get('position')}")
            v = event.get("v")
            need(reads_format(v), f"it is written in log format {v}, which this release does not read; it reads {OLDEST} to {FORMAT}")
            need(v >= floor, f"it is written in log format {v}, below the format {floor} of an event before it: a lake's formats never fall")
            floor = v
            kind = event["body"].get("kind")
            made = event["body"].get("format") if kind == "lake_created" else v
            need(made == v, f"`lake_created` says format {made}, and its line is in format {v}")
            f = event.get("fence")
            need(type(f) is int and f >= fence, f"fence {f} is not below the fence {fence} before it")
            fence = f
            need("cause" not in event.get("context", {}),
                 "`context` carries `cause`, which the envelope carries")
            need("on_behalf_of" not in event.get("context", {}),
                 "`context` carries `on_behalf_of`, which the envelope carries")
            need("asked_through" not in event.get("context", {}) or v >= 26,
                 f"`context` carries `asked_through`, which a format before 26 does not carry; it is written in format {v}")
            need("upstream" not in event or event["body"].get("kind") == "record_ingested",
                 f"a `{event['body'].get('kind')}` event carries `upstream`, which only a `record_ingested` event carries")
            body = event["body"]
            if (body.get("kind") == "output_recorded" and str(body.get("seam")).startswith("embed:")
                    and "output" in body and "sealed" not in event and not isinstance(body["output"], dict)):
                need(vector_base64(body["output"]) if v >= 31 else isinstance(body["output"], list),
                     f"an embedding's `output` is not the kind format {v} writes a vector as")
            need("sealed" not in event or event["body"].get("kind") in SEALS,
                 f"a `{event['body'].get('kind')}` event carries `sealed`, which only a `record_ingested` or an `output_recorded` carries")
            named = event.get("sealed", {}).get("source")
            need(event["body"].get("kind") != "record_ingested" or named in (None, event.get("source")),
                 f"a `record_ingested` of `{event.get('source')}` carries `sealed` naming `{named}`, which is not its own source")
            boxed = "box" in event.get("sealed", {})
            need(not boxed or event["body"].get("kind") == "record_ingested",
                 f"a `{event['body'].get('kind')}` event carries `sealed.box`, which only a `record_ingested` carries")
            need("sealed" not in event or event["body"].get("kind") != "record_ingested" or boxed,
                 "a `record_ingested` carries `sealed` with no box, which is where its members are sealed")
            need(not boxed or box_form(event), "its box holds the members `sealed` names, none of them in the patch")
            need("delivery" not in event or event["body"].get("kind") in ("record_ingested", "record_quarantined"),
                 f"a `{event['body'].get('kind')}` event carries `delivery`, which only a `record_ingested` or a `record_quarantined` carries")
            inner = event["body"].get("sealed", {}) if event["body"].get("kind") == "record_quarantined" else {}
            need(not inner or (BASE64.fullmatch(inner.get("box", "")) is not None and len(inner["box"]) >= 24
                               and bool(inner.get("fields")) and not any(f in event["body"]["cells"] for f in inner["fields"])),
                 "its box holds the cells `sealed` names, none of them in the cells")
            # known_at in its one form (§1.3), whose text orders as its
            # instant does, and never before the event before it.
            k = event.get("known_at")
            need(isinstance(k, str) and ONE_FORM.fullmatch(k) is not None,
                 f"known_at {k} is in the one form YYYY-MM-DDTHH:MM:SS.ffffffZ")
            need(k >= known_at, f"known_at {k} is not before the {known_at} before it")
            known_at = k
            need(event.get("prev") == prev, "prev names the hash of the event before it")
            body = {k: x for k, x in event.items() if k != "hash"}
            need(sha(canonical(body)) == event.get("hash"), "the hash is SHA-256 of the line without it")
            is_checkpoint = event["body"].get("kind") == "checkpoint"
            if position == first and i > 0:
                need(is_checkpoint, "a later file starts with a checkpoint")
            if is_checkpoint:
                b = event["body"]
                need(position == first and i > 0, "a checkpoint is the first event of a later file")
                need(b.get("through") == position - 1, "the checkpoint names the position before it")
                need(b.get("hash") == prev, "the checkpoint repeats the sealed segment's last hash")
                need(b.get("segments") == sealed, "the checkpoint lists every file before it with its digest")
            prev = event["hash"]
            position += 1
        need(position > first, f"{path.name} holds an event")

        def need_at(ok, why, at):
            if not ok:
                print(f"FAIL position {at}: {why}")
                sys.exit(1)

        commit_lines(raw, held, first, need_at)
        sealed.append({"first": first, "last": position - 1, "digest": digested.hexdigest()})
        print(f"ok   {path.name}: positions {first}..{position - 1}")
    print(f"ok   {root}: verified through position {position - 1}, hash {prev}")


def restamp(event, n, prev):
    """The event in format `n` after the hash `prev`: its `v`, a
    `lake_created`'s `format`, its `prev`, and its `hash` made right."""
    event["v"] = n
    if event["body"]["kind"] == "lake_created":
        event["body"]["format"] = n
    event["prev"] = prev
    event["hash"] = sha(canonical({k: x for k, x in event.items() if k != "hash"}))
    return event


def stamp_log(root, n):
    """Rewrite the segment files under `root/log/` in format `n`: each
    line restamped after the one before it, a checkpoint's body made to
    repeat the hash before it and to list the files before it as they
    are now. Answers the events and each file's `first`, `last` and
    `digest`."""
    prev, events, sealed = ZEROS, [], []
    for path in sorted((root / "log").glob("*.jsonl")):
        lines = []
        for line in path.read_bytes()[:-1].split(b"\n"):
            event = json.loads(line.decode("utf-8"))
            if event["body"]["kind"] == "checkpoint":
                event["body"].update(hash=prev, segments=list(sealed))
            lines.append(restamp(event, n, prev))
            prev = event["hash"]
        raw = b"".join(canonical(e) + b"\n" for e in lines)
        path.write_bytes(raw)
        sealed.append({"first": lines[0]["position"], "last": lines[-1]["position"], "digest": sha(raw)})
        events += lines
    return events, sealed


def stamp_blocks(root, n):
    """Rewrite the blocks lake's one segment file under `root/log/` in
    format `n`: each event restamped after the one before it, a line
    written again with the members it held, and a block's lines formed
    again and compressed by zlib at level 6, its first line's `hash`,
    `prev`, `raw` and `stored` made right. Answers the bytes written."""
    path = root / "log" / f"{0:020}.jsonl"
    raw = path.read_bytes()
    need = lambda ok, why: ok or sys.exit(f"FAIL {path}: {why}")  # noqa: E731
    events, out, prev = list(segment_events(raw, need)), [], ZEROS
    for unit, z in units(raw, need):
        if z is None:
            held = json.loads(unit)
            event = restamp(events.pop(0), n, prev)
            out.append(canonical({k: x for k, x in event.items() if k in held}))
            prev = event["hash"]
            continue
        b, inner = unit["block"], []
        for event in events[:b["events"]]:
            inner.append(restamp(event, n, prev))
            prev = inner[-1]["hash"]
        del events[:b["events"]]
        lines = b"".join(line + b"\n" for line in block_form(inner))
        z = zlib.compress(lines, 6)
        head = {"block": {**b, "hash": prev, "prev": inner[0]["prev"], "raw": len(lines), "stored": len(z)}, "v": n}
        out.append(canonical(head) + b"\n" + z)
    written = b"".join(u + b"\n" for u in out)
    path.write_bytes(written)
    return written


def stamp_carried_up(old, n):
    """Rewrite `carried-up`, the oldest format's vectors carried up by a
    writer's open, with the carry in format `n`: a line in `OLDEST` stays
    in it, one in `FORMAT` becomes `n`, and the chain, the checkpoint's
    body and each file's digest are made right."""
    prev, sealed = ZEROS, []
    for path in sorted((HERE / "carried-up" / "log").glob("*.jsonl")):
        lines = []
        for line in path.read_bytes()[:-1].split(b"\n"):
            event = json.loads(line.decode("utf-8"))
            v = event["v"]
            if v not in (OLDEST, old):
                sys.exit(f"FAIL carried-up: an event of format {v}, and --stamp moves {OLDEST} and {old} alone")
            if event["body"]["kind"] == "checkpoint":
                event["body"].update(hash=prev, segments=list(sealed))
            lines.append(restamp(event, OLDEST if v == OLDEST else n, prev))
            prev = event["hash"]
        raw = b"".join(canonical(e) + b"\n" for e in lines)
        path.write_bytes(raw)
        sealed.append({"first": lines[0]["position"], "last": lines[-1]["position"], "digest": sha(raw)})


def stamp(n):
    """Rewrite the vectors in place as the same lake's log in format `n`.

    The chain is walked once, in the order its positions run: the segment
    files, then the events of `further.json`. Every line gets `v` `n`
    (and `lake_created` its `format`), the `prev` its new predecessor's
    hash gives it, and its own hash; the checkpoint gets the sealed
    file's new last hash and digest; the hashes `further.json` and
    `expected.json` repeat get what the lines now hash to. A `misplaced`
    line is restamped after the position before its own, so it stays
    refused for its one reason alone, and so is
    `negative/known-at-goes-back`. The framed append of `framed.json` is
    restamped after them and its stored lines written again; its breaks
    move to format `n`, and the ingest of `boxed.json` and the append of
    `apart.json` after it. The blocks lake is restamped on its own
    chain, its blocks formed and compressed again, and
    `negative/torn-between-blocks` cut from it again, and `committed` and
    `negative/commit-line-tampered` written from it with their commit
    lines. `negative/another-format` is written
    from the first segment, its last event in format `n - 1`, and
    `negative/newer-format` from it in format `n + 1`. `carried-up`, the
    oldest format's vectors carried up by a writer's open, is restamped as
    the same lake: its events in `OLDEST` stay, the one that carried it up
    becomes `n`. No id moves: an id is random or made from members that leave `v`
    out, and `main` recomputes them after this. Last, `FORMAT`
    in this file's source becomes `n`; `OLDEST` stays, since a release
    reads every format from it."""
    global FORMAT
    old, FORMAT = FORMAT, n
    events, sealed = stamp_log(HERE, n)
    path = HERE / "further.json"
    further = json.loads(path.read_text("utf-8"))
    # A member this does not know may hold a hash of the chain.
    other = set(further) - {"about", "events", "misplaced"}
    for entry, known in [(e, {"shows", "about", "line", "hash"}) for e in further["events"]] + [
            (e, {"shows", "about", "line"}) for e in further["misplaced"]]:
        other |= set(entry) - known
    if other:
        sys.exit(f"FAIL further.json: --stamp does not know the members {sorted(other)}")
    for entry in further["events"]:
        event = json.loads(entry["line"])
        if event["position"] != len(events):
            sys.exit(f"FAIL further.json: position {event['position']} does not continue the chain at {len(events)}")
        events.append(restamp(event, n, events[-1]["hash"]))
        entry["line"], entry["hash"] = canonical(event).decode("utf-8"), event["hash"]
    for entry in further["misplaced"]:
        event = json.loads(entry["line"])
        before = events[event["position"] - 1]["hash"]
        entry["line"] = canonical(restamp(event, n, before)).decode("utf-8")
    path.write_text(json.dumps(further, indent=2, ensure_ascii=False) + "\n", "utf-8")

    # A recorded embedding follows them too, apart from the framed append.
    path = HERE / "vector.json"
    vector = json.loads(path.read_text("utf-8"))
    if set(vector) - {"about", "line", "hash"}:
        sys.exit("FAIL vector.json: --stamp does not know a member of it")
    event = restamp(json.loads(vector["line"]), n, events[-1]["hash"])
    vector["line"], vector["hash"] = canonical(event).decode("utf-8"), event["hash"]
    path.write_text(json.dumps(vector, indent=2, ensure_ascii=False) + "\n", "utf-8")

    # The framed append follows them: its events restamped, its stored
    # lines the writer's form of them again, and each break's lines and
    # flaw moved to the new format, its hashes, which no reader reaches,
    # left as they were.
    path = HERE / "framed.json"
    framed = json.loads(path.read_text("utf-8"))
    other = set(framed) - {"about", "after", "stored", "events", "breaks"}
    for entry in framed["breaks"]:
        other |= set(entry) - {"shows", "about", "after", "stored", "refused"}
    if other:
        sys.exit(f"FAIL framed.json: --stamp does not know the members {sorted(other)}")
    framed["after"] = {"position": events[-1]["position"], "hash": events[-1]["hash"]}
    appended = []
    for entry in framed["events"]:
        event = restamp(json.loads(entry["line"]), n, (appended or events)[-1]["hash"])
        appended.append(event)
        entry["line"], entry["hash"] = canonical(event).decode("utf-8"), event["hash"]
    framed["stored"] = [line.decode("utf-8") for line in writer_form(appended)]

    def moved(line):
        line["v"] += n - FORMAT
        return canonical(line).decode("utf-8")

    for entry in framed["breaks"]:
        entry["stored"] = [moved(json.loads(line)) for line in entry["stored"]]
        entry["after"] = entry["after"] and framed["after"]
        flaw = entry["refused"]["flaw"]
        for name in ("frame", "v") if flaw["code"] == "frame_other" else ():
            flaw[name] += n - FORMAT
    path.write_text(json.dumps(framed, indent=2, ensure_ascii=False) + "\n", "utf-8")

    # The ingest whose members are in one box follows the framed append.
    path = HERE / "boxed.json"
    boxed = json.loads(path.read_text("utf-8"))
    other = set(boxed) - {"about", "after", "line", "hash"}
    if other:
        sys.exit(f"FAIL boxed.json: --stamp does not know the members {sorted(other)}")
    boxed["after"] = {"position": appended[-1]["position"], "hash": appended[-1]["hash"]}
    event = restamp(json.loads(boxed["line"]), n, appended[-1]["hash"])
    boxed["line"], boxed["hash"] = canonical(event).decode("utf-8"), event["hash"]
    path.write_text(json.dumps(boxed, indent=2, ensure_ascii=False) + "\n", "utf-8")

    # The append of two deliveries sealed apart follows the boxed ingest.
    path = HERE / "apart.json"
    pair = json.loads(path.read_text("utf-8"))
    other = set(pair) - {"about", "after", "stored", "events"}
    if other:
        sys.exit(f"FAIL apart.json: --stamp does not know the members {sorted(other)}")
    pair["after"] = {"position": event["position"], "hash": event["hash"]}
    pair_events = []
    for entry in pair["events"]:
        e = restamp(json.loads(entry["line"]), n, (pair_events or [event])[-1]["hash"])
        pair_events.append(e)
        entry["line"], entry["hash"] = canonical(e).decode("utf-8"), e["hash"]
    pair["stored"] = [line.decode("utf-8") for line in writer_form(pair_events)]
    path.write_text(json.dumps(pair, indent=2, ensure_ascii=False) + "\n", "utf-8")

    expected = json.loads((HERE / "expected.json").read_text("utf-8"))
    for want in expected["events"]:
        want["hash"] = events[want["position"]]["hash"]
    for seg, now in zip(expected["segments"], sealed, strict=True):
        seg.update(now)
    (HERE / "expected.json").write_text(json.dumps(expected, indent=2, ensure_ascii=False) + "\n", "utf-8")

    stamp_log(HERE / "negative" / "known-at-goes-back", n)
    raw = stamp_blocks(HERE / "blocks", n)
    second = raw.index(b'{"block":', raw.index(b'{"block":') + 1)
    (HERE / "negative" / "torn-between-blocks" / "log" / f"{0:020}.jsonl").write_bytes(raw[:second])
    good, bad = committed(raw)
    (HERE / "committed" / "log").mkdir(parents=True, exist_ok=True)
    (HERE / "committed" / "log" / f"{0:020}.jsonl").write_bytes(good)
    (HERE / "negative" / "commit-line-tampered" / "log").mkdir(parents=True, exist_ok=True)
    (HERE / "negative" / "commit-line-tampered" / "log" / f"{0:020}.jsonl").write_bytes(bad)
    first = events[:sealed[0]["last"] + 1]
    last = restamp(json.loads(canonical(first[-1])), n - 1, first[-1]["prev"])
    path = HERE / "negative" / "another-format" / expected["segments"][0]["file"]
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"".join(canonical(e) + b"\n" for e in first[:-1] + [last]))

    # The first segment in the format after this release's, which it does
    # not read: `negative/newer-format`.
    newer, prev = [], ZEROS
    for event in first:
        newer.append(restamp(json.loads(canonical(event)), n + 1, prev))
        prev = newer[-1]["hash"]
    path = HERE / "negative" / "newer-format" / expected["segments"][0]["file"]
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"".join(canonical(e) + b"\n" for e in newer))

    stamp_carried_up(old, n)

    source = Path(__file__).read_text("utf-8")
    Path(__file__).write_text(re.sub(r"(?m)^FORMAT = [0-9]+$", f"FORMAT = {n}", source, count=1), "utf-8")
    print(f"ok   stamped in format {n} through position {len(events) - 1}, hash {events[-1]['hash']}")


def main():
    if sys.argv[1:2] == ["--stamp"]:
        if len(sys.argv) != 3 or not sys.argv[2].isdecimal():
            sys.exit("usage: python3 verify.py --stamp N, where N is the format version to write the vectors in")
        stamp(int(sys.argv[2]))
    elif len(sys.argv) > 1:
        return verify_dir(Path(sys.argv[1]))
    expected = json.loads((HERE / "expected.json").read_text("utf-8"))
    prev = ZEROS
    events = []
    key_fields = {}
    for seg in expected["segments"]:
        raw = (HERE / seg["file"]).read_bytes()
        check(sha(raw) == seg["digest"], f"{seg['file']}: digest {seg['digest'][:12]}…")
        lines = raw.split(b"\n")
        check(lines[-1] == b"", f"{seg['file']}: every event ends with one line feed")
        for line in lines[:-1]:
            event = json.loads(line.decode("utf-8"))
            at = f"position {event['position']}"
            check(canon(event, lambda why: check(False, f"{at}: {why}")) == line, f"{at}: the stored line is canonical")
            events.append(event)
        check(
            [e["position"] for e in events[-(len(lines) - 1):]] == list(range(seg["first"], seg["last"] + 1)),
            f"{seg['file']}: positions {seg['first']}..{seg['last']}",
        )

    for event, want in zip(events, expected["events"], strict=True):
        pos = event["position"]
        body = {k: v for k, v in event.items() if k != "hash"}
        check(event["v"] == FORMAT, f"position {pos}: format {FORMAT}")
        check(event["prev"] == prev, f"position {pos}: prev names the previous hash")
        check(sha(canonical(body)) == event["hash"] == want["hash"], f"position {pos}: hash {want['hash'][:12]}…")
        if want["id_from"] == "ingest":
            b = event["body"]
            version_before = str(b["version"] - 1).encode()
            got = content_id(b"lakelands:ingest:v1", event["source"].encode(), b["type"].encode(),
                             b["key"].encode(), version_before, canonical(b["patch"]))
            check(got == event["id"] == want["id"], f"position {pos}: ingest id {got}")
        elif want["id_from"] == "authored":
            got = content_id(b"lakelands:authored:v1", event["writer"].encode(), event["idempotency_key"].encode())
            check(got == event["id"] == want["id"], f"position {pos}: authored id {got}")
        else:
            check(event["id"] == want["id"], f"position {pos}: the fixed id {want['id']}")
        b = event["body"]
        if b["kind"] == "lake_created":
            check(b["format"] == FORMAT, f"position {pos}: `lake_created` says format {FORMAT}")
        if b["kind"] == "declared" and b["declaration"]["declare"] == "type":
            key_fields[b["declaration"]["name"]] = b["declaration"].get("key", [])
        if b["kind"] in ("record_upserted", "record_ingested"):
            fields = key_fields[b["type"]]
            if fields and all(f in b["patch"] for f in fields):
                key = ":".join(key_component(b["patch"][f]) for f in fields)
                check(key == b["key"], f"position {pos}: key {key} from its key fields")
        if event["body"]["kind"] == "checkpoint":
            b = event["body"]
            check(b["hash"] == event["prev"], f"position {pos}: the checkpoint repeats the sealed segment's last hash")
            listed = [{"first": s["first"], "last": s["last"], "digest": s["digest"]} for s in expected["segments"][:-1]]
            check(b["segments"] == listed, f"position {pos}: the checkpoint lists every sealed segment")
        prev = event["hash"]

    view = json.loads((HERE / "schema-hash.json").read_text("utf-8"))
    shape = canonical(view["shape"])
    check(shape.decode("utf-8") == view["shape_canonical"], "schema-hash.json: the shape object's canonical bytes")
    check(sha(shape) == view["schema_hash"], f"schema-hash.json: schema hash {view['schema_hash'][:12]}…")
    # A shape's key is the key the type's records carry: of a view its `group_by`, with `key` written or not.
    declared = view["declaration"]
    for form in (declared, {k: v for k, v in declared.items() if k != "key"}):
        check(form["view"].get("group_by", []) == view["shape"]["key"],
              "schema-hash.json: the shape's key is the view's `group_by`, its `key` written or left out")
    check(view["key_left_out_schema_hash"] == view["schema_hash"],
          "schema-hash.json: the view hashes alike with its `key` left out")

    # The events after the segments: one loop, and one check for each
    # thing a line is there to show.
    further = json.loads((HERE / "further.json").read_text("utf-8"))
    for entry in further["events"]:
        event = json.loads(entry["line"])
        pos, shows = event["position"], entry["shows"]
        check(pos == len(events), f"position {pos}: it follows position {len(events) - 1}")
        check(canon(event, lambda why: check(False, f"position {pos}: {why}")) == entry["line"].encode("utf-8"),
              f"position {pos}: the line is canonical")
        check(event["v"] == FORMAT, f"position {pos}: format {FORMAT}")
        body = {k: v for k, v in event.items() if k != "hash"}
        check(sha(canonical(body)) == event["hash"] == entry["hash"], f"position {pos}: hash {entry['hash'][:12]}…")
        check(event["prev"] == events[-1]["hash"], f"position {pos}: prev names the previous hash")
        check(shows in SHOWS, f"position {pos}: `{shows}` is a thing this verifier checks")
        check(SHOWS[shows](event), f"position {pos}: {SHOWS[shows].__doc__}")
        events.append(event)
    shown = [entry["shows"] for entry in further["events"]]
    check(sorted(shown) == sorted(SHOWS), "further.json: every thing this verifier checks is shown once")
    # A recorded embedding follows the last of them: from format 31 its
    # `output` is the base64 of the vector's little-endian `f32`s.
    entry = json.loads((HERE / "vector.json").read_text("utf-8"))
    event = json.loads(entry["line"])
    check(canon(event, lambda why: check(False, f"vector.json: {why}")) == entry["line"].encode("utf-8"),
          "vector.json: the line is canonical")
    body = {k: v for k, v in event.items() if k != "hash"}
    check(sha(canonical(body)) == event["hash"] == entry["hash"], f"vector.json: hash {entry['hash'][:12]}…")
    check(event["v"] == FORMAT and event["position"] == len(events) and event["prev"] == events[-1]["hash"],
          "vector.json: it follows the last line of further.json")
    check(vector_base64(event["body"]["output"]), "vector.json: the `output` is a vector's base64")
    # A misplaced line is in the one format and its hash is right, so a
    # reader refuses it for where a member sits and for nothing else.
    for entry in further["misplaced"]:
        event = json.loads(entry["line"])
        pos, shows = event["position"], entry["shows"]
        check(canon(event, lambda why: check(False, f"misplaced at {pos}: {why}")) == entry["line"].encode("utf-8"),
              f"misplaced at {pos}: the line is canonical")
        body = {k: v for k, v in event.items() if k != "hash"}
        check(sha(canonical(body)) == event["hash"], f"misplaced at {pos}: the hash is its own")
        check(event["v"] == FORMAT and event["prev"] == events[pos - 1]["hash"],
              f"misplaced at {pos}: in format {FORMAT}, after position {pos - 1}")
        check(shows in MISPLACED, f"misplaced at {pos}: `{shows}` is a thing this verifier checks")
        check(MISPLACED[shows](event), f"misplaced at {pos}: {MISPLACED[shows].__doc__}")
    check(sorted(entry["shows"] for entry in further["misplaced"]) == sorted(MISPLACED),
          "further.json: every misplaced member this verifier checks is shown once")

    # One append in a frame's form (§1.2), after the last event of
    # `further.json`: a frame's lines for its events, which restore to
    # them byte for byte, and the breaks a reader refuses.
    framed = json.loads((HERE / "framed.json").read_text("utf-8"))
    after = framed["after"]
    check(after == {"position": events[-1]["position"], "hash": events[-1]["hash"]},
          f"framed.json: it follows position {events[-1]['position']}")
    appended, before = [], events[-1]
    for entry in framed["events"]:
        event = json.loads(entry["line"])
        pos = event["position"]
        check(canon(event, lambda why: check(False, f"framed.json at {pos}: {why}")) == entry["line"].encode("utf-8"),
              f"framed.json at {pos}: the event is canonical")
        check(event["v"] == FORMAT, f"framed.json at {pos}: format {FORMAT}")
        check(pos == before["position"] + 1 and event["prev"] == before["hash"],
              f"framed.json at {pos}: it follows position {before['position']}")
        body = {k: v for k, v in event.items() if k != "hash"}
        check(sha(canonical(body)) == event["hash"] == entry["hash"], f"framed.json at {pos}: hash {entry['hash'][:12]}…")
        check(ingest_id(event) == event["id"], f"framed.json at {pos}: ingest id {event['id']}")
        appended.append(event)
        before = event
    stored = [line.encode("utf-8") for line in framed["stored"]]
    check(writer_form(appended) == stored,
          "framed.json: the stored lines are a frame's: one holding what every event shares, and lines without `position` or `prev`")
    check(refusal(stored, after) is None, "framed.json: the stored lines read after the event before them")
    got = list(restored(stored, lambda ok, why: ok or check(False, f"framed.json: {why}"), (after["position"], after["hash"])))
    check([canonical(e) for e in got] == [e["line"].encode("utf-8") for e in framed["events"]],
          "framed.json: the stored lines restore to the events, byte for byte")
    for entry in framed["breaks"]:
        shows, want = entry["shows"], entry["refused"]
        check(shows in BREAKS and want["flaw"]["code"] == shows, f"framed.json: `{shows}` is a break this verifier checks")
        said = refusal([line.encode("utf-8") for line in entry["stored"]], entry["after"])
        check(said is not None and said[0] == want["at"] and BREAKS[shows] in said[1],
              f"framed.json: the break `{shows}` is refused at line {want['at']}: {said and said[1]}")
    check(sorted(entry["shows"] for entry in framed["breaks"]) == sorted(BREAKS),
          "framed.json: every break this verifier checks is shown once")

    # An ingest whose sealed members are in one box (§1.4), after the
    # framed append: its hash, its place in the chain, its id under `v2`
    # and the box's form, which a verifier without the key tells.
    boxed = json.loads((HERE / "boxed.json").read_text("utf-8"))
    event, after = json.loads(boxed["line"]), boxed["after"]
    check(after == {"position": before["position"], "hash": before["hash"]}
          and event["position"] == before["position"] + 1 and event["prev"] == before["hash"],
          f"boxed.json: it follows position {before['position']}")
    check(canon(event, lambda why: check(False, f"boxed.json: {why}")) == boxed["line"].encode("utf-8")
          and event["v"] == FORMAT, f"boxed.json: the event is canonical, in format {FORMAT}")
    body = {k: v for k, v in event.items() if k != "hash"}
    check(sha(canonical(body)) == event["hash"] == boxed["hash"], f"boxed.json: hash {boxed['hash'][:12]}…")
    check(event["body"]["kind"] == "record_ingested" and box_form(event),
          "boxed.json: its box holds the members `sealed` names, none of them in the patch")
    check(ingest_id(event) == event["id"], f"boxed.json: ingest id {event['id']}, under `lakelands:ingest:v2`")

    # One append of two ingests of a source, each in a delivery of its own
    # and sealed apart, after the boxed ingest: the stored form holds
    # what the two share in its frame and leaves each its `delivery` and
    # its `sealed.apart` and box; the lines restore to the events.
    pair = json.loads((HERE / "apart.json").read_text("utf-8"))
    after = pair["after"]
    check(after == {"position": event["position"], "hash": event["hash"]}, f"apart.json: it follows position {event['position']}")
    pair_events = []
    for entry in pair["events"]:
        e = json.loads(entry["line"])
        pos, last = e["position"], (pair_events or [event])[-1]
        check(canon(e, lambda why: check(False, f"apart.json at {pos}: {why}")) == entry["line"].encode("utf-8")
              and e["v"] == FORMAT, f"apart.json at {pos}: the event is canonical, in format {FORMAT}")
        check(pos == last["position"] + 1 and e["prev"] == last["hash"], f"apart.json at {pos}: it follows position {last['position']}")
        check(sha(canonical({k: v for k, v in e.items() if k != "hash"})) == e["hash"] == entry["hash"],
              f"apart.json at {pos}: hash {entry['hash'][:12]}…")
        check(e["body"]["kind"] == "record_ingested" and box_form(e) and len(e["sealed"]["apart"]) == 1
              and e["sealed"]["key"] == "1" and ingest_id(e) == e["id"],
              f"apart.json at {pos}: sealed apart in one box, its ingest id under `lakelands:ingest:v2`")
        pair_events.append(e)
    one, two = pair_events
    check(one["source"] == two["source"] and one["delivery"] != two["delivery"]
          and one["sealed"]["apart"] != two["sealed"]["apart"] and one["sealed"]["key"] == two["sealed"]["key"],
          "apart.json: one source, a delivery each, one version of its key and a key apart each")
    stored = [line.encode("utf-8") for line in pair["stored"]]
    check(stored == writer_form(pair_events),
          "apart.json: the stored lines are a frame's: one holding what both share, each line its own `delivery` and `sealed.apart`")
    check(all("delivery" in json.loads(line) and "apart" in json.loads(line)["sealed"] for line in stored[1:])
          and "delivery" not in json.loads(stored[0])["frame"] and "apart" not in json.loads(stored[0])["frame"].get("sealed", {}),
          "apart.json: neither the delivery nor the key apart is in the frame")
    check(refusal(stored, after) is None, "apart.json: the stored lines read after the event before them")
    got = list(restored(stored, lambda ok, why: ok or check(False, f"apart.json: {why}"), (after["position"], after["hash"])))
    check([canonical(e) for e in got] == [e["line"].encode("utf-8") for e in pair["events"]],
          "apart.json: the stored lines restore to the events, byte for byte")

    # A lake whose append of more than a block holds is written in blocks
    # (§1.5): the lines of the append that makes the lake, a line for each
    # append of one, and the delivery's blocks,
    # each inflating to the writer's lines of its events, which restore to
    # their hashes and ids; and the same file cut between the two blocks,
    # an append short at the second block's first position.
    raw = (HERE / "blocks" / "log" / f"{0:020}.jsonl").read_bytes()
    need = lambda ok, why: ok or check(False, f"blocks: {why}")  # noqa: E731
    events = list(segment_events(raw, need))
    check([e["position"] for e in events] == list(range(len(events))) and events[0]["prev"] == ZEROS,
          f"blocks: positions 0..{len(events) - 1} restored, chained from 64 zeros")
    check(all(sha(canonical({k: x for k, x in e.items() if k != "hash"})) == e["hash"] for e in events),
          "blocks: every restored event hashes to its `hash`")
    heads, lines = [], []
    for unit, z in units(raw, need):
        if z is None:
            lines.append(json.loads(unit))
            continue
        b = unit["block"]
        heads.append(b)
        inner = events[b["first"]:b["first"] + b["events"]]
        _, inflated = block_events(unit, z, need, (b["first"] - 1, b["prev"]))
        check(inflated == block_form(inner),
              f"blocks at {b['first']}: its lines are the writer's, leaving out `hash`, `v` and each `id` its members decide")
        check(all(decided_id(e) == e["id"] for e in inner) and not any(b'"id":' in line for line in inflated[1:]),
              f"blocks at {b['first']}: every ingest's id is left out and restored from its members")
    check(len(heads) == 2 and heads[0]["events"] == 1000 and heads[0]["end"] == heads[1]["end"]
          == heads[1]["first"] + heads[1]["events"] - 1,
          "blocks: one append in two blocks, the first holding 1000 events, both naming the append's end")
    made = next((i for i, line in enumerate(lines) if "position" not in line), len(lines))
    check(len(lines) == len(events) - sum(b["events"] for b in heads)
          and all("hash" in line and line["v"] == FORMAT for line in lines)
          and [line.get("position") for line in lines if "position" in line or "prev" in line] == list(range(made))
          and all("prev" in line for line in lines[:made]) and made > 1,
          "blocks: every line holds its `hash`; the append that makes the lake is whole lines, the only ones holding `position` and `prev`")
    torn = (HERE / "negative" / "torn-between-blocks" / "log" / f"{0:020}.jsonl").read_bytes()
    check(torn == raw[:raw.index(b'{"block":', raw.index(b'{"block":') + 1)],
          "torn-between-blocks: the blocks lake cut at its second block's first byte")
    said = []

    def refuse(ok, why):
        if not ok:
            raise Refused(why)

    try:
        for e in segment_events(torn, refuse):
            said.append(e["position"])
    except Refused as e:
        said.append(str(e))
    check(said[-2] == heads[1]["first"] - 1
          and said[-1] == f"an append's blocks end before its last position {heads[1]['end']}",
          f"torn-between-blocks: refused after position {heads[1]['first'] - 1}, its append short of {heads[1]['end']}")

    # The blocks lake as a file-based engine of format 30 writes it, a
    # commit line closing each append (§4.2), which restores the same
    # events; and the same file with one commit line naming a hash its
    # event does not hash to, refused at that event's position.
    good, bad = committed(raw)
    check((HERE / "committed" / "log" / f"{0:020}.jsonl").read_bytes() == good and good.count(b"\n" + COMMIT) == len(GROUPS),
          f"committed: the blocks lake with a commit line closing each of its {len(GROUPS)} appends")
    check([canonical(e) for e in segment_events(good, need)] == [canonical(e) for e in events],
          "committed: its commit lines hold no event; it restores the blocks lake's events")
    commit_lines(good, events, 0, lambda ok, why, at: ok or check(False, f"committed at {at}: {why}"))
    check(True, "committed: every commit line holds its group's index lines")
    tampered = (HERE / "negative" / "commit-line-tampered" / "log" / f"{0:020}.jsonl").read_bytes()
    said = []

    def refused_at(ok, why, at):
        if not ok:
            said.append((at, why))
            raise Refused(why)

    try:
        commit_lines(tampered, events, 0, refused_at)
    except Refused:
        pass
    check(tampered == bad and said and said[0][0] == events[4]["position"] and said[0][1].startswith("the commit line does not hold"),
          f"commit-line-tampered: refused at position {events[4]['position']}, its commit line naming a hash its event does not hash to")

    for n, want in [(1e21, "1e+21"), (1e-7, "1e-7"), (0.000001, "0.000001"), (333333333.3333333, "333333333.3333333"),
                    (-0.0, "0"), (9007199254740992.0, "9007199254740992"), (5e-324, "5e-324")]:
        check(es_number(n) == want, f"number form {want}")


if __name__ == "__main__":
    main()
