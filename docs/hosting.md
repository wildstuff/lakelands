# Hosting Lakelands in a platform

This page is for a platform that embeds Lakelands as its store: it
supplies identities, runs agents and workers, talks to the outside world,
and wants the lakes underneath to be Lakelands. It describes the same
seams that `lakelands-api` declares and `docs/seams.md` specifies, seen
from the host's side. If this page and the contract ever disagree, the
contract is right and this page is wrong.

## What a host implements

Lakelands has ten seams. A host implements the ones it needs and
passes them in `Seams`; every one but the engine has a default, and for
the engine a host passes Lakelands' own openers. A host that passes
those and nothing else has a working store. Two seams point the other
way: the doors hold the `PrincipalResolver`, and the store provides the
`ChangeFeed` for the host to read.

- **Engine** (`LakeEngine`, `ProjectionStore`, `ProjectionView`, with
  `VectorIndex` beside it as the engine's index trait). Usually nothing
  to implement: SQLite and in-memory engines ship with `0.1.0`, and
  PostgreSQL with `0.2.0`, a lake per schema of a database the host
  runs (`docs/decisions/038-a-lake-in-postgresql.md`). A new engine is
  accepted when it
  passes the conformance suite.

  A PostgreSQL lake's location file (`lakes/<id>.json` in a root;
  `lakelands lake new <id> --engine postgres --url <URL>` writes it,
  with `--schema`, `--no-tls` and `--ca-file` for the members below, and
  holds the URL, a password in it too, as plain text, so keep `lakes/`
  to the operator; the first open tells whether the URL connects):

  ```json
  {
    "lake": "finance",
    "engine": {
      "engine": "postgres",
      "url": "postgres://lakelands:secret@db.example:5432/lakes",
      "schema": "lakelands_finance",
      "tls": { "mode": "require", "ca_file": "/etc/ssl/certs/ca-certificates.crt" },
      "tuning": { "connect_timeout_secs": 10, "statement_timeout_secs": 0 }
    }
  }
  ```

  `schema`, `tls` and `tuning` may be left out: the schema is then
  `lakelands_<lake>` and TLS is `require`. With `require` and no
  `ca_file`, the engine looks for the system's certificate bundle at the
  well-known Unix paths; on Windows there is none, so opening the lake
  fails as `unavailable` until `ca_file` names one.

  The server must be **PostgreSQL 18 or newer**. The floor is the
  engine's own and a host does not set it: a 16 or a 17 server is refused
  at first contact as `server_too_old`, before anything is created.

  PostgreSQL in a container wants a `shm_size` of at least 256 MB:
  a parallel index build, pgvector's HNSW during a rebuild for one,
  takes shared memory of `maintenance_work_mem`'s size and more from
  `/dev/shm`, which Docker's default 64 MB cannot give, and the
  statement then fails as unavailable ("could not resize shared memory
  segment") (lakelands#1161, lakelands#1179).

  The engine sets `synchronous_commit` itself: `on` for the log's
  appends and seals, so a server or role set to `off` loses no answered
  append, and `off` for the projection's commits, which a crash can lose
  and a writer's open folds again from the log
  (`docs/decisions/061-a-projection-commit-waits-for-no-flush.md`).

  A process serving a SQLite lake shows up to the tuning's `mmap_mb`
  (256 MiB unless set; `0` turns it off) more resident memory once it
  has read that much of the projection: file pages mapped for reads,
  which the operating system reclaims under pressure, not heap. A host
  that watches the process's heap reads `Anonymous` in
  `/proc/<pid>/smaps_rollup`, not its resident size.
- **`PrincipalResolver`.** Maps the host's identities, roles and
  policies onto one `Principal { kind, id, lake, grants }` per call.
  Grants are per field and per principal, and the store enforces them
  on every read and write, so the host never gates reads or writes
  itself. See `docs/decisions/006-grants-not-roles.md`.
- **`FunctionBacking`.** A backing kind is an open token. `expr`, the
  built-in evaluator, is always there. A host binds any other kind in
  `Seams::backings`: its own, or `http` and `exec` from
  `lakelands-backings`. The CLI and the server bind those two from the
  `backings` section of the root's `lakelands.json`, which names the
  hosts `http` may call and the commands `exec` may run. A function of a
  kind the host did not bind is refused as `Unbound`, naming the kind,
  when it is declared. The store calls a backing after the write that
  made a field due, and records each output in the log
  (`output_recorded`). A replay reads it back and never calls again. A
  function declared above `low` risk is called only once its proposed
  call is accepted, and every call names the write that set it off
  (`docs/decisions/064-an-outside-call-runs-by-its-declared-risk.md`). A
  host whose functions carry input names but no kinds declares an input
  with no `type`: a type binds it as a field of any kind, where a typed
  input is bound by its kind alone. See
  `docs/decisions/022-functions-are-declarations.md` and
  `docs/seams.md` §`FunctionBacking`.
- **`EmbedBackend`.** A host may pass vectors in with its writes or
  plug in an embedding client: its own, or the one in
  `lakelands-backings` for any `/v1/embeddings` endpoint, which the CLI
  and the server bind from the `embed` section of the root's
  `lakelands.json`. A bound backend embeds the query text of a hybrid
  search that brings no vector of its own, and of a vector search that
  brings `text`, which is a read and records nothing. Without one, or
  with one that fails, a hybrid search ranks by its text and names its
  vector leg and why in `unranked`; a vector search that brings `text`
  is `Unbound` or `Unavailable`. A vector field declared
  with `embed` is the embedding of text fields of its record: the store
  embeds the text after the write, records each vector in the log
  (`output_recorded`) and reads it back on replay, one call per text and
  model. Such a field is declared whether or not a backend of its
  model and dimensions is bound; until one is, its vectors wait. A
  backend that comes up after the open is bound then with
  `LakeStore::bind_embed`. Change the model or the fields it is made from by
  declaring the type again. Every live record is then embedded again, and
  a declaration also retries recorded failures. See `docs/seams.md`
  §`EmbedBackend`.
- **`Reranker`.** A host may plug in a scorer of (query, text) pairs, a
  cross-encoder, as the second stage of a search. A search or a pattern's
  start that takes `rerank: { top, text? }` has the first `top` hits of
  its ranking scored by the bound reranker and answers them in that
  order, ending at the window; the cursor carries the order, so a page
  after the first asks nothing, neither the reranker nor the embedding
  backend. The reranker is handed the key and the
  text its reader reads of the searchable fields and, in a vector or
  hybrid search, of the fields the ranked vectors are embedded from, and
  nothing it may not; a search that would leave it no field, ranked or not, is
  refused as `invalid`. Its call is a
  read and records nothing. Without one such a search is refused as
  `Unbound`, and a reranker that fails makes it `Unavailable`; neither
  falls back to the first stage. `limits.max_rerank_top` (100) bounds
  `top`. Bind it at open in `Seams::rerank` or later with
  `LakeStore::bind_rerank`. A stock `lakelands serve --mcp` binds none, so
  there `rerank` is refused as `unbound` until a host binds one. See
  `docs/seams.md` §`Reranker`.
- **`VerbExecutor`.** A verb declared `low` runs at once; any other
  lands as `WriteProposed`, and the store records `accept` and `reject`
  as events. A verb that writes authored fields runs in the store; a
  verb that reaches outside the lake runs through the executor the host
  bound for it, with the lake and the position that made it due as the
  dedup key. The executor gets the record unmasked, as it stood at that
  position, where the call was judged; a host that wants it
  to see only what the caller may see applies the caller's grants there. The executor's answer is recorded in the log; an error is
  recorded as the wire carries it (`{"error": "refused", "reason": {…},
  "message": "…"}` for a refusal, the same for every other kind, where
  it was `{"error": "<sentence>"}` before, and is still where the wire
  form holds an integer beyond ±(2^53 − 1) or cannot be written), the write that made the verb
  due stands, and the caller gets the recorded answer either way. To
  decline a call by the host's policy, answer `Error::declined(verb)`,
  never `not_granted` nor `unavailable`: the record then says `declined`,
  the call did not run, and a retry under the same idempotency key answers the same. To say why, answer
  `Error::declined_because(verb, reason)`: the reason, a `Detail` of the
  host's own words (never a record's values), is recorded in the answer. Without a bound
  executor such a verb is refused as `Unbound`, not faked. See
  `docs/decisions/013-verbs-run-by-declared-risk.md`.
- **`ChangeFeed`.** The host reads the store's feed: the log, filtered
  by kind and type, from a position; each poll answers at once with the
  position to poll from next. A poll examines at most `FEED_EXAMINED`
  (4 096) events, so it may answer none short of the head: the host is
  caught up when `next` is past `head`, not when a batch is empty. A
  caught-up host calls `wait(next - 1, within)`, which ends at the
  lake's next append, instead of sleeping and polling (lakelands#1061).
  A consumer that does not read everything is not told every change:
  one that sets or clears a field its grant holds back (`none`, `masked`,
  or named by a `hide_where`, whatever its condition says of the record
  now, since it may have said otherwise when the value was written) is
  withheld whole, with the readable fields it wrote beside it. So are a
  type declared or migrated with an `initial` for such a field, a
  restriction's reason without `restricted`, and changes written under a
  name since renamed; `next` moves past them. The events it is told have
  `prev` and `hash` zero, so a consumer that verifies the hash chain is
  one that reads everything. A consumer from which changes are withheld
  reads the record again through `get` for its present readable fields,
  on a timer of its own where it must not miss one, or is granted the
  field.
  It acknowledges on its own side. The host keeps the
  position it has read up to; the store keeps no consumer state. A relay onto a message bus is the
  host's code, never Lakelands'; the dedup key of a change is
  `{lake}:{position}`. For webhooks, `lakelands serve --mcp` has a consumer of
  its own: the `deliver` section of the root's `lakelands.json` names
  endpoints, and the process that writes a lake posts its fired triggers
  and object-set changes to them, in order, signed and retried, keeping
  its position and journal under `deliveries/` in the root (`docs/seams.md`
  §`ChangeFeed`). The `mirror` section names connections that copy types
  of one lake of the root into another; the process that writes the
  target lake follows the source's feed and ingests what its principal
  may read, one source per type, each field carrying the source lake and
  position it reflects (`upstream`). It keeps each connection's
  position in the target's `sys.mirror` records, which its principal
  needs the write grant on; `find sys.mirror` shows where every
  connection stands and why a type stopped (`docs/seams.md`, the
  mirror). The store's own consumers wait for the next append once
  caught up, so a change reaches them at once, and each setting bounds
  only that wait (lakelands#1061):
  - the `mirror` section's `poll_millis` (1 000 ms), for its source's
    next append;
  - the `deliver` section's `poll_millis` (1 000 ms), for the lake's;
  - the `server` section's `feed_poll_millis` (250 ms), for a feed
    stream's or an MCP session's, beside its `feed_floor_millis` (10 ms):
    the most often the log is read for such consumers, counted from the
    end of the last read an append woke. The streams and sessions that
    follow one lake with the same kinds and types share one read of the
    log, and each applies its own keys and its own principal's view to
    it (lakelands#1113), so a thousand of them cost the writer what one
    does: 300 upserts took 1.5–1.7 s on SQLite and 1.6–2.0 s on
    PostgreSQL beside 1 000 streams, as beside none, where a read per
    stream had taken 8 s and 51 s at a floor of 250 ms. A stream whose
    client falls behind reads on alone from its own position until it
    is caught up again; it never holds the others.

  An in-process host that calls `wait` paces its own reads the same way.
  An agent on MCP is told of changes without polling:
  every session receives `notifications/tools/list_changed` when the
  lake's declarations change. Until the session lists its tools again,
  each stream it opens begins with that notification, so one taken by a
  stream that closed before its client read it is not lost
  (lakelands#744). After the `subscribe` tool, it also
  receives `notifications/lakelands/changed` for each change of a record
  its principal may read. Without a list of types, the types are the ones
  it may read when each change happens, so a type declared later is
  included; a list given to `subscribe` is fixed. `keys` narrows it to
  those records, of the types given or of any type, and is fixed the
  same way; subscribing again with other keys tells at most one change
  of the old ones that was already on its way. A notification names
  the position, kind, type, key and the changed fields it is shown, never
  a value, and as `append` the last position of the append that wrote
  it that the session is told, so a session gathers what one append
  changed whatever its `known_at` and its delivery read, and holds it
  whole once the change at that position arrives (083). An append's
  changes are sent once the pump has read past its end. A trigger's firing or an object set's change is told only to
  a principal who reads every field of the type in full, since its
  condition may read any of them. That rule sends less than one that
  asks only for the fields the condition reads, never more; a
  condition-exact rule may follow. On stdio these come on the same
  stream. On streamable HTTP they come on the session's event stream, a
  `GET` under its own key, which resumes after `Last-Event-ID`. A stdio
  session answers one request after another: requests sent while one is
  served wait their turn, so a client that needs requests served side by
  side takes the HTTP door. On a heavily loaded machine a stdio request
  can therefore wait far longer than its own work: behind the requests
  queued before it, each behind the writes of the other doors to the
  same lake (the load run saw more than 60 s at a load of 40 on 12
  cores, and under 11 s at a load under 10). A client that does not
  read makes its session lag; nothing is dropped. Delivery is at least once: when a
  session subscribes again, at most one change already on its way may be
  told twice, and each carries its position to deduplicate by. This is a
  limit, not a promise of exactly once: the change in flight when the
  subscription is replaced was read under the old one, and is not
  withdrawn. See `docs/decisions/004-the-change-feed-is-the-log.md`.
- **`SystemVocabulary`.** The host registers its own `sys.*` types and
  says which lakes may hold them; each time a writer opens a lake, the
  store declares the allowed types it does not hold yet, and its own
  `sys.*` types and the host's again where the lake holds an older form
  of them, one without fields they have since gained (below, what a
  host may change between its releases).
  Lakelands reserves only the types its own fold reads; today those are
  `sys.setting` and `sys.aging_rule`, and the other two are reserved
  ahead of their readers. See `docs/decisions/003-reservation-by-namespace.md`.
  An expression reads `setting('<key>')`, or `setting('<key>', at)` for
  the value in force on `at`'s UTC day where the key holds values from
  dates (`docs/decisions/090-a-setting-value-may-hold-from-a-date.md`),
  whatever its reader's grant on
  `sys.setting`, save a lake setting for a type or a source: a condition
  evaluated at a read reads that as its reader is told it, and one
  judged once for every reader tells what it decides only to a reader
  told it (`docs/decisions/063-every-setting-is-in-one-list.md`). So a
  value that must be kept from a reader is not put into a setting of
  the host's own.
  The settings the store itself reads, with those of a lake's location
  and of the root's `lakelands.json`, are listed in `docs/settings.md`
  with what each changes, its default and where it is kept, and the
  bindings apart; `lakelands settings` shows
  their values for a lake. A key under the prefix of one of the store's
  own settings that names none of them is refused, naming the prefix
  (`docs/decisions/063-every-setting-is-in-one-list.md`). A host
  declares its own settings in the lake (`{"declare": "setting", ...}`,
  or a bundle's `settings/` lane): each write of one is judged by its
  declared kind, and the store stamps its `group`, which a grant's
  `only` on `sys.setting` names to say who writes it.
  The aging rules run when the host calls `LakeStore::age(today)`, once
  a day, with the date (`docs/decisions/036-aging-runs-by-date-once.md`);
  `lakelands age --today <YYYY-MM-DD>` is the same call from the CLI, and
  `lakelands serve --mcp` makes it daily when the root's `lakelands.json` has an
  `aging` section: the day of the lake's calendar, read in the zone its
  `zone` setting names (101), once at start and at each rollover
  (`docs/seams.md` §aging). A rule moves the records whose field holds
  its `from` to its `to`, and both are values, written as they are:
  a `to` of `concat('over', 'due')` is that text, never evaluated. A
  record whose field is null holds no `from`, so no rule moves it and the
  report does not count it. A host that wants such records aged gives the
  field a value: a declared `initial` at the write, or a verb that sets
  it. A move a constraint or the lake's `max_set_changes` refuses is
  counted in `refused`, apart from `failed_guards`, and a rule's run
  lists the first 16 with the record's key and the refusal: the list is
  the host's, restricted records included, never relayed to a principal.
  A source that should be taken back is purged with
  `LakeStore::purge_source(source, None, None)`
  (`lakelands purge --source <id>`):
  every record it brought in is retired in one append, and a record
  another hand made or also wrote refuses the purge
  (`docs/decisions/039-a-source-is-retracted-as-one.md`). The report
  names, per relation, the live records outside the purge that still
  refer to a record it took. A host that must know that before it acts
  asks first: `LakeStore::purge_preflight(source, None)`
  (`lakelands purge --source <id> --preflight`) appends nothing and
  answers the same report under an id, and `purge_source(source, None,
  Some(id))` (`--report <id>`) purges only if nothing but a
  `lease_taken` or a `checkpoint` was appended since, as each command's
  process appends one. Both take one type in place of `None` (`--type
  <type>`): the purge is then of what the source brought into that type
  and the links of its relations, a co-owned record elsewhere does not
  hold it, the report names the source's records in other types that
  still refer into what went, and the id is of that purge alone. A
  view, and a type that keeps no per-field provenance, are refused
  there.
  A purge retires and does not erase: `as_of` still reads what the
  source wrote. **Example rows** a host writes into a type the operator
  modelled, so that one act removes them again, come from a source the
  fields admit (`admits: [<source id>]` on each authored field, declared
  by a holder of `schema`;
  `docs/decisions/069-an-authored-field-may-admit-a-named-source.md`):
  every other source is still refused there, and the admitted one never
  writes over an author's value, nor over the `initial` of a record an
  author made; it writes an `initial` only on a record it made. A row
  nobody edited goes with `purge_source`. A row an author edited in part
  refuses the purge whole, so `remove_values` is the act for rows people
  may have touched: it takes the source's values, keeps the author's,
  and never retires a record an author made, as neither the purge nor
  forgetting does. Declaring the fields again
  without the source closes them; the rows written before stay its own.
  **Forgetting a source** erases it
  (`docs/decisions/058-a-source-may-be-forgotten.md`). A source's values
  of a field declared `erasable` enter the log sealed under a key of its
  own, which the host's key store keeps outside the lake; the CLI and
  `serve` bind `lakelands-backings`' file keyring where the root's
  `lakelands.json` names one, `"keys": {"keyring": "<directory>"}`,
  relative to the root, and refuse a keyring inside a lake's directory.
  Without one a value that would be sealed is refused. The file keyring
  keeps a lake's keys in one SQLite file, `<lake>.keys.db`, readable by
  its owner alone. Each key's row says when the key was made, in UTC, for
  the operator reading the file; a key moved from the JSON keyring says
  nothing, its time being unknown. The file's `user_version` is its
  format version: a keyring of a newer version, written by a later
  release, is refused in words and left unread. Nothing a selection reads
  is kept there: no delivery id, no time a record was seen, no position,
  no value of a record. A window of keys made apart is one transaction and one
  sync, and processes sharing the directory are serialised by SQLite's
  own lock. A destroyed key is overwritten in the file (`secure_delete`)
  and the rollback journal is deleted at each commit, so neither holds
  it afterwards; but the journal, while a destroy runs, holds the pages it
  changes, and a deleted file's blocks are freed, not overwritten. On an
  SSD, a copy-on-write file system (btrfs, ZFS, APFS) or under a
  snapshot, a block once written may outlive both: keep the keyring
  directory on a volume whose freed blocks you trust, or encrypted at
  rest, if a destroyed key must be unrecoverable from the disk itself.
  - **The act:** `LakeStore::forget_source(source, None)`
    (`lakelands forget --source <id> --report <id>`) appends `source_forgotten`,
    retires what the source made and alone brought, has the key store destroy its
    keys, restates the projection and reclaims the storage, all under the
    writer's lock. Its preflight, `forget_preflight` (`--preflight`),
    says what it erases and retires, what is computed again, and how
    long it expects to hold the lock (the log's events at the engine's
    measured rate: about 2 500 a second on PostgreSQL, 17 000 on
    SQLite). The CLI acts only with `--report <id>`, the preflight's,
    and only if nothing but a `lease_taken` or a `checkpoint` was
    appended since; without it, it answers the preflight.
    Choose a moment when waiting writes can wait.
  - **The way it takes** (lakelands#1120): the preflight and the act's
    report each carry `way`. With `scoped: true` the act refolds only
    the records the source wrote, a page of 256 in each transaction,
    and its time grows with what the source wrote and the types its
    records read, not with the lake; `records` and `events` say how
    much it folds, a record a migration of such a type walks counted as
    an event in each page. With `scoped: false`
    it rebuilds the whole projection, and `why` says, a sentence a
    reason, what made it: a kept view, a set, a vector field, a relation
    of link records or another type's computed field reading the
    source's records, a migration that re-keyed or renamed them, an act
    of removal in the log, an event of the source's that is not about
    one record, or the host's own `limits.forget_rebuild`. `scoped_ms`
    and `rebuild_ms` are each way's estimate, `reclaim_untimed` is true where the lake has timed no reclaim yet and the estimate leaves it out, and `expected_ms` is the
    chosen one's; the refold is taken where it is expected to be no
    slower. Both ways leave the projection alike, which the conformance
    suite holds read for read, so `limits.forget_rebuild` is for a host
    that wants the reference way, not a fix. The act chooses again over
    the log it appended to, so its `way` may differ from the
    preflight's if the lake moved.
  - **Several sources at once:** `LakeStore::forget_sources(sources,
    report_id)`, with its preflight `forget_sources_preflight`, forgets a
    set in one act, one restatement under one hold of the writer instead
    of one for each, with one report id over the set. Use it when a
    request reaches several sources, so that the reports do not go stale
    one after another.
  - **What it cannot reach** refuses it: a value the log holds in
    plaintext, written before its field was erasable or by a release
    before 0.15.0. Such a lake is exported, the source left out, and
    imported as a new lake.
  - **After a crash** between the act's steps, open a writer: the next
    writer's open, or the act repeated, finishes what is owed. A scoped
    refold stopped between pages is planned again and refolded whole. A
    handle that only reads answers what the projection held until then.
  - **A reclaim that fails** is owed, never a lock-out: the values are
    erased already, so the act answers its report with the cause in
    `reclaim_owed` (`LakeStore::reclaim_owed` holds it too, and a
    preflight names it), the writer opens without it, says why on the
    CLI and in `serve`'s log, and tries it again at each open until it
    runs (lakelands#1161). `rebuild()` answers in the same way, and an
    import answers and leaves the cause to the writer's next open;
    `lakelands compact` that runs clears it (lakelands#1179). On SQLite
    a reader holding a snapshot is enough to make it fail. A rebuild
    still owed refuses the writer's open while it fails, since the
    projection is not whole without it.
  - **Keep backups honest:** a key restored from a backup restores what
    it sealed. The key store's backups must follow its destroys, and the
    keyring stays out of the lake's backup set: a backup that carries
    both carries what forgetting destroys. `lakelands backup` never
    writes a key into its directory; `--keys-to <dir>` copies the lake's
    keyring file (`<lake>.keys.db`, a consistent copy taken by SQLite)
    into a directory of its own, and is refused inside the
    backup's, around it or inside a lake's, and in the keyring's own
    directory (the copy would land over the live file under a running
    `serve`'s open connection, whose next write would fail); it copies nothing, and says
    so, where the keyring holds no file for the lake. A disk snapshot, a PostgreSQL
    WAL archive or a copy outside the lake is out of the act's reach. An
    import finishes a forgetting its export holds, so a key store
    restored beside it has that source's keys destroyed again.
  - **A log backup older than a forgetting** does not hold the act.
    Restored beside the key store that destroyed the source's keys, its
    import needs a key that is gone and is refused `key_missing`: it
    fails closed and brings no value back. Restore a backup taken after
    the act instead; running `lakelands backup` again into the same
    directory makes one
    (`docs/decisions/077-a-backup-is-an-export-that-grows.md`).
  - **Backups under key periods:** back the key directory up at least
    once a period. A backup older than the newest version the log used
    leaves the lake refusing a source's writes, `key_missing`, since the
    key store is behind the log. A backup taken before a version was
    destroyed brings it back, so destroy the same prefix again after any
    restore.
  - **Key periods:** `lakelands settings set key_period week` (or
    `key_period.<source>`, `day`, `week` or `month`, in UTC) seals each
    period's values of a source under a version of its key of their
    own, made at the period's first value: one key a period, made by the
    key store. A version is destroyed only with every older one
    (`KeyStore::destroy_version`), and a host's KMS that destroys only
    whole sources leaves that call refused. The act that destroys
    versions is `remove_values` (below), which names them in the log and
    drops them from the open lake's memory. A version destroyed any
    other way, by calling `KeyStore::destroy_version` or by editing the
    file keyring, is a lost key, since no act in the log names it: an
    open lake keeps the keys it holds in memory and goes on sealing with
    them, and at the next open the values and the outputs it sealed fail
    closed, `key_missing`, at a rebuild or a re-plan.
  - **An export** holds sealed values as ciphertext, and no key. It
    imports with the key store bound, or with none where the export
    holds the source's forgetting, whose values then arrive erased; any
    other sealed value refuses an import with no key store, as unbound.
  - **A mirror** reads the source through the doors, which answer
    plaintext. At a `source_forgotten`, each mapped type whose source
    type has an erasable field stops past it, naming the source: its
    copies may hold that source's values under the mirror's own source.
    Copy the type again, or forget `mirror:<lake>:<type>` in the target,
    then restart.
  **Taking part of a source back**
  (`docs/decisions/065-part-of-a-source-may-be-taken-back.md`):
  `LakeStore::remove_values(source, selection, require_shredded,
  report_id)` takes what a
  source wrote before a time (`Selection::WrittenBefore`, the log's
  clock), in one delivery (`Selection::Delivery`, the id `ingest`
  answered) or any of a set of them in one act
  (`Selection::Deliveries`), or of what it says it observed before a time
  (`Selection::SeenBefore`, its `seen_at`), and nothing another hand
  wrote. It appends `values_removed`, retires each record the source
  made left holding nothing of another hand, restates the projection by
  the scoped refold or the rebuild (`way`, as in `ForgetReport`) and
  reclaims, as forgetting does; its preflight, `remove_values_preflight`, says what
  it takes, keeps and retires, what is computed again, the constraints
  and references it leaves broken, the required fields it leaves empty
  (a breach of `required` naming the field), and how long it expects to
  hold the lock. `RemoveReport::said` says it in sentences. The CLI's
  `lakelands values remove --source <id> (--before <instant> |
  --delivery <id>… | --seen-before <instant>) [--require-shredded]`,
  `--delivery` given once or more,
  prints those sentences, and acts only with `--report <id>`, the
  preflight's, as `forget` does. What the host is told:
  - **a redacted value** is read by no door at any position, `as_of`
    included, but it is still in the log, every export and every
    backup: in plaintext for a field that is not erasable, sealed under
    a live key otherwise;
  - **a shredded value** is in them only as ciphertext whose key version
    is gone, so far as the key store's backups follow its destroys, as
    for forgetting;
  - **key periods** are how a retention cut shreds: each period's values
    seal under a version of their own, and a cut destroys the versions
    of the periods wholly before it. One delivery taken back is
    redacted, and shredded only once such a cut covers it, unless its
    ingest asked `IngestOpts::sealed_apart`: its values then seal under
    their version composed with a key of the delivery's own, and taking
    it back destroys that key alone, which needs a key store that makes
    such keys (`KeyStore::create_apart`); the file keyring does;
  - **`require_shredded`** refuses the act, `remove_not_shredded`,
    while a value of an erasable field it takes would be redacted only;
    a key store that destroys a source's key only whole
    (`KeyStore::destroys_versions` false) shreds nothing;
  - **the feed** still delivers each event as the log holds it, a
    redacted value of a field that is not erasable in plaintext, as for
    forgetting: a host that relays the feed relays it;
  - **after a crash** between its steps, open a writer, or repeat the
    act: either finishes it and appends nothing again; a reclaim that
    fails is owed and told as for forgetting;
  - **a mirror** stops at `values_removed` of any source, past it, for
    each mapped type with a field its reader reads that a removal may
    take, erasable or not (a source's field, or one derived from it,
    neither a key nor a reference), since the target holds those copies
    in plaintext; a type of key and reference fields goes on. Copy the
    type again, or run `lakelands values remove` on
    `mirror:<lake>:<type>` in the target, then restart;
  - **an export** carries the act: an import folds it again, so the
    values arrive redacted, and needs no key for a version it destroyed,
    while a value under a version it left needs the key store as
    before;
  - **its cost** follows the selection where the act goes the scoped
    way, and the log where it falls back. Since 0.23.0 a take-back or an
    erase plans a scoped refold: it refolds the records the selection
    touches, a page at a time, each page a turn of the writer. It takes
    the rebuild instead where the preflight's `way` says so: a page that
    refolds more events than `limits.page_events`, a case the planner
    does not handle, or a scoped refold expected to take longer than
    the rebuild. The figures below are of the rebuild, which is what
    the act did before 0.23.0 and still does on that fallback: taking
    back half of a lake of one event a record, in a release build, held
    the writer 9.3 s at 100 000 records and 149 s at 1 000 000 on SQLite,
    and 77 s and 891 s (14.8 min) on PostgreSQL, about 1.4 times a plain
    rebuild after it (644 s); that PostgreSQL database was 3.1 GB. The
    preflight's `expected_ms` under-read the rebuild on both: 59 s at
    1 000 000 on SQLite and 402 s on PostgreSQL, 2.5 and 2.2 times too
    low, read at the engine's constant. The rebuild's estimate is the
    log's events at the rate the last rebuild measured (a `rebuild()`, an
    act's, or an open's that rebuilt the projection), or, where none was
    measured, at the engine's constant rate, measured on a plain type,
    which a lake of derived fields and kept views folds slower than; the
    time of the last reclaim, which a lake that has not reclaimed does
    not count; and the preflight's own walk of the log, which the act
    walks again. The rate and the reclaim's time are kept in the
    projection's `sys:timed` row, put at each reclaim (lakelands#1486),
    so a handle that has run neither reads the lake's measured figures,
    and so does each CLI command after an act; a rebuild forgets the row
    until the reclaim after it, and where the row holds none the constant
    stands. Plan the act's
    window by the measured times all the same.
  **Erasing a record's or a field's values**
  (`docs/decisions/115-a-record-s-or-a-field-s-values-can-be-erased.md`):
  `LakeStore::erase_values(selection, require_shredded, report_id,
  preflight)` takes `Selection::Record` (a type, a key and optionally a
  field: every hand's values, authored and sourced alike) or
  `Selection::Quarantined` (a quarantined row by id), beside forgetting a
  source and taking back its values. It never takes key fields, reference
  fields, `initial` values or those of a `sys.` type: it counts them in
  `kept` and the record stays live. A record's or a field's erase
  redacts, and destroys the key of a delivery sealed apart that it takes
  whole (item 6 of the delivery list below); it appends one
  `values_erased`, and
  `require_shredded` refuses it, `erase_not_shredded`, while a value is
  plaintext. Erasing a quarantined row destroys the apart key of its
  delivery, if it had one. It has no command and no door: a host calls
  it from its own code, and `remove_values` refuses these selections as
  `remove_erases`.
  **A limit of an erasure: a rebuild that is not finished**
  (`docs/decisions/071-a-rebuild-builds-beside-the-projection.md`). A
  rebuild normally folds beside the projection the lake answers from, and
  no read sees it before it is swapped in. In three windows the
  projection may hold a value an act erased (a forgetting, or values
  taken back or erased), and every read that tells records is refused
  `rebuilding`, on every handle and for the whole lake. Health, the raw
  feed, `describe` and `describe_type` still answer. The refused read
  changed nothing: try it again. An ordinary forget refuses no read.
  1. **A whole fold in place, while it runs.** The whole log is folded
     into the projection itself on an engine that keeps no scratch (the
     memory engine), on SQLite where another handle reads the projection,
     which refuses the swap, and by an open that finds no projection, on
     any engine. Where such a fold meets an act it was not told of, a
     second fold follows, told the act: the upgrade's open and an open
     that finds no projection fold this way, while an open to rebuild that
     can read the lists of acts folds once. Every such fold is refused,
     whether or not the log holds an act. **It ends** when the second
     fold does. One that fails partway leaves the second window.
  2. **A fold in place that stops before its end**, the first fold or the
     second, by a crash or by a returned error (a full disk, the key
     store). It commits page by page, so what it committed stays, and a
     reader, a standby that has not taken over and the handle whose fold
     stopped refuse reads of it. A fold beside is
     not concerned: no read sees its scratch. **It ends** when the next to
     take the lease (a writer's open, a standby taking over, the writer
     that lost it, at its next write) has finished the fold and, where it
     met an act untold, folded the whole log again, told the act, which it
     does before it answers as the lease's holder. A handle whose
     `rebuild` failed and that keeps the lease finishes the fold at its
     next write. A `compact` does not end it.
  3. **An upgrade that goes on from a build ahead** (SQLite and
     PostgreSQL). An act among the events written after the build's mark
     is folded with them, and the open swaps without folding the log again.
     **It ends** when the job beside the writer has finished the act
     (`docs/decisions/099-work-beside-the-writer-runs-in-parts.md`).
     **Run `lakelands build-ahead` again after an act**, before the
     upgrade: it leaves no such window, and no read refused.
  The refusal does not cover three cases. Between the emptying of a
  projection and the commit of the fold's first page, a read can miss
  records; it answers none that was erased. A fold an older release left
  half done is not refused, and can answer an erased value until the next
  to take the lease has finished it. And a read already running when a
  whole fold in place begins can answer an erased value
  (lakelands#2441).
  **Quarantining a refused record**
  (`docs/decisions/085-a-refused-record-may-be-quarantined-until-it-is-run-again-dismissed-or-its-key-lands.md`):
  an ingest with `IngestOpts::quarantine_refused` keeps a record
  refused by a rule of the record, its cells as sent and its refusal,
  and goes on; `Committed::quarantined` lists the stream index of each.
  `Catalog::quarantined(who, filter)` lists them by source, type,
  delivery and state, and `dismiss_quarantined(who, id)` closes one,
  both under the `ingest` grant. What the host is told:
  - **name the delivery:** a quarantined record is keyed by its source,
    its first delivery and its index there, so a host that wants a
    redelivery to find its rows names the delivery (`?delivery=`, the
    file or feed item); without one each call is its own. A row sent
    again under the same delivery and refused the same way appends
    nothing, whether open or dismissed;
  - **or name the run and the line:** `IngestOpts::run` and each
    record's `SourceRecord::line` key its quarantined record in place
    of the delivery and the place, so the same row of the same run is
    the same record whoever refused it and in whichever call. Name a
    line wherever a run or a delivery is named: a place counts only
    one call's rows, so rows of two calls without lines meet at it;
  - **quarantine what the host refuses:** `Catalog::quarantine(who,
    source, opts, refused)` (`POST …/quarantined`) keeps a row the host
    refused before any ingest, with a stable cause code and a sentence
    for the operator, as a refused record is kept, so its cells stay
    under the type's protection rather than in the host's own logs. The
    sentence names no cell's value: it is shown to every reader of the
    row, as the type's refusals are. Under a named run or delivery the
    row names its line, or the door refuses it (`host_line_missing`).
    A `HostRefused`'s debug form names the record's type, key, cell
    names, line and cause, never a cell's value or the sentence; where a
    key is itself protected (an IBAN, say), keep that form out of logs
    as you would the key. Of a type with an `erasable` field neither
    the sentence nor the cause is kept, but for a cause the type names
    in `refusal_causes`, with a fixed sentence: name there the codes the
    queue is to be read by, and never a cell's value;
  - **resubmit** by ingesting the mended record under the same source
    with `SourceRecord::resubmits` naming the id's delivery and index:
    the key may be what was mended;
  - **a dismiss erases nothing:** the log keeps what was sent, in every
    export and backup, a cell of an erasable field sealed under the
    source's key and every other cell plaintext; a host that must erase
    a refused row's cells forgets the source or takes the delivery back,
    as for a landed one;
  - **the bound:** `limits.quarantined_max` open quarantined records a
    source, 10 000 by default; past it a refusal ends the stream with
    `quarantine_full` beside it. Closed ones keep a row with no cell,
    unbounded, as retired records do.
  Source ids and record keys stay plaintext in the log, so a lake is
  ready to forget when:
  - **a source id names no person:** an opaque id for a device or a feed,
    the person kept in the host's own mapping;
  - **a type that holds personal data is keyed by a surrogate:** a minted
    id, never an e-mail address or a name, nor a value computed from one.
    A key that is an `erasable` field or is computed from one is refused
    at declaration; a type declared so by an earlier version stays, and
    is cured by declaring a key that reads no such field. A set or a
    trigger on a kept view grouped by such a field is refused alike; one
    an earlier version declared stays and goes on writing the group's key
    to the log, until it is withdrawn or the view is grouped otherwise;
  Rows that one act should remove, such as samples seeded beside a
  lake's own data, are written through `ingest` under a source id of
  their own, into fields declared `shared` (lakelands#611). An authored
  field refuses an ingest, and no write option, idempotency key or
  principal puts a source on an authored write. An authored field
  becomes `shared` by a declaration, with no migration; the values
  written before stay authored and outside the purge. `shared` means the
  later position wins: a source that delivers a record again after an
  author changed it writes over the change, so a host that lets people
  edit seeded rows stops feeding them. An author's later write makes the
  record co-owned while a value from the source remains in it, and the
  purge is refused whole; once none remains, the record is the author's
  and the purge leaves it.
  A lake's log is exported with `lakelands_store::export::write(store,
  dir)` (`lakelands export --to <dir>`) as files that verify without
  Lakelands (`docs/decisions/030-a-lake-directory-verifies-without-its-engine.md`);
  an export is the whole log, unmasked, so it is handed over as the
  lake itself would be. An export only reads: it needs no writer, appends
  nothing, and runs beside a `lakelands serve --mcp` that holds the lake.
  Opening a lake on SQLite reads the end of each log segment's index
  and the first line of each after the first, not the index: what an
  open costs follows the number of segments, one
  more for each `checkpoint` that sealed one, not the events the lake
  holds, so a host may open every lake at its start. A damaged index line
  is therefore not found at the open; `verify`, which reads the log,
  finds it, as does the read that meets it. Neither is a line of the
  log changed at its own length before the last append, on any engine:
  the lake opens and is written on (one inside the last append is
  refused at the open). `lakelands verify` runs it from the command
  line, beside a `serve`, read-only; for a scheduled check its exit
  status is 0 when the log holds, 1 when it is damaged (the line names
  the position where the log lets it), 2 for a command line it does not
  understand or a range outside the log, and 3 when it could not check
  (no lake yet, no projection, a memory lake, the database
  unreachable). `head()` answers the position alone; `lakelands_api::head_hash(store)`
  answers it with the hash of the event at it, and `hash_at(store, at)` the hash at any
  position, read through the change feed with no verify. `index/` is part of the
  log, not derived data: a file copy of a SQLite lake's directory takes
  it with `log/` (`lakelands backup` takes neither, and the import
  makes the index again). A
  segment without its index file, a `projection.db` with no segment
  beside it, and a log whose segments do not follow each other (a
  sealed segment gone, or another lake's in its place) are refused as
  `damaged` at every open and at an import, and nothing is cut or made;
  the way out is a restore of the files. On every engine, a projection
  folded past its log's tip is refused at an open to read, to write and
  to create (`ends_before`): the log lost events, or the projection is
  another lake's. A writer is refused before it takes the lease, so
  nothing of the log is cut. An import onto such a lake is refused too:
  as `import_not_empty` where the log still holds an event, as onto any
  lake that is not empty, and as `ends_before` where the log reads
  empty. An open to rebuild is not
  refused for it. A rebuild makes the projection from the log as it
  stands, and its writer cuts what the log's index does not commit, as
  every writer does: it is for an operator who knows the log is whole.
  A writer's `close` truncates
  the projection's journal (`projection.db-wal`) and begins it again
  with one page, so that the next open flushes nothing; a writer that ends
  without it leaves the journal as large as it grew, for the next
  `close` or `compact` (lakelands#564). A write the disk refuses, as when
  it is full, is answered `unavailable` and leaves the log's files as
  they were before it: the host makes room and the lake's next write goes
  on, on the same handle. One such answer says that its outcome is not
  known: the disk took the write and did not confirm it, and its events
  are in the log (lakelands#618). The handle's log then holds them and
  the store's writer does not, so the next write on that handle is
  refused as not continuing the log, and each one after it: the host
  opens the lake again, and the handle opened then reads them and writes
  on. A `checkpoint` closes the segment and begins the next one with its
  checkpoint in one step, on every engine: one refused before that step
  has sealed nothing, the lake directory verifies meanwhile as before it,
  and the host sends it again when the cause is gone. An error can also
  come behind the step, with the seal standing: the SQLite engine's says
  so (the new segment's name could not be synced and the outcome is not
  known, or the handle could not read on), and a fold that fails behind
  the seal answers its own. Then the host opens the lake again and sends
  nothing again: the handle opened then reads the checkpoint where it is
  in the log (lakelands#623).
  On SQLite the writer also seals the active segment by itself once its
  lines and its blocks, counted inflated (each block's `raw`, never what
  it stores), pass `limits.seal_after_bytes`, 64 MiB by default, as `checkpoint` does, after the write that crossed it
  and before that write is answered, and at a writer's open that finds one past it; never on a
  read-only handle or in an import
  (`docs/decisions/074-a-segment-is-sealed-by-size.md`). So a lake never
  checkpointed still has sealed files that never change: a file copy
  takes each sealed segment once and the active one each time
  (`lakelands backup` writes only the events after its last line, on
  every engine). The
  write that crosses the bound waits for
  the seal, about 0.5 s at the default. A seal that fails does not fail
  that write; it is tried after the next one.
  A write answered `unsynced` has met a second failed sync: the handle
  is done, and refuses appends, seals and taking the lease until the
  lake is opened again
  (`docs/decisions/060-an-append-syncs-its-two-files-at-once.md`). The
  host closes the handle (`LakeStore::close()`, or drops it) and then
  opens the lake again. In that order: the writer's lease is an OS lock,
  held by the old handle until it is closed, in this process too, and an
  open made while it is held is refused the lease. The open checks the
  last group and writes it again, that group alone: an `unsure` append
  that came before may or may not be in the log, so the host reads it
  back by its id, or sends it again under its idempotency key, before it
  counts it lost. A pool that keeps one open lake per tenant closes the
  refusing handle before it opens the next.
  In a quiet hour the host can call `LakeStore::compact()` (`lakelands
  compact`) to give back the storage the projection no longer uses; it
  changes no answer and appends nothing, and writes wait while it runs
  (`docs/decisions/040-maintenance-never-changes-an-answer.md`). On
  PostgreSQL, `VACUUM` skips, with a warning, a table the connecting role
  does not own, and the compact reclaims nothing there; connect as the
  role that owns the lake's schema.
  A series that outgrows its use is thinned: `LakeStore::thin_values`
  (`lakelands thin --type <t> --by <field> --before <instant>`, `--act`
  to take them) takes every record of the type whose field is certainly
  before the horizon out of the projection, in parts beside the writer,
  and the kept views over it answer as before
  (`docs/decisions/102-a-thinned-series-keeps-its-roll-ups.md`). The log
  keeps every value; a thinned key is refused to writes and reads, a
  view's group that held one answers at the head alone, marked
  `stranded` (with `cut`, the time-zone copy that cut it, for a zoned
  group), and a read at an earlier position omits it and counts it in
  the page's `stranded`. The act ends with the compact's reclaim, and its
  report names the projection's bytes before and after it. Measured on
  SQLite (`crates/lakelands-engine-sqlite/tests/thin_bytes.rs`, a 14-CPU
  Ryzen 9 9950X VM, one run): of 4 000 records with a 200-byte note,
  3 000 before the horizon, the file compacted first, the preflight took
  57 ms and the act 628 ms; the file went from 2 568 192 to 1 413 120
  bytes, some 385 bytes a thinned record. The act keeps
  a tombstone a key, 25 bytes of key and horizon each here (75 000 for
  the 3 000), beside the log's part naming the key. PostgreSQL's
  `VACUUM` runs off the lease and was not measured here.
  After a bulk load into PostgreSQL the engine analyses its tables
  itself, once every 5 000 records a writer puts or order index rows a
  `sort_index.<type>` setting rebuilds, so the planner knows their size;
  a host that loads a lake's schema by another path runs
  `ANALYZE` on it itself.
  A vector field the lake asks an index for (`vector_index.<type>`,
  `docs/decisions/043-an-index-asked-for-answers-its-set.md`) is indexed on
  PostgreSQL by **pgvector 0.8 or later** (the PostgreSQL License), a
  server extension the host installs. A writer's open runs `CREATE
  EXTENSION IF NOT EXISTS vector`, which needs a role allowed to create
  it; where it cannot, the lake opens as always, its searches read every
  vector and answer exactly, and the open says so once on standard
  error. Each indexed field of a record type keeps a graph of its live
  heads that are not held (B) and, from the type's first hold, a
  second of every live head (A); a link type's field keeps one
  (`docs/decisions/078-under-an-index-a-search-pages-one-ranking-of-what-its-reader-may-see.md`).
  A graph is a table of the record's key and its unit vector with an
  HNSW index, made where `tablespaces` puts `vectors`. So an indexed
  field costs, beside its vectors, a unit vector and an index entry per
  graph a record is in: measured at 100 000 vectors of 1 536
  dimensions, about 8.3 KiB for the unit vector (kept out of line) and
  8 KiB for the index, one page per vector, in each graph. B, and A
  where a head of the type is held, is built in the transaction of the
  setting's write, which holds the lake's writer until it is done: 7
  minutes for B of that field at
  PostgreSQL's default `maintenance_work_mem` of 64 MiB on a loaded
  12-core machine, since the graph stops fitting in memory after about
  9 000 vectors; a host that indexes a large field raises
  `maintenance_work_mem` for the lake's role first. PostgreSQL builds a
  large index with parallel workers in shared memory: a server in a
  container needs a `/dev/shm` larger than Docker's default 64 MiB
  (`--shm-size`), or `max_parallel_maintenance_workers = 0`. Otherwise
  the build fails as unavailable ("could not resize shared memory
  segment") after the setting's event is already in the log: the writer
  is behind and appends nothing, and every writer's open folds that event
  again and fails the same way. Reads answer as before; writes do not,
  until the host raises `/dev/shm` or `maintenance_work_mem`, or sets
  `max_parallel_maintenance_workers = 0`, and opens the writer again.
  A is built at the type's first hold, and B again after the hold of a
  record B held, by a thread of the writer on a connection of its own,
  beside the graph it replaces, which it drops once every search that
  began before the swap has ended, looking again every 200 ms: searches
  that overlap without a pause delay the drop by the longest of them; a
  writer's open drops a half-built one and starts it again. A build
  that the server refuses is tried again after 1 s, then after twice
  the wait before for each failure in a row, up to 64 s; the connection
  is closed while it waits, and the next commit or the writer's close
  ends the wait. Until it
  is built, that graph's readers are ranked exactly: on a field of
  100 000 × 32 with a quarter held, a hold took a median 13 ms, a
  reader's first page right after it a median 77 ms (6 ms from the
  graph), and B was built again in about 33 s. Holds that come faster
  than a build keep them there.
  A reader without `restricted` is streamed from B, which never held a
  held record, and one with it from A; a reader holding `only` on the
  type, or one whose grants judge a link by its ends, is ranked
  exactly. What B leaves a reader without `restricted` is this: from
  its answers, which all change when B is built again, it may tell that
  a record it once saw was held, and roughly when, never which record
  or anything of it.
  Under the index the pages of one query are one sequence while the
  graph of the reader's class does not change: no record twice, none
  left out. A committed or open write its class sees, a build, a swap
  and `VACUUM` change that graph, and a cursor followed across one may
  answer a record twice or leave one out. The sequence is the index's
  stream ranked by the one cosine, equal scores by key, and after it
  the field's vectors the stream did not hand out, ranked the same way:
  the score may rise once, where they begin, and a group of equally
  near vectors may fall on both sides of it. A vector of zeros is never
  answered for a field read through its index; a field without the
  setting scores it 0, and so does every field on a server without
  pgvector. A search whose filter keeps few records of a large field
  is answered from the stream, at the index's recall of what it may
  see, not exactly: on a field of 100 000 × 32, a filter keeping some
  900 found 0.981 of the exact first 10 and 0.924 of the first 100. A
  host that needs such answers exact leaves the field without the
  setting. **The engine sets pgvector's search settings itself,** for
  each search and whatever the server's values, since an answer must
  not move with a server's setting: `hnsw.ef_search = 1000`,
  `hnsw.iterative_scan = strict_order`, `hnsw.max_scan_tuples =
  2147483647`, `hnsw.scan_mem_multiplier = 1000`, `work_mem = 4MB`,
  `jit = off`, and `enable_seqscan` and `enable_sort` off. They are set
  with `SET LOCAL`, for the search's own transaction only; nothing of
  the role's or the server's is changed, and a value a host set there
  has no effect on a lake's searches. With them a search's scan may
  take up to 4 000 MiB of memory, and so may each search running at
  once and each of its parallel workers; a field that reaches the bound
  ends its stream there. The first writer's open of 0.19.0 rebuilds
  each PostgreSQL lake beside its projection (its layout becomes 7) and
  builds its graphs at the end: for a lake with a field of 100 000 × 32
  under the index, the open took 89 s (67 s before 0.19.0).
  SQLite and in-memory lakes keep no such
  index and answer every search exactly; a SQLite lake that needs one
  moves to PostgreSQL by export and import (lakelands#215).
- **`Meter`.** A host that reports through its own metrics system binds
  a `Meter` in `Seams::meter`: the lake tells it its writes, appends,
  seals, queue, tip, fold, lease and the times of its appends, folds,
  commits and reads, labelled with the lake and its engine, and keeps no
  number of its own. A meter that panics loses that number and nothing
  else. `lakelands serve --mcp` binds its own where `server.metrics` is set
  (below; `docs/seams.md`, `Meter`).

**Moving a lake to another engine.** An installation runs one engine,
and a lake is not bound to the one it was created on: `lakelands export`
writes its log as files, and `lakelands_store::import` opens those files
as the same lake on any engine
(`docs/decisions/030-a-lake-directory-verifies-without-its-engine.md`):
every event unchanged at its position, the projection folded, nothing
appended. A SQLite lake that needs PostgreSQL's multi-row commits or its
vector index moves so. Walk 3 (`docs/walks/walk-3.md`) moves a lake
into a second root and compares the two feeds. From the CLI:

```sh
lakelands --root old export --to /tmp/finance
lakelands init new
lakelands --root new lake new finance --engine postgres --url postgres://...
lakelands --root new import /tmp/finance
```

`lakelands import <dir>` fills the root's lake of the export's own name,
read from the export's first event: a lake's name is inside every hash,
so an import cannot rename it, and `--lake`, when given, must name the
same lake. The lake's location must exist and the lake must hold
nothing: `lakelands lake new <id>` writes a SQLite location, and with
`--engine postgres --url <URL>` a PostgreSQL one, and opens nothing. A lake kept in
memory is refused, since it would end with the command's process. The
command prints the lake, how many events and files it imported, the
head and the head's hash, which is the last line of the old lake's
`lakelands feed`; a failure exits 1 with the store's reason. The import verifies the whole export before it
writes. An import that fails after it began writing names the position
it reached and the file; the target then holds a true prefix of the
export, which is not the lake that was exported, and it refuses another
import, naming its head. Remove it (its directory, or its schema) and
import again. An import takes about as long as a rebuild of the lake,
since it verifies the files and then folds them: the streaming check's
long run imported 257 606 events (100 000 records) in 40 s on the memory
engine, 136 s on SQLite and 335 s on PostgreSQL, holding at most 23 MiB
of heap, on a 12-core machine at a load of 17 to 31.

**Backing a lake up.** `lakelands backup --to <dir>` writes the lake's
log as an export does, and run again into the same directory writes
only the events after its last line
(`docs/decisions/077-a-backup-is-an-export-that-grows.md`). It reads
only, on every engine, beside a `serve` that holds the lake. Its cut is
the head it read when it began; writes that land meanwhile are the next
run's. It writes no manifest and no key; the line it prints names the
head, how many events it wrote and the position the directory held
before. It writes only into a new or empty directory, or one holding
nothing beside `log/` and `export.json`: any other is refused as
`export_not_empty`, and one inside a lake's directory is refused by the
command, naming that directory. A run stopped
halfway leaves a torn last line, which the next run cuts and writes
again. A directory whose last line is not the lake's own event at that
position, another lake's backup, is refused as `backup_other_log`, and
nothing in it is changed, its torn tail included: back up into a new
directory. A run reads none of the
lines before the last, so damage there is found by the restore, or by
`lakelands restore <dir> --check`, whose exit status is `verify`'s (0
it holds, 1 damaged or written in a log format this release does not
read — a whole archive of another release is refused as its lake is,
and is not damaged — 3 not checked). `lakelands restore <dir>` is
`import` of the directory, with `--keys-from <dir>` putting the lake's
keyring file back first, only where the root's keyring has none, and
taking it out again where the import is refused. A copy that does not
read as a keyring is refused as damaged: take another copy. A file of the
root's keyring that does not open as one is refused in words and left as
it is. Both `--keys-to` and
`--keys-from` need the root's file keyring named in its
`lakelands.json`, `"keys": {"keyring": "<directory>"}`, which
`lakelands init` does not write; without it each is refused, and a
restore of a lake holding erasable values is refused as nothing being
bound for a key store:

```sh
lakelands --root /srv/lakes backup --to /backup/finance --keys-to /keys-backup
lakelands --root /srv/lakes restore /backup/finance --check
lakelands init restored
# restored/lakelands.json: add "keys": {"keyring": "keys"}
lakelands --root restored lake new finance
lakelands --root restored restore /backup/finance --keys-from /keys-backup
```

The restored lake answers as the lake did at the backup's cut. A file
copy of a SQLite lake's directory is a backup too, for SQLite only and
taken with the writer stopped: a copy made while it appends can catch
an append half written, which the next writer cuts off.

**A projection is read only by the layout that made it.** A SQLite or
PostgreSQL projection is marked with its engine's layout number when it
is made, and a build whose engine lays the projection out otherwise does
not read it. A SQLite `projection.db` that holds no table yet is
none of that: its maker has connected and not made the tables, and a
reader that comes in that moment is answered `no_projection`, as the
moment before, and opens a moment later.
- **An older build's projection is rebuilt by the first writer's open.**
  The open takes the lease, folds the whole log into a scratch beside
  the projection and puts it in the projection's place
  (`docs/decisions/071-a-rebuild-builds-beside-the-projection.md`), and
  holds the writer that long; the CLI says so
  (`the projection was rebuilt from the log at this open`), and a host
  reads why from `LakeStore::rebuilt_at_open`. 0.16.0 and 0.21.0 are
  such steps for both engines (0.21.0's projection holds an edge for
  each key of an array a relation's `via` field holds,
  `docs/decisions/091-a-field-carried-relation-over-an-array-of-keys-yields-one-edge-per-key.md`): the first open of either rebuilds the projection,
  for a lake of 100 000 records with arrays of keys the
  upgrade drill measured the first writer's open at 19.9 s on SQLite,
  59.2 s on PostgreSQL and 68.1 s on PostgreSQL with pgvector, and the
  second open at 0.008 s and about 0.06 s; a lake of another size or
  shape is not extrapolated from these.
- **0.42.0 adds a PostgreSQL index.** The first write open creates
  `full_text_begun` beside `full_text`'s key, for a lexical search that
  takes its last word as a prefix. It folds nothing again; the open lasts
  as long as the index takes to build, and writes go on paying its
  upkeep. SQLite needs none.
- **Build ahead, and the first open folds only the tail.** The step
  for a release whose engine lays the projection out anew:
  1. With the new release, run `lakelands build-ahead` while the old one
     still serves the lake. It folds the log into the scratch beside the
     projection (`projection.db.rebuild` in the projection's directory on
     SQLite, a schema of its own on PostgreSQL) and marks it built at
     the log's tip. It opens the log and its own scratch only, never the
     projection the old release answers from and never the lease, so the
     old writer writes on. Before it starts it says the room it takes,
     in MiB: as much as the projection, measured from its files on SQLite
     and from its tables' sizes on PostgreSQL (or, where a session holds
     a table, from what the catalogue last recorded). Run again, it goes
     on from where it stopped; run it again just before step 2 if the old
     release forgot a source or removed values since.
  2. Stop every process of the old release, readers too.
  3. Run any command that writes (or the host's own writer's open). The
     open folds only what was written after the build and swaps the scratch
     in, saying so (`folding only what was written after the build
     ahead`). At 100 000 records, from stopping the old release to the
     first answer under the new one, with 1 000 written after the build
     (a release build): 2.7 s without the build ahead and 0.10 s with it
     on SQLite, 7.9 s and 0.13 s on PostgreSQL; with a 64-dimension
     vector and an eight-field order index, 12.6 s and 0.35 s on SQLite,
     29.9 s and 0.31 s on PostgreSQL. The build ahead itself takes about
     what the open took without it.

  On PostgreSQL the swap is one transaction of some 30 ms, and waits for
  every transaction reading the projection's tables; a reader that
  begins meanwhile waits behind it. A reader that holds a transaction
  open for 5 s holds the swap, and every reader after it, that long.

  A build ahead whose mark the log no longer holds (a backup older than
  it restored, the lake imported anew) is not used: the open folds the
  whole log, and the next build ahead removes it and begins anew. A
  forget, purge or removal the old release made after the build is folded
  with the rest of the tail and does not cost the build: the open swaps,
  and the job beside the writer finishes the act
  (`docs/decisions/099-work-beside-the-writer-runs-in-parts.md`). Until it
  has finished a forget or a removal, reads are refused `rebuilding` (the
  third window of **A limit of an erasure**, under **What a host
  implements**). Running
  `lakelands build-ahead` again after the act and before the upgrade
  folds the whole log beside the old release instead, and leaves the job
  nothing to finish.

  On SQLite a projection another handle reads (a reader of either
  release left running) cannot be swapped. The open then folds the whole
  log in place, as before 0.18.0, removes the build ahead and says so
  (`removed the build ahead it could not swap in`). `LakeStore::rebuild`
  and a forget or removal that rebuilds do the same while a reader is
  open: the store asks before it builds, so a rebuild with a reader open
  folds the log once, in place, and takes no second projection's room;
  without a reader, it folds beside and the room is taken until the
  swap. PostgreSQL's swap waits for its readers instead, as above.
  Nothing removes a build ahead on its own: it is the operator's room,
  kept for the open it was made for; `lakelands build-ahead
  --discard` gives it back.
- **A reader waits for the writer.** A read-only open of it is refused
  before anything is read, naming the number found, the number wanted
  and `lakelands rebuild` (`projection_layout` in `docs/refusals.md`).
- **A newer build's projection, or one with no mark, is refused** at
  every open, as above. `lakelands rebuild`, or a host's own open with
  `OpenMode::Rebuild`, opens it, folds the whole log beside the
  projection under the lease and puts it in the projection's place; the
  open is the rebuild.
  `LakeStore::rebuild` on an open lake does the same for a lake that
  opened.

**A release reads one log format, and from 0.23.0 no older lake opens.**
Format 23 starts anew: an older lake or export is refused by its format,
nothing of it is read, and no command translates it (`log_format` and
`format_other` in `docs/refusals.md`; `docs/log-format.md` §6;
`docs/decisions/098-a-lake-stores-what-it-cannot-derive.md`). Profiles
are made anew, and `lakelands upgrade` is gone.
- **A lake of format 23 is carried up from 0.27.0** (lakelands#1824).
  0.24.0 through 0.26.0 refused it; 0.27.0 reads it as 0.23.0 answered it, and the
  first writer's open writes its `lease_taken` in format 24, from which
  the lake is written in 24. Nothing is rewritten and no projection is
  rebuilt. The CLI says so (`the lake was carried up from log format 23
  to 24 at this open`), and a host reads the format it was carried up
  from at `LakeStore::upgraded_at_open` (`Some(23)` at that open, `None`
  at every later one), to report the upgrade as its own event. A lake
  only read, exported or imported is not carried up. The way back from
  a carried-up lake is the backup taken before it.
- **Lakes of formats 23 and 24 are carried up from 0.32.0**
  (lakelands#1872), the same way, to format 25: `upgraded_at_open` answers
  `Some(23)` or `Some(24)`, and the CLI names both numbers.
- **Lakes of formats 23 to 25 are carried up to 26 from 0.36.0**
  (lakelands#1906), the same way: `upgraded_at_open` answers `Some(23)`,
  `Some(24)` or `Some(25)`.
- **Lakes of formats 23 to 26 are carried up to 27 from 0.37.0**
  (lakelands#1930), the same way: `upgraded_at_open` answers `Some(23)`
  to `Some(26)`.
- **The file keyring moves to SQLite from 0.37.0** (lakelands#1940).
  The first use of a lake's keys reads `<lake>.keys.json`, writes every
  key and every destroyed source into `<lake>.keys.db` in one
  transaction, and then removes the JSON; a run stopped between the two
  finishes the move at the next use, and where both files are present
  the database stands and the JSON is removed. 0.36.0 and earlier cannot
  read `<lake>.keys.db`: the way back is the keyring backup taken before
  the upgrade (`--keys-to`, below). `restore --keys-from` reads a copy of
  either form, and `--keys-to` writes the database form.
- **The way back is the release that wrote the lake.** A lake of format
  23 is refused by a release before it, by the format on its first line,
  and a lake of an older format stays what it was, for the release that
  wrote it.
- **A host reads a lake's format before it opens it** (lakelands#2029).
  `lakelands_store::lake_format(&location, &seams)` answers the format of
  the lake's last event: `Some(n)` (`LOG_FORMAT_VERSION` for a lake this
  release wrote, an older number from `OLDEST_LOG_FORMAT` up for a kept
  lake not yet carried up), `None` where there is no lake, and the
  `log_format` refusal naming the number for a lake this release does not
  read. It opens nothing: no lease, no write, and nothing made at an
  absent location.
- **Take a backup into a new directory before a new release, and stop
  every older process first.** `lakelands backup --to <new dir>`, kept
  apart from the backup that grows
  (`docs/decisions/077-a-backup-is-an-export-that-grows.md`), is the
  copy a release that refuses the lake leaves you.
- **A host's vocabulary may gain fields and be reworded, and nothing
  else.** Between its releases a host may add optional fields to a type
  of its vocabulary the lake holds, anywhere among its fields. The first
  writer's open declares the type again with them, in the append that
  takes its lease; the records written before read as they did, without
  the new fields, and the next write may give them. A reader's open is
  refused until then, naming the lake and the type
  (`vocabulary_upgrade_owed`). A host may also change the type's
  descriptions, labels and annotations, the order of its fields and the
  refusal causes it names (`refusal_causes`, added or withdrawn): a
  writer's open declares that again too, with a field added or alone,
  and a reader reads the type as held meanwhile. A row already
  quarantined keeps the cause it was kept with, and a refusal is judged
  by the causes the lake holds when it is kept. Annotations and causes
  are judged as a door judges them (of an annotation, a key
  `namespace.name` outside `sys.` and `lakelands.`, no `null`, its size;
  of a cause, its form and that it is named once), and a writer's open
  refuses what a door would. Any other change to a held type is refused at
  every open, alone or beside a field added, naming the type and each
  difference (`vocabulary_changed`): a field removed, retyped or
  renamed, a field added as required or made optional, any other member
  of a field changed (its authority, its derivation, `sensitive`,
  `searchable`, `erasable`, `embed`), the key, a relation added,
  removed or changed, a constraint added, changed or removed, the
  type's `language`, `valid_from` or `valid_to`, `field_meta`,
  `insert_only` or `retired_by`. Nothing of it is applied, and the lake
  opens with the vocabulary of the release that wrote it. A type the
  host adds reaches the lake at the next writer's open, and one it
  leaves out stays in the lake as it was.
- **A rolling deploy refuses readers between releases.** A reader of
  the new release that opens before the new writer has is refused as
  `vocabulary_upgrade_owed`; a reader of the release before that opens
  after it is refused as `vocabulary_changed`, since its vocabulary
  lacks the fields the lake now holds. Upgrade the writer first and the
  readers right after it, and let a refused reader retry once it runs
  the new release.
- **An export of an older format is refused** by its format, before any
  of it is written, and the lake it was to fill stays empty.
- **A format this release does not read**, older than 23 or newer than
  the release, is refused at the open in every mode, naming the lake,
  the formats read and the one written (`log_format`) — unless the
  lake's own ends contradict each other, which no release writes: a
  `lake_created` whose format is not its own line's `v`, or a newest
  event older than the first, is refused as `damaged` at the end that
  carries it, and a backup is the remedy. The store reads the two ends of
  the log before it opens the lake's engine, so such a lake is left as it
  stands: its projection is not judged, and nothing of it is made, folded
  or changed. An import asks the same before it
  opens its target: onto such a lake it is refused the same way, and
  onto a lake it reads as `import_not_empty`, with no lease taken and
  nothing changed. The number steps only in a release that changes the
  format, and the release's notes say so.

**Configuration is not a seam.** Engine configuration, tuning, limits
and an optional key handle reach a lake through `Location`, and a
server through its server configuration; Lakelands never reads the
environment. A host that keeps settings in its environment reads them
and passes them in. See `docs/decisions/005-no-environment-reads.md`.

**Placement.** Each member below is optional, and absent it keeps the
placement of the release before it. A SQLite lake's `projection_dir`
puts its projection on a disk of its own, apart from `dir`, which keeps
the log, the lease and the indexes: `projection.db` and its `-wal` and
`-shm` files, the scratch a rebuild or `lakelands build-ahead` builds
beside it, which swaps in by a rename within that directory, and a
`lake` file naming the lake, so a second lake's location that names the
same directory is refused. The lake still verifies from `dir` alone
(`docs/decisions/030-a-lake-directory-verifies-without-its-engine.md`).
Created at the first open. A PostgreSQL lake's `tablespaces` names, for
each of `log` (the log, its segments and the lease), `projection` (the
projection's tables), `indexes` (their indexes) and `vectors` (the
vectors and the graphs of their index), the tablespace its relations are made in; a
part named by none goes where the role's or the database's
`default_tablespace` puts it, as before, and that setting is not
changed. The tablespaces exist before the open, made by the operator,
and the lake's role holds `CREATE` on each. A part made before its
member was named stays where it is; a rebuild beside moves every part
but the log and the `meta` table. A SQLite lake that is given a `projection_dir` later
finds no projection there: its next writer's open folds one from the
log (or swaps in what `lakelands build-ahead` built there), and the
old `projection.db` in `dir` is the operator's to remove. In a root's `lakelands.json`, `lakes_dir` (`lakes` when
absent, relative to the root) is where `lakelands lake new` puts a new
SQLite lake, `exports_dir` (`exports`) where `lakelands export` writes
when no `--to` is given, to a directory named by the lake and the
moment in UTC, and `backups_dir` (`backups`) where the backups of
lakelands#1369 are to go; nothing writes there yet.

```json
{
  "lake": "finance",
  "engine": {
    "engine": "postgres",
    "url": "postgres://lakelands@db.example:5432/lakes",
    "tablespaces": { "log": "fast_log", "vectors": "big_disk" }
  }
}
```

Adding these members to `EngineConfig`'s `Sqlite` and `Postgres`
variants breaks a host that builds either variant as a literal without
`..`, or destructures it without `..`: add `projection_dir: None` or
`tablespaces: None`, or `..`. A host that builds
through `Location::sqlite` and `Location::postgres`, or reads a location
file, changes nothing.

## Erasing one person from a source many share

A source that carries many people's records, and a request to erase one
of them, without forgetting the source. A delivery for each person is the
fit (`docs/decisions/087-an-ingest-may-carry-a-delivery-per-record-each-sealed-apart-under-a-key-of-its-own.md`).

1. **A delivery per record at the ingest, sealed apart.** `lakelands
   ingest FILE --source ID --sealed-apart`, with a `"delivery"` named on
   each line of the file (over REST, `?sealed_apart=true`, the same per
   line). Each delivery's values seal under a key of its own, which needs
   a key store that makes such keys (the file keyring does). Proven by
   `a_delivery_a_record_names_is_sealed_under_a_key_of_its_own`, and from
   the CLI by `ingest_seals_a_delivery_apart_and_values_remove_takes_it_back_alone`.
2. **The host keeps which deliveries are whose.** The lake knows
   deliveries, not people: the host's own table says that person P is
   delivery `d1` and `d7`. Nothing in the lake can recover it.
3. **Cut a delivery at the smallest unit that must ever be destroyed.**
   A key is sealed per delivery, so nothing finer than one delivery can be
   shredded. When a host needs both to erase one customer and to take back
   one whole import, name a delivery for each customer and import, such as
   `customer-42/2026-12`, each sealed apart. Erasing a customer is taking
   back every delivery of that customer in one act (`Selection::Deliveries`;
   `lakelands values remove --source ID --delivery customer-42/2026-11
   --delivery customer-42/2026-12 --require-shredded`); taking back an
   import is the same act over every customer's delivery of that import.
   The selection is a list, not a prefix, so the host's table of step 2
   keeps every delivery id it wrote. The cost is in the keyring: about
   170 bytes a key (measured: 10.2 MB at 60 000 keys, lakelands#1967), so
   100 000 customer and import pairs are about 17 MB. The CLI repeats
   `--delivery`; `a_set_of_deliveries_shreds_what_it_takes_whole` proves a
   set is taken whole.
4. **The act.** `remove_values(source, Selection::Deliveries(ids),
   require_shredded: true, report_id)`; the CLI line is `lakelands
   values remove --source ID --delivery d1 --delivery d7
   --require-shredded --preflight`, then the same with `--report <id>`.
   It destroys those keys and no other. Proven by
   `a_set_of_deliveries_shreds_what_it_takes_whole`, and from the CLI by
   `ingest_seals_a_delivery_apart_and_values_remove_takes_it_back_alone`.
   `require_shredded` refuses a delivery that was not sealed apart
   (`remove_not_shredded`), shown by the same CLI check.
5. **What the report says.** `RemoveReport::said`: the values taken,
   those shredded and those redacted only, the records retired, what is
   kept of another hand, and the keys destroyed. Read the preflight's
   first; the act's cost is the one the cost note above gives.
6. **What stays plaintext whatever is done.** Key fields, reference
   fields and source ids: a person named in a key, a reference or the
   source's id is not erased by this act. Keep people out of them (a
   surrogate key), or erase the record's other values with
   `erase_values`, which also keeps them
   (`keys_and_references_are_never_taken`). Erasing a record whose
   delivery sealed it apart, alone under its key, destroys that key too
   and meets `require_shredded`; a key that also seals another record's
   values is kept, and the record is redacted only. A later call under the
   same delivery seals under a new key (`an_erase_destroys_the_keys_whose_values_it_all_takes`).
7. **When a source per person is the simpler fit.** `forget_source`
   destroys a source's keys whole and needs no table
   (`docs/decisions/058-a-source-may-be-forgotten.md`). Use it when the
   people are few enough to be sources of their own; for many, keep a
   few sources and a delivery per person under them. A delivery per
   person has its own cost, in the keyring: a key per delivery, kept
   until its source is destroyed. A later call of a delivery, or a call
   sent again, seals under the key of the delivery's newest write and
   makes none, until an act takes that key back; the next write then
   takes a new one
   (`docs/decisions/126-a-delivery-sealed-apart-keeps-one-key-across-its-calls-and-a-key-is-destroyed-once-it-seals-nothing-that-stands.md`).

## One lake per domain, and what crosses between lakes

A lake is one world: one log, one writer, one map, and every answer
checked against its own log. A host that keeps one company's data in
several lakes, one per business domain, cuts them along the lines it
already thinks in, and decides at that cut what each lake holds; the
store moves nothing between them by itself.

### How a host cuts lakes

The cut is made when a lake is created, and it is final for that log:

- **A lake is born whole.** `lake_created` opens its log, and every
  event after it names the lake (`docs/log-format.md`, `lake`), so the
  lake's name is in every hash of its chain.
- **An import is a birth, never a merge.** `lakelands_store::import`
  goes only into a lake that holds nothing, and every event of the
  export must belong to the lake it makes
  (`docs/decisions/030-a-lake-directory-verifies-without-its-engine.md`).
- **No act splits a log or merges two.** A dataset that outgrows one
  writer becomes several lakes the host adds up, not partitions of one
  (`docs/decisions/076-a-lake-keeps-one-writer-and-a-dataset-that-outgrows-it-becomes-several-lakes.md`).

What a host can do later, and what each way loses:

- **Export, leave a source out, and import as a new lake.** The new lake
  holds what the host kept, under another name, and starts its own
  history; what was left out is gone from it, and a reader of the old
  lake's positions reads them in the old lake only. Forgetting a source
  in place (`docs/decisions/058-a-source-may-be-forgotten.md`) keeps the
  lake and its history, and erases that source's values.
- **Mirror the current state into another lake.** The copy carries its
  provenance by reference (`upstream`: the source lake and the position
  of the state it reflects), and starts from what the source holds when
  the mirror starts; the source's history is not replayed into it.

### Three ways to share records

1. **One lake, with grants that admit some records.** A grant's `only`
   admits the records that hold its pairs
   (`docs/decisions/051-a-grant-may-admit-only-some-records.md`), so each
   party reads its own part of one lake. It fits parties that share one
   map and one writer, and may know each other is there. Some things
   show through on purpose: a version that moves on a hidden change, a
   key a create finds taken, a cardinality refusal that says a record
   exists, and the counts a value type's renames report
   (`docs/decisions/109-what-is-hidden-answers-as-what-is-not-declared.md`,
   "Some things are still told, on purpose").
2. **A lake each, with a mirror.** The target holds a copy of the types
   it maps, so its own writes, sets, triggers and kept views act on them,
   and a read does not depend on the source being there. It fits data
   the target must act on; the cost is every value held twice, under two
   sets of grants, retentions and erasures (`docs/seams.md`, the mirror).
3. **A lake each, with a borrowed type.** The borrowing lake holds
   addresses of the lender's records and nothing of their state, and the
   lender answers what is read through them
   (`docs/decisions/123-a-lake-may-borrow-a-type-of-another-lake-and-that-lake-answers-it.md`).
   It fits a record that should live in one place, under one set of
   grants, one retention and one erasure, which another lake's readers
   see beside their own records. It is no join, no integrity at the
   write and no transaction across lakes, and nothing is fed, written or
   granted across them.

### Reading a borrowed type

- **The lender is a lake the process holds, or opens to read.** The HTTP
  door of `serve --mcp` (`server.bind` set in the root's config) reads a
  lender among the lakes it serves; its stdio session opens every other
  lake of the root read-only by its `Location`, which takes no lease, anew for each borrowed read, so a read sees the lender
  as it is then and no lender is held open across the session. A lender
  neither can reach, or one that does not open, answers
  `lender_unreachable` (503 over REST) for the whole call, and the
  cause goes to the server's standard error, never into the answer. No
  lender served by another server is named: a host reads that one
  through its own REST route.
- **The caller is resolved in the lender, with its own credential.**
  The key a REST call carries, the principal a host forwards for, or the
  local user `serve --mcp` acts as (the owner, or the entry `--as`
  names) is resolved in the lender as a call to it would be, and the
  lender's grants decide. A forwarded caller is read in a lender only
  where the forwarding host may forward to that lake. A caller who
  holds nothing in the lender, or is not shown the type, gets each key
  `borrowed_not_shown`.
- **The answers are the lender's.** `get`, `find`, `search` and
  `resolve` of a borrowed type pass through what the lender answers,
  at the lender's position; `as_of` pins the lender. A key the lender
  shows no record at is `borrowed_gone` in its entry; a lender that now
  keys the type otherwise refuses the whole call `borrowed_rekeyed`
  (422 over REST). A `get` carries no ETag. `docs/rest.md` has the
  routes, and the MCP `borrowed` tool the same reads.
- **Resolution is per page.** A host reads a page of the borrowing
  lake's records at that lake's position, then resolves the keys the
  page names in one call, at most the lender's `max_limit` of them. The two answers
  stand at two positions, one per lake, and no cut across lakes is
  promised. A dangling reference is listed with `eq` or `in` over the
  field, resolved, and read as `borrowed_gone`.

## Refusing writes against a disk budget

The store sets no limit on what a lake takes on disk. It tells the meter the bytes its
projection takes as the level `lakelands_projection_bytes`, at a writer's open, after every
seal and after every compact, so the interval follows the rate of writes. The host compares
that level with the disk budget it sets for the lake and stops admitting writes before the
disk fills; the log's own size is the host's to measure where it keeps it. The store's last
line is the `no_room` outage, which a write meets only when the disk is already full. The memory
engine tells 0.

## Serving a lake from more than one process

A lake has one writer: the process that holds its lease. Another process
can still serve it, with a forwarding handle
(`lakelands_client::ForwardingLake`,
`docs/decisions/076-a-lake-keeps-one-writer-and-a-dataset-that-outgrows-it-becomes-several-lakes.md`):
it opens the lake's engine read-only and reads it there, and sends every
write to the writer over the writer's REST door, the link between hosts.

- **The writers.** The location names them in `writers`, the writer
  first and then its standbys, each a `url` and an optional `ca_file`.
  A write starts at the door that last answered and goes round them
  once: a door that holds no lease, or that was not reached before
  anything was sent, passes it on. When none takes it, the write is
  `unavailable` as `not_forwarded`, and nothing was written.
- **A lost writer.** A write that was sent and then not answered is
  `unavailable` as `forward_lost`, and is never sent again, so it
  lands once at most. Whether it landed is learnt by retrying it with
  its idempotency key, which answers the first outcome if it did,
  marked `replayed: true` (an `applied` or a `proposed` answer that
  appended nothing).
- **A copy is not a standby.** Following the REST feed
  (`docs/decisions/037-the-feed-over-a-network-door.md`) from another
  machine gives a copy of the lake, not a standby: it holds no lease and
  takes over no writes.
- **Read-your-writes.** A read through the handle waits, at most
  `read_wait_millis` (2 000 ms), until the handle's engine has folded
  the highest position a writer has answered this handle. It looks
  every `REACH_POLL` (10 ms) and gives up at the bound, never later:
  past it the read is `unavailable` as `not_folded_yet`, naming the
  position and how far the engine had got, and never an answer from
  before the handle's own write. `LakeStore::reaches(at, within)` is the
  same wait, for a host that tracks positions itself; on the writer it
  answers as soon as the head is there.
- **Host operations.** Those that need the lease (`rebuild`,
  `checkpoint`, `age`, `purge_source`, `restrict`, `unrestrict`, the
  forgettings, `remove_values`, `compact`) are `unavailable` as
  `read_only` through the handle: they are run on the writer. Their
  preflights, and the other reads of a host, are answered by the
  handle's engine once it has folded the handle's own writes.
- **The host's key.** The writer's server lists the processes that may
  forward to it in `server.hosts`, each an `id`, its `keys`, the
  `lakes` it may forward to, and the `principals` it may act for. A
  host's keys are its own: a root whose host has no key or an empty
  one, shares a key with another host, or has a key that is also a
  principal's `api_keys` entry does not open. A host's key carries no
  grants of its own: each call names the
  principal it is made as in `Lakelands-Principal`, by id, and is judged
  under that principal's grants; `Lakelands-Context` carries the
  call's write context (`docs/rest.md`). So a host key can act as any
  principal the writer knows for its lakes, within that principal's
  grants, unless `principals` narrows it. Set `principals` to the ones
  the forwarding process serves, keep the key out of the location (the
  handle is given it by value), and bind the writers' doors to a
  private network the forwarding processes share.
- **A standby.** `lakelands_store::standby(location, seams, every)`
  opens the lake beside its writer: it follows the log as a read-only
  handle does, answers a write as `read_only` with the lake leased
  elsewhere (which a forwarding handle passes on to the next door), and
  every `every` asks the engine whether the lease is free
  (`LakeEngine::lease_free`). Once it is, the standby takes it as a
  writer's open does, with a fence greater than every earlier one,
  folds what it has not folded, and is the lake's writer from then on.
  Only the lease's lock says the writer is gone: a writer that hangs
  while it holds the lock keeps the lease, however long, and there is
  no timeout. On SQLite the lock is the OS lock of a file in the lake's
  directory, which goes with the writer's process, so the standby runs
  where that directory is; on PostgreSQL it is an advisory lock of the
  writer's session, which goes with the session. SQLite asks by taking
  the file's lock for a moment and letting it go: a writer's open that
  falls in that moment is refused as held, as one racing another taker
  is, and opens at its next try. The old writer's next write is refused
  by the engine as `lease_not_held` or `lease_stale` and appends
  nothing. While the lease is held elsewhere a try changes nothing. A
  try that fails once the lease is free ends the tries: the standby
  gives the lease up again, what the try appended stays in the log, and
  the future `standby` answers beside the store answers its error.
  Where the root has a `standby` section (`try_millis`, 1 000 ms),
  `lakelands serve --mcp` opens every lake that way: its door serves reads at
  once and `/readyz` answers `not_ready` until it holds every lake's
  lease, its stdio session is served from the start, and the command
  ends when that client closes, standing by or not; deliveries, ticker,
  orders and mirrors start once every lease is held. A takeover that
  fails ends the command with its error. A lake never written yet has
  no writer to stand by: the first `serve` makes it and holds its lease.

  **A standby's keys.** The lease moves; the keys do not. A lake's
  keys are the file `<lake>.keys.db` of the keyring directory the
  standby's own root names (`keys.keyring`), and the lease says nothing
  of it. On SQLite the standby runs where the lake's directory is, and
  so can share the root and its keyring. On PostgreSQL a standby may run
  on another machine, under a root and a keyring of its own, and that
  keyring is a copy of the writer's. A copy goes wrong two ways until
  lakelands#2268 is built:
  - a key the writer makes after the copy is not in it: after a takeover
    the values sealed under it cannot be read there, `key_missing`;
  - a destroy on the writer does not reach it: a value erased or
    forgotten on the writer stays readable on the standby.

  Until then a host refreshes the standby's copy from the writer's
  keyring, regularly and after every erasure: `lakelands backup --to
  <dir> --keys-to <staging>` on the writer's root writes a consistent
  copy of the whole file, which holds the new keys and knows the
  destroys (`--keys-to` must be outside the keyring's own directory);
  move that file over the standby's `<lake>.keys.db`, then restart the
  standby, since a running process holds the file it opened and does not
  see a replaced one. A copy taken between refreshes still lacks the
  newest keys, so the refresh is a bound on the gap, not the end of it,
  and an erasure on the writer is not complete for the lake until the
  standby has been refreshed after it.

`Location.writers` is a new member and `Location` has no `Default`: a
host that builds a location as a literal adds `writers: vec![]`. A host
that builds `HttpConfig` as a literal adds `hosts: Vec::new()`. A host
that matches `Credential` without a wildcard adds an arm for
`Credential::Forwarded { host, principal }`: a call a listed host
forwards as the principal of that id, which `StaticResolver` resolves to
its entry of that id and a resolver that serves no forwarded calls
refuses.

### Holding a reader in a test (SQLite)

A test that asserts what `release_idle` closes needs readers it can hold
checked out. `lakelands_engine_sqlite::SqliteHolding` opens lakes as
`SqliteOpener` does, and `hold(&lake)` checks one reader out of the
newest open handle of the lake until the `ReaderHeld` drops; `readers`
counts the handle's readers, idle and held. Put it in `Seams.engines`
and open through `lakelands_store::open`; no feature and no downcast is
needed. Holding takes no snapshot and blocks no checkpoint, though a
`close` waits for a held reader as it waits for a read. The store's own
look at what a lake owes runs after a writer's open answers, unawaited,
and takes a reader of the same handle: it may be held while the test
counts, so an exact count is not promised through
`lakelands_store::open`. It takes none of a lake closed or let go before
it starts; one closed while it runs may keep its reader until the look
ends, after a `release_idle` that came first. There is no such
opener for the other engines: the memory engine has no reader pool, and
PostgreSQL's readers are one pool per server, shared across lakes.

On PostgreSQL `release_idle` trims the idle readers of that shared pool, so a
call from one lake closes idle readers of every lake on the server, and the
answer counts them all.

## How a host switches onto Lakelands

A host that already has a store of its own moves in four steps.

1. **Freeze the old store.** From this point it takes bug fixes only,
   and every fix is logged so it can be ported to Lakelands before the
   switch.
2. **Implement the seams against a tagged `lakelands-api`** while the
   old store still serves. Each seam implementation gets a test that
   fails before it and passes after. The pure helpers a host needs
   beside the seams are there too: `schema_hash` in
   `lakelands_api::shape`, the key rule with `link_key` and
   `key_components` in `lakelands_api::key`, the canonical bytes in
   `lakelands_api::canonical`, an expression checked for where it is
   evaluated in `Condition::checked`, and a constraint judged as
   `declare` judges it in `TypeDecl::constraint_reach`;
   `lakelands-core` is not a surface a host builds on.
3. **Cut over in one step.** Consumers re-point to Lakelands, pinned by
   tag, never by bare revision. Any contract the host exposes to its own
   plugins is adapted onto `lakelands-api`. The old store and the
   duplicate doors built around it are deleted, not wrapped in shims.
   The port log is empty before this step starts.
4. **Walk the host's own end-to-end scenario** on the new tag before
   calling the switch done. Behaviour the conformance suite did not
   cover shows up here, and it is fixed in Lakelands, not worked around
   in the host.

## Editing a record

A record's version is one number for the whole record, so two people
editing different fields of it collide by design: the second write is
refused with 412 `conflict`. A `PUT` or `DELETE` of a record answers the
record's new version (`ETag` over REST), so an editor that edits twice
sends it back without reading in between; a link answers its own
record's version, which is not the record's. On a 412 the editor reads the record again
with `with_meta`, compares the `meta.position` of each field it edits
with the position it read them at, and retries against the new version
only if none moved; a field that moved is shown to its person, who
decides. Over REST a create is `If-None-Match: *`, refused the same way when the
key exists. `docs/rest.md`, "Editing a record", has the steps.

## Rules the host inherits

- **One tool surface.** The catalog is the only tool surface. A host
  adds no second query door beside it and no hand-written tool names.
  Its read tools are `describe`, each type's `find` and `get`, `query`,
  `search` and `proposals`, and `cypher`: a statement of the openCypher
  subset, read as the `query` pattern it translates into, under the same
  rights, refusals and cursor; it is listed wherever `query` is, and
  refuses a write statement naming its clause.
- **Invariants live in the store.** Field rights, per-field provenance
  and the `sys.` guard are enforced on every write by the store, so a
  host-side check is never a substitute and never needed. See
  `docs/decisions/010-provenance-per-field.md` and
  `docs/decisions/012-writes-touch-only-their-fields.md`.
- **`schema` is for a principal that reads everything it may declare
  over.** A principal with `schema` is shown every definition, and a
  write answers `through`, the position its consequences reach, so such a
  principal learns that something reacted to its own write. A host does
  not hand `schema` to a principal it keeps from a field or a type. See
  `docs/decisions/006-grants-not-roles.md`, "Some things are still told, on purpose".
- **A schema hash is that of the shape its reader is shown.** A hash
  compares only between readers shown the same shape; the host's own
  comparison before it applies describes as one shown everything, and
  the log and the feed carry the whole hash. See
  `docs/decisions/006-grants-not-roles.md`, "A schema hash is that of the shape its
  reader is shown".
- **A grant by name holds a field through its renames.** A restriction
  follows the field, at the head and in a read as of before the rename;
  a permission stays with its name, so a host that wants a renamed field
  read or written names the new name and drops the restriction on the
  old. Two fields that have borne one name are restricted together by
  it; grant by a name only one of them has borne. A name a hiding
  (`hide_where`) gives, for its condition or for a field it lowers, holds
  every field that has borne it and the one declared under it at the
  position read. If that one is a key, a valid time or not of a kind a
  hiding takes, the hiding cannot be applied and the type's records are
  refused, as for a grant written today. A hiding follows the renames of
  its condition's values too, and selects a quarantined row or a proposed
  write by the values as they stood when it was sent as well as by those
  now. See
  `docs/decisions/006-grants-not-roles.md`, "A grant holds a field through its
  renames".
- **A grant may admit only some records.** `only` on a type, pairs of a
  text or reference field the principal may read and a text value,
  admits the records that hold every pair at every read door. That
  principal writes those records alone, another's being to its write a
  key that is free, and proposes writes to its own records, pinned to
  them; a schema door, an aging rule and a migration's proposal stay
  refused. `only` is a function of `Principal.id` within a lake: give
  each owner its own id, and never give one id `only` on some calls and
  not on others, since a retry is answered its first outcome before the
  grants are asked. A grant whose pairs cannot be applied refuses the
  doors that name the type as invalid until it is fixed. See
  `docs/decisions/006-grants-not-roles.md`, "A grant may admit only the records that
  hold its pairs".
- **A read is asked without a key, before the lake is live too.**
  `Catalog::may_read(who, type, at)` answers a principal's read of a type
  as a `get` of any key would; `lakelands_store::may_read_declared(who,
  type, model)` answers the same of the declarations a host hands to
  `declare`, by the same rule, before any is declared. See
  `docs/decisions/119-a-type-s-read-is-asked-without-a-key.md`.
- **A verb may be kept to the callers granted it.** A verb declared
  `granted` is called, proposed, accepted and described only by a
  principal whose `TypeGrants.verbs` on the verb's type name it, its
  field rights on top. `Grants::owner()` names none, so give the owner
  the grant or declare the verb without the flag. See
  `docs/decisions/070-a-verb-may-be-kept-to-the-callers-granted-it.md`.
- **What a host reads before it applies a migration.** The preflight's
  report says whether the apply is admitted (`lossless`, which says
  nothing of what the migration removes), what goes (`dropped`), what
  moves (`rekeyed`, `references`, `sample_collisions`), a relation's
  rename (`relations`, `carried`) and every other member `to` states
  otherwise (`restated`). A removal is the migration's intent and is
  consented to by repeating the report's id, so `lossless: true` with a
  count above zero in `dropped` is an apply that is admitted and
  discards values; a host that asks "is anything lost?" sums the counts
  (`MigrationReport::discards()` in Rust). See
  `docs/decisions/027-shape-changes-are-declared-or-migrated.md`.
- **A migration and the value types it needs are preflighted together.**
  `Catalog::migrate_with(who, value_types, migration)` (REST
  `schema/migrate` with `value_types` beside `to`) answers as if they had
  been declared, and appends nothing. To apply, declare them, ask
  `migrate` again and apply under that id. A host that implements
  `Catalog` itself adds the method.
- **A migration may rename a relation, and the relation keeps its
  edges.** `relation_renames` pairs an old name with a new one; links
  carried by link records move to the link type of the new name, and a
  read as of before answers them under the old one. See
  `docs/decisions/035-a-link-is-a-record.md`, "A renamed relation keeps its edges".
- **A migration's `to` is the type's whole declaration; read `restated`
  before you apply.** A `to` built from a reduced view takes away every
  mark it does not restate (`sensitive`, `searchable`, a label,
  annotations, an expression); the migration is lossless, since no
  stored value changes, and its preflight lists each such member in
  `restated`. Build `to` from `describe`'s answer for the type and
  change what you mean to change. A proposed migration is refused at
  its accept ("propose it again") where the type gained or lost a member
  since that the proposal's report does not restate. See
  `docs/decisions/027-shape-changes-are-declared-or-migrated.md`, "The report says
  every difference between the declaration in force and `to`".
- **A grant on a link type follows the relation's rename, as a grant on
  a field follows the field's.** A restriction holds for the renamed
  link type, a permission stays with its name, and a mirror's mapping
  that names the old link type is stated again. See
  `docs/decisions/035-a-link-is-a-record.md`.
- **A key is shown to whoever is shown the record.** A principal that
  is shown a type finds and gets its records, also where it reads no
  field of them: each with its key, its version and the names of the
  fields it sees masked. A key made of fields holds their values, so a
  type keyed by a field its principal may not know of is not shown to
  it; holding a key field at `none` hides the type. To a read, a key
  field it may only write hides the type too, and the principal still
  writes it. A principal that is not to list a type's records is granted
  nothing of the type. See `docs/decisions/006-grants-not-roles.md`, "A
  type keyed by a field its principal may not know of is not shown", and
  `docs/decisions/092-reading-is-judged-apart-from-writing.md`.
- **A grant that writes a type and reads none of it hides the type from
  every read.** This covers a principal whose grants on a type are
  `write_only` and `none`, or whose key field on it is `write_only`. It
  also covers one whose every field of the type is granted `write_only`
  with no type default. To a read, the lake default does not count for
  a type whose fields are granted, so a lake default that reads does
  not show such a type. Name a field `read` or `masked`, or set the type's
  default, to keep it readable. Such a principal upserts and proposes
  the type, and `describe` lists it for those writes with `may.find` and
  `may.get` false. Every read door, a walk, a view and the proposals
  listing included, answers the type as one that is not declared. A
  write answers as it does for anyone. See
  `docs/decisions/092-reading-is-judged-apart-from-writing.md`, "A type a
  principal may write and not read is not declared to a read".
- **A read at a valid time dates by a bound its reader does not read
  only where the grant says so.** Without the grant, a read at `valid_at`
  is refused `not_granted` for a masked bound and reads as without one
  where the bound is hidden. With `dates_by_hidden_valid_time` on the
  principal's grant of the type, the read is answered the records valid
  then, by their stored bounds, and the bounds stay withheld. Answers
  across dates narrow a bound down, and the grant accepts that for its
  type. See `docs/decisions/092-reading-is-judged-apart-from-writing.md`,
  "A grant may date a read by a valid time its reader does not read".
- **One writer per lake.** A lake has one writing process at a time,
  held by a lease; one process may write many lakes. See
  `docs/decisions/008-one-writer-per-lake.md`.
- **No query across lakes.** A lake is one world with one truth; a host
  that needs data from two lakes reads each of them, mirrors the types
  one lake needs from the other, or borrows a type and resolves its
  addresses in the lender. A mirror carries its provenance, and a
  lake whose types many lakes share is mirrored into each of them. See
  "One lake per domain, and what crosses between lakes" above.
- **A set over a large type is declared within a bound.** A set's
  declaration decides the records already there in one append, at most
  `max_set_changes` of them (20 000 unless the location sets it). Past
  it the declaration is refused `too_large`. The host raises the limit
  for a quiet moment, or widens the filter in steps; `docs/seams.md`,
  "Declaring a set over a large type", has the costs.
- **Only a kept set's `where` does not read the clock.** A kept set
  keeps the memberships it decided at each write, so a `where` that calls
  `now()` or `today()` is refused `set_reads_clock`. A set declared with
  `decided_at: read` keeps no membership and is judged at each read, at
  the read's clock, so its `where` may read the clock and a field computed
  at the read; it steps through no reference, is of a type and, in 0.20.0, not
  of a view, and nothing decided at a write (a kept set, a view, a
  trigger's `when`, a verb's `requires`) names it. A host may also keep a time
  window in a view's `where` or in a computed field.
- **A whole-graph measure is read in one page.** `degree` and
  `components` are computed whole for every page read, so a walk through
  small pages computes the measure once per page. A host that wants the
  whole answer, or its own first *n* rows, asks for it in one page: a
  measure's `limit` may go up to the lake's `max_graph_nodes` (100 000
  unless the location sets it), where every other read stops at
  `max_limit`. See `docs/decisions/026-the-store-walks-the-graph.md`.
- **A pattern's rows cost the starts they walk, not the type.** Rows in
  the starts' order, or ordered by the start's own stored fields, are
  walked a page of 256 starts at a time and stop at the page and one row
  more, and a cursor goes on from the start the page ended in, so a
  first page, a middle page and an ordered page each cost about a page
  of starts. A step `where` that keeps few records of the far type is
  walked from the starts until the page is full, and its last page walks
  to the end of them to know that nothing follows: a host that filters
  by the far record starts from the far type, filters there, and walks
  back (a relation's inverse). Rows ordered by a record a step reaches,
  and an aggregate over rows, are read whole, at most `max_graph_nodes`
  rows, and past it refused `too_large`. A chain's graph walks its starts
  a page of 256 at a time too, each step's records together, walks the
  whole chain again for each page of its answer, and past
  `max_graph_nodes` records is refused `too_large`; a neighbourhood
  reads only the starts its page reaches (lakelands#1027, lakelands#963).
- **A migration of a large type is a step for a quiet moment.** Applying
  one reads, converts and writes again every record of the type under
  the writer; other writes wait. The check before the append and the fold
  read the type a page of 1 024 records at a time. What the store still
  holds for the whole type is keys, not records: for a type with key
  fields the old and the new key of every record; for a re-key its moves,
  in the report's id, the event and the fold, and one membership for each
  moved record and set; the ends of the live links of a relation it
  narrows; the live links of a relation it removes, whole, as a purge
  holds what it retires; a set's members and its changes up to
  `max_set_changes`.
  PostgreSQL writes a transaction's puts a page of 1 024 at a time inside
  its transaction, so its engine holds a page of them too. At 100 000 records of four small fields, measured under some
  load from other processes (`tests/set_migrated.rs` in the SQLite and
  PostgreSQL engines, by hand), the writer is held 4 to 5.5 s on SQLite
  and 10.5 to 14 s on PostgreSQL. On SQLite the peak is a few megabytes
  whatever the type's size, 57 MB with a set that changes 20 000
  memberships, and for a re-key of every record about 160 MB, which grows
  with the records moved (630 MB at 400 000). On PostgreSQL it is the
  same, with 8 MB where SQLite holds a few. On PostgreSQL the statements that write a migration
  sort and hash a row for every record; at the server's default `work_mem`
  of 4 MB they do it on disk, so a host that migrates large types gives
  the lake's connections more. An object set of the type adds little: its members
  are read once, and 20 000 memberships changed cost one to three seconds
  and 40 to 55 MB. Before that single read (lakelands#477) each set added a lookup
  for each record: 41 s with one set and 74 to 79 s with three on
  PostgreSQL, 9 to 15 s on SQLite. Bringing the migration's own cost
  down further is lakelands#480. A migration that removes a relation
  retires its live links in the same append, one event each, as a purge
  retires what it takes, and no limit bounds either: at 100 000 links,
  measured the same way, the apply holds the writer about 11 s on SQLite
  and 36 s on PostgreSQL, where the same migration with no link takes 3
  s and 5.5 s, and a purge of those links 10 s and 39 s.
- **A value is renamed by its value type's migration (lakelands#553).**
  `migrate_value_type` takes a `ValueTypeMigration`: the new declaration
  and `renames`, old and new text values (a bare declaration converts with
  `.into()` and renames nothing). One `value_type_migrated` renames the
  value in every record of every type that uses the value type, retired
  and restricted ones included, with no record event, no new version and
  no trigger: a host that kept its own copy of the values reads the feed's
  `value_type_migrated` (it is about each type it rewrites), and a mirror
  copies those types again. The preflight lists what may still name an
  old value (`conditions`): the host changes those, and the filters it
  holds itself, which the lake cannot see. A grant's `hide_where` follows
  the rename by itself; its `only`, `only_any` and `writes_only` the host
  changes. A key field that holds the old
  value refuses it; re-key the type through its migration first. A field
  computed by a function with a backing keeps what its backing answered:
  widen the value type, change the function so that it answers the new
  value, and rename then. A rename calls a backing or the embedding
  backend once for each call that carries a renamed value, and for no
  other: a recorded failure is not called again by it, and `recompute`
  is the door for that (lakelands#857). Renaming one value of 50 000 of 100 000 records holds the writer
  2.1 s on SQLite and 8.2 s on PostgreSQL, at a peak of 3 MB and 6 MB
  (`tests/value_renamed.rs` in both engines, by hand); widening, writing
  the 50 000 records again and tightening took 17.1 s and 49.1 s, at
  39 MB.
- **A migration may fill a field's `initial` (lakelands#1023).** Each
  field named in `fill`, declared by `to` with an `initial`, takes that
  value in every live record that holds none, at the `migrated` event,
  of origin `initial`; the preflight counts them (`filled`). A type that
  held records before its field had an `initial` gets the value this way
  alone, and an aging rule reaches those records only after it. Like a
  value's rename the fill writes no record event and fires no trigger: a
  host that kept its own copy reads the feed's `migrated` (its `fill`),
  and a mirror copies the type again.
- **A rule over a record is a constraint the store holds
  (lakelands#1119).** A type's `constraints` are judged at every write
  door, an import, a source and a reactive write included, so a host
  drops its own check of the same rule. A write that would break one is
  refused `constraint_broken`, naming the constraint, the type and the
  key and never a value; the host shows its user the constraint's
  `description`. A constraint reads its record alone, and a comparison
  with an absent value is false, so a rule over an optional field says
  what it holds when the field is absent (`paid is null or paid <=
  amount`). A constraint is added or changed by a migration: its
  preflight lists in `breaches` each constraint live records would
  break, with their count and first keys. One that refuses at ingest
  makes the migration lossy, so the host fixes those records first; one
  declared `at_ingest: admit` applies, and lets a source go on writing
  what it states. A principal kept from a field a constraint reads is
  refused `not_granted` for every write the constraint judges, so a host
  grants a writer what the rule reads or keeps those fields out of its
  writes. A declaration that computes records again, a value type's
  migration and a re-key are refused `constraint_left_broken` where they
  would leave records breaking a constraint that refuses, naming it and
  the count, so the host fixes those records first. A constraint that
  admits is named in the value type's or the migration's report, in
  `breaches`, with its type. See
  `docs/decisions/059-a-type-declares-its-constraints.md`.
- **Automation may record a breach the host's people may not
  (lakelands#2355).** A host whose automation writes facts through a verb
  or an `upsert` declares the rules those facts may break
  `at_ingest: admit`, and grants `admit_breaches` to that automation's
  principal alone. The automation asks at each call, with
  `WriteOpts::admit_breaches` or the REST header `Admit-Breaches: true`;
  MCP does not offer it. The answer's `breaches` names the rules left
  broken; a `replayed` answer names none, so a host that acts on them
  acts on the first answer or reads the list. For the list, declare an
  object set over `not(<the rule>)`: a repaired record leaves it, and a
  record whose value is absent is in it too. A call that asks and would
  be a proposal is refused `admit_breaches_proposed`, so the automation's
  verb is of `low` risk. Declaring a rule `at_ingest: admit` also admits
  an ingest that breaks it, with no right beyond `ingest`.
- **A rule over several records is a set rule the store holds
  (lakelands#1977).** A constraint that names `over`, a reference field
  of its type, is a set rule: its `holds` is read once per parent over
  that parent's set, every live record of the type that names it, with
  `count`, `sum`, `min`, `max`, `avg`, `first` and `last` standing in
  it. It is declared on the type that holds the reference. A host that
  kept such a rule at its own door (the legs of an entry sum to zero and
  are at least two) drops it, and a writer that goes past that door is
  judged too. The set is every held record that shares the reference,
  never a commit window's records, and a unit's own writes are laid over
  the head. A set rule is judged once, at the end of the unit, for each
  parent the unit touches, under the write. The unit per door: one
  record for `upsert`, `retire`, `link`, `unlink`, a verb's `call` and
  `accept`; the list for `accept_many`; the call for `ingest` and
  `ingest_with` that asks `all_or_nothing`; the walk for a migration and
  `apply`. A set rule that needs two members cannot be passed by a unit
  of one record, so the host writes it through `accept_many` or an
  all-or-nothing ingest. **What it costs.** A judge looks up the parent's
  set in the exact-text index of the reference, which every engine keeps,
  then reads each member's latest state: one `equal` Scan per touched
  parent, and time in proportion to the set's size. A set rule that
  reads `previous`, `changed`, the clock or `preceding`, which belong to one
  record's write, is refused `constraint_reads_beyond` (`one_records_write`)
  at declaration, and `set_rule_reach` takes over from the caller. That is cheap for an
  entry's few legs and costly for an account's millions of postings; a
  rule over the second is a kept view's work. **The bound.** An
  all-or-nothing ingest is one window, at most the call's `commit_window`
  or else `limits.commit_window_max` (4096 unless set); a call with more
  records is refused `all_or_nothing_over`, so the host splits it, and
  no call spans two windows. A broken set is refused `set_rule_broken`,
  naming the rule, the type and the parent, never a value, and a writer
  kept from a member or a field the rule reads is refused
  `not_granted`. A set a host already holds broken keeps serving reads
  and is judged at the next unit that touches it; a migration that
  adds or changes a set rule walks every parent with members and is
  refused `constraint_left_broken` where one breaks. See
  `docs/decisions/124-a-type-may-declare-a-rule-over-the-records-that-share-a-reference.md`
  and
  `docs/decisions/125-an-ingest-may-name-the-version-each-record-expects-compare-whole-records-and-write-all-or-nothing.md`.
- **A host holds an ingest window across calls (lakelands#2201).** A
  release too long for one call's stream is staged by several
  `Catalog::ingest_with` calls whose `IngestOpts::window` carries one
  `WindowId`: `Open` begins the window, `Hold` adds to it, `Commit` adds
  its own records, judges everything staged as one window and appends it
  once, and `Abandon` drops it. No read sees a staged record. Every call
  carries the same source and options as the one that opened it, else it
  is refused `ingest_window_mismatch`, naming the first that differs, and
  a window's calls set neither `commit_window` nor `run`. The rights to
  ingest and the records' content are judged at `Commit` alone; the calls
  before it check a record's form. **What it costs.** The staged records
  are in the process's memory, at most `limits.held_window_records`
  (65 536 unless set) over all of a lake's windows, each window counted
  as at least one; the record or open past it
  refuses its call `ingest_window_over` and drops that call's window,
  never another's, and 0 turns held windows off. `Commit` holds the
  writer for the whole window, as an all-or-nothing call of its size
  does. **When it ends.** A window is gone at its commit, at any refusal
  of a call that names it other than opening it twice, after
  `limits.held_window_secs` without a call (600 unless set; noticed at
  the next call that names any window), and when the lake is closed or
  loses its lease. Nothing of it was written, the next call is refused
  `ingest_window_unknown`, and the host opens it again and sends it from
  the start. A `Commit` whose answer was lost is answered the same way
  when it is sent again, so a host gives its records delivery ids and
  reads the head, or sends the window anew and finds its records already
  held. A window belongs to the principal that opened it. See
  `docs/decisions/135-an-ingest-may-refuse-whole-on-a-conflict-hold-a-window-across-calls-and-answer-before-its-embeds.md`.
- **A host asks whether a record write would land without writing it
  (lakelands#1329).** `LakeStore::upsert_preflight(who, context, ty,
  key, patch, expected)` is `upsert`'s own decision at the head,
  appending nothing: `Ok` where the write would land, and otherwise the
  refusal it would give, `constraint_broken` on the record the patch
  makes of the live one (its initial values, derived fields and a
  setting's declaration included), a right, an unknown field or a
  version among them. So a host that previews a save asks it and keeps
  no copy of the store's rules. It reads under no lock and takes no
  idempotency key: what the head becomes before the save, a retry, and
  the writer's own state (its lease, a fold behind) are the write's to
  answer. It is the host's, with no door.
- **A host may state its declarations at every start.** A declaration
  that is the one in force is answered `applied` at the head and appends
  nothing, by `declare` and by `apply`: a type, a value type, a function,
  a verb, a trigger, an object set. A computed field may be stated with
  the inputs `describe` shows or without them, and a grouped view with
  its `key` or without it. A declaration's version counts its changes.
  The answer's `declared` names each declaration sent, with its
  `version`, the position it stands from (`since`) and whether this call
  `appended` it, so a host drops what it cached only for what changed
  (lakelands#1059). `lakelands apply` prints it: each declaration already
  in force says since which position, and a bundle wholly in force says
  that nothing was appended (lakelands#1106). A proposal of declarations
  all in force is answered the same way and is not filed, and the accept
  of a proposed bundle answers `declared` too (lakelands#1187). See
  `docs/decisions/027-shape-changes-are-declared-or-migrated.md`.
- **A read costs the same however much the lake declares
  (lakelands#557).** A handle builds what the lake declares once for a
  range of positions over which nothing was declared, migrated or set,
  and every read in the range shares it. A declaration, a migration or a
  setting written starts a new range, and the next read builds again,
  once. A read as of an earlier position, and a read-only handle beside
  another process's writer, build once per position. On a lake of 300
  types, release build, one read at the head took on SQLite 0.03 to
  0.09 ms (before: 6.7 to 6.8 ms), on PostgreSQL 0.15 to 0.73 ms
  (before: 11.5 to 12.2 ms), and in memory 0.03 ms (before: 1.1 ms). A
  value that changes at every write belongs in a type of its own, not in
  `sys.setting`: each change of a setting makes the next read build.
- **A model that comes up after the open is bound then (lakelands#641).**
  A host whose embedding model answers later than it opens its lakes (a
  sidecar loading, a model downloading) opens them without one and
  calls `LakeStore::bind_embed` once the model answers; no reopen. Until
  then a due embedding waits, a hybrid search ranks lexically and says
  so, and a declaration is taken whether it names that model or not
  (lakelands#2267); `recompute` alone is refused as `Unbound`. The
  bind, as a writer's open with the model, makes what waited on it in a
  task of its own, and `vector_coverage` counts those records due until
  it is through (lakelands#1296). It does not call again for a failure
  recorded while the model was away: call `recompute` for each type
  whose `vector_coverage` still shows records due. A second
  bind replaces the first, whatever its model; a field of the old model
  then waits, and a search over it is refused as `Unbound`, until its
  type is declared with the new one. Over the network doors `bind_embed`
  answers `Unbound`: binding is the host's.
- **`recompute` is how a host computes again.** It names a function, or
  a type with an embedding or a field of a function with a backing, and
  does three things a declaration in force no longer does: it calls
  again for a recorded failure, makes a field that waited for its
  backend, and computes a function's fields with the settings and the
  time of the call. It appends one `declared` and holds the writer for a
  walk of the type, as a recomputation does (below). A derived expression
  of a type that reads a setting or the clock is not its business: such
  a field is as of its record's last write, and a write of the record
  brings it up to date; the type declared again with a field more that
  is not computed does not, since it computes nothing. From a shell: `lakelands recompute --function
  <name>` or `--type <name>`. See
  `docs/decisions/022-functions-are-declarations.md`.
- **A write waits for its own calls, not for a backlog (lakelands#642).**
  A declaration that makes embeddings or calls due over a type answers
  once its sweep has made them all. A write made meanwhile that makes
  nothing due answers at once; one that makes a call due waits for the
  batch in flight and its own (a batch of up to 64 texts, one request or,
  where the backend refuses texts, up to 127 by its halving; or one
  function call; and their recordings), and one batch more of what no
  write waits for any more, not for the backlog. What a declaration
  whose caller went away (or whose drain failed) still owes advances by
  one batch with each later write that owes a call, or is made by a
  `recompute` of the type. A change of an embedding's
  `model` clears every vector of the type: until the sweep has embedded
  them again, the type's records are out of vector search, and
  `vector_coverage` counts them due.
- **A write may answer before its embeddings (`defer_computed_fields`).**
  `WriteOpts { defer_computed_fields: true, .. }` makes a write answer
  once it is in the log and folded, at its own position; the lake makes
  its embeddings and function calls after, in a task of its own, on the
  same lane and in the same batches as above. Until then the field holds
  no value and no `error`: `get`, `find` and a lexical search find the
  record at once, a vector search leaves it out without failing, and no
  vector of an earlier text shows. A record written again meanwhile ends
  with the output of its latest text. What the task leaves (the lake
  closed, a batch failed) is made by later writes as above, or at the
  next open for embeddings. Off by default; REST, MCP and the client do
  not carry it. Wait on `vector_coverage` to know the vectors are made.
- **A write may defer its embeddings alone (`defer_embeddings`).**
  `WriteOpts` and `IngestOpts` take it. The write waits for the function
  calls it made due and answers with those fields filled, before its
  embeddings are made; they stay owed and are made as above, across a
  restart too. A function whose inputs name an embedding, directly or
  through other computed fields, is due once that embedding is recorded,
  so its field is absent at the answer as well. Pick this when the
  caller reads derived fields from the answer and can search by meaning a
  little later: an embedding model is usually the slow call. Pick
  `defer_computed_fields` when the caller needs nothing computed; with
  both set it alone applies. The write still waits for a batch already
  sent to the embedding backend, and a write that hands an external verb
  out waits as without either. Off by default; REST, MCP and the client
  do not carry it.
- **A text the embedding backend refuses fails alone (lakelands#658).**
  The store sends the texts due for one model in batches of up to 64.
  A backend that answers `Invalid` refuses the request for what it
  carries, and the store asks again in halves until the refused text is
  alone: only that text records the refusal, and the texts beside it are
  embedded. Any other error is weather and is recorded for every text
  not answered yet; `recompute` retries them. The shipped client answers
  `400`, `413` and `422` as `Invalid`. A host's own backend that answers
  everything `Unavailable` keeps the old behaviour, a whole batch failed
  for one text. An endpoint that answers `400` to every request (a
  model name it does not know, say) costs 127 requests per batch of 64,
  each text recorded as failed alone; fix the configuration, then
  `recompute`. Two limits of the client remain: it splits a batch by its
  own `max_batch`, so a halving sends again the requests that had
  succeeded; and a fault in one item of a `2xx` reply (wrong dimensions,
  a value that is not finite, a wrong count) is `Unavailable` and still
  fails the texts beside it. `vector_coverage` keeps the two apart
  (lakelands#2189): `due` counts the texts still to embed, `refused`
  the live records whose text the backend refused for good. A refused
  text is not due, and `refused` never falls by itself, so a host waits
  on `due` alone and reads `refused` as the count it has to act on.
  `vector_coverage_where(who, type, where)` answers the same counts over
  the records the filter selects; over REST it is `where` on
  `…/types/<type>/coverage`.
  `failed` counts the part of `due` whose last call failed for an
  outage (lakelands#2266): the lake asks for them again at a writer's
  open, at `bind_embed`, and on a timer while it is open and bound
  (`limits.embed_retry_first_ms` after the failure, a minute unless set,
  the wait doubling up to `limits.embed_retry_max_ms`, an hour, and
  staying there until none is left failed, however long the outage
  lasts), and a retry that fails again records nothing (decision 136). A
  read `with_meta` tells which records: a refused field holds no value
  and its meta has `error` and `refused: true`; a pending or transiently
  failed one has no `refused`.
  What a host does about one: shorten or split the text, or write it
  again changed. The record is due again, and embedded by the next
  write that owes a call or by `recompute`. An older server's answer
  carries no `refused`; it reads as 0.
- **A write that changes nothing is still a write.** An upsert of the
  values a record already holds appends an event and raises the version:
  it says who vouches for the values and when, a trigger reacts to it,
  and a caller that writes with `expected_version` counts on it. A host
  that states data again and wants no growth has three ways: an
  idempotency key, under which the same call appends once; `ingest`,
  which appends nothing for a record delivered twice; or a read first.
  Opening a lake for writing appends one `lease_taken`, which carries
  the token every later event of that writer bears; a reader appends
  none.
- **A request names only what it takes.** `Find`, `Get`, a pattern, a
  search, the write options, a proposed write, a proposal filter and a
  feed filter refuse a member they do not take, at any depth, naming it,
  as a declaration does (lakelands#563): `find {"set": "open"}` is
  refused, where before it answered every record. A host that reads JSON
  into them, or sends a member a newer store would take, is told so
  instead of being answered a request without it. An answer that carries
  a proposed write or write options (a proposal listing, the feed, an
  export) is read as strictly by a client, so a client older than its
  server refuses a member the server added, as it refuses a new variant.
- **A write one level too deep is refused whole.** A reaction at a depth
  past `max_reactive_depth` appends nothing, the write included
  (`docs/decisions/021-the-write-context-belongs-to-the-host.md`). A host
  that comes from a store which landed such a write and dropped only its
  reaction raises `max_reactive_depth` at the lake's location, or sends
  the write outside the chain, at depth 0 with its `cause`.
- **A required field a source does not write takes `initial`.** A type
  a source feeds may hold a field the source knows nothing of, such as a
  state the lake's own users move. Declared `required` alone, no door
  can make its record: the ingest may not carry the field, and an
  author's write comes after the record exists. Declare it with
  `initial`, a literal: the write that makes the record fills it at
  version 1, with `origin: initial`, and the host needs no second
  append. The filled value makes no owner: a purge of the source takes
  the record with the state an author moved, and names it in `moved`. A
  record retired and made again starts again from the initial value, and
  a trigger sees a create. Changing `initial` later changes no stored
  record. See `docs/decisions/050-a-field-declares-its-initial-value.md`.
- **A write answered `unavailable` may be in the log.** The store
  appends a write durably, then folds it. When the fold fails (the
  projection's transaction cannot begin or commit: a busy SQLite file, a
  lost connection, a full disk), the write is answered `unavailable` and
  its sentence says so: what was appended is in the log from the
  position named, it is not folded yet, the next write folds it, and a
  write is sent again only under its idempotency key. Reads answer at
  the last folded position meanwhile. The next write through any door
  folds what was left before it is decided, or is answered `unavailable`
  (the projection could not catch up) and appends nothing. A caller that
  sends the write again under its key is answered the first write's
  outcome; one without a key writes a second time. For a verb that
  reaches outside the lake the answer says one thing more: its executor
  was not handed the call, and sending it again under its key will not
  run it (the retry is refused as `unanswered`: a retry is answered
  `applied` only with an answer of the executor that is recorded). The
  host calls the verb again under another key or with none; a proposal
  accepted so is spent, and the call is proposed again. The kind is the same as for a write that never
  reached the log, and a caller cannot tell the two apart by it, over a
  network door least of all: a host that must not write twice gives its
  writes a key. When the calls a write made due cannot be recorded, an
  upsert, a feed's window, an aging run and a purge whose own fold
  succeeded are each answered their own outcome and the computed fields
  wait. The next write records what was left, from the answers the calls
  were already given, or is answered `unavailable` if the lake cannot
  catch up; `vector_coverage` counts the embeddings that still wait. Two
  writes are answered an error although their own fold succeeded. A call
  of a verb that reaches outside the lake, and its acceptance: where the
  calls due before the hand-out could not be recorded, the executor is
  handed nothing and the answer is `unavailable` with the sentence about
  the executor (an acceptance's says that the proposal is decided, that
  accepting it again will not run the verb, and to propose the call
  again). And a write that set
  something off (a trigger fired, a set joined or left), which reads
  the lake's description to name it to its writer: where that read
  fails, the write is answered the read's error. Each is in the log and
  folded, and a write sent again under its key is answered its position.
  An executor's answer whose append fails `unavailable`, or that a
  writer which cannot catch up cannot append, is held by the handle that
  ran it and recorded by its next write; the call's answer says so, and
  the retry under its key answers it. It is lost when the handle is
  closed or dropped before a write records it (the server ends so): a
  retry is then `unanswered`, and the first answer carried the output.
  A host that needs more gives the executor its own record of what it
  did, keyed by the call's position (`VerbInvocation.position`). See
  `docs/decisions/013-verbs-run-by-declared-risk.md`, extended.
  **A dropped connection on PostgreSQL** (a restart of the server, a
  failover, a pooler's or a firewall's cut, an operator's
  `pg_terminate_backend`) costs a read one reconnect: the read opens its
  connection again, once, and runs again (about 15 ms on a local
  server). The writer's lease lived in the session that ended, so the
  first write that finds it gone is answered `unavailable`, the lease not
  held, nothing appended, and a host sends it again once. A write
  answered `unavailable` without "nothing appended" lost its connection
  after its `COMMIT` was sent: it may have landed, and the host reads it
  back from the log (or sends it again under its idempotency key) before
  writing it anew. The next write takes the lease again as an open does:
  a greater fence, what another writer appended meanwhile folded, then a
  `lease_taken` in the log. An executor's answer the handle held
  survives this and is recorded by that write. While another writer
  holds the lease, every write, rebuild and compaction is refused with
  the lease's situation and appends nothing, and the handle reads on.
- **Health and readiness of `lakelands serve --mcp`.** `serve` refuses to
  run without `--mcp`; it serves HTTP as well when the root's `server`
  section sets `bind` (`docs/settings.md`), else stdio only. The command
  ends when its standard input closes, the HTTP door included; `serve`
  has no mode for HTTP alone, so a host that wants the door keeps stdin
  open. With that section configured, the HTTP door answers `GET /livez` (`200`, the
  process is up) and `GET /readyz` (`200` when every lake it serves is
  open, holding its writer lease as its handle knows it, and answering
  its head; `503` with `not_ready` when a lake's handle does not hold its
  lease (one lost to another writer shows, on every engine, once the
  engine has refused the handle an append or a rebuild's swap for it, and
  until a write takes the lease again) or does not answer its head, `503` with
  `starting` until every lake is open). The door is bound before the lakes
  open, so an open that rebuilds the projection after an upgrade is
  `starting`, not down. Neither takes a key or says a lake's name, a count
  or a position (`docs/rest.md`, Health and readiness). A host that embeds
  `lakelands-server` tells the door when its lakes are open with
  `HttpServer::health().serving(lakes)`; until then it is `starting`.
- **Metrics of `lakelands serve --mcp` (lakelands#1371).** With
  `"server": {"metrics": {"bind": "127.0.0.1:9464"}}` in the root's
  `lakelands.json`, `serve` binds a meter to every lake it opens and
  answers `GET /metrics` at that address in the Prometheus text format,
  on a listener of its own beside the door; it prints the address to
  standard error. Every line is labelled with the lake and its engine:
  writes, appends, events and seals counted; the queue's depth, the tip,
  the position folded through, a rebuild under way, the active
  segment's bytes and the writer's lease as levels; the times of an
  append, a fold, a commit and a read, and the writes of a batch, as
  histograms. A scrape tells which lakes the server holds, how large
  they are and how fast they are written and read, and nothing of what
  they hold: no type, record, principal or value is ever a label. It
  asks no key and has no TLS, so bind it to loopback or to a private
  interface only the collector reaches, never to the address the door
  answers callers on. Each connection carries one scrape and is closed
  after ten seconds at most. Without the setting nothing is measured and
  nothing more is listened for. Measured on one machine, a write on the
  memory engine took 22.6 µs with the meter against 22.3 µs without at
  one caller and 12.6 µs either way at sixteen; on SQLite the difference
  is inside the noise of a commit
  (`crates/lakelands-cli/examples/meter_bench.rs`,
  `docs/decisions/079-a-lake-is-measured-through-a-meter-the-host-binds.md`).
  A host that embeds the store binds its own `Meter` in `Seams::meter`
  instead (`docs/seams.md`).
- **The threads of `lakelands serve --mcp` (lakelands#1373).** `serve` runs
  on a multi-threaded runtime: as many threads as the `server` section's
  `workers` names, or the machine's cores, at most 8; every other
  command runs on one. The threads run the doors, the sessions and their
  pumps. A lake's storage work runs on the runtime's blocking pool, never
  on them: every engine call the store makes, the writer's turn
  included, and every statement of the PostgreSQL driver, which blocks
  on a runtime of its own there. On one thread that driver had to start
  a thread of its own for every statement. Through REST, one record
  after another per caller (`crates/lakelands-cli/examples/serve_bench.rs`),
  on 14 cores, PostgreSQL 16 on loopback wrote 661, 1 196 and 2 899
  writes/s at 1, 4 and 16 callers on one thread and 998, 1 752 and
  3 828 on eight, its p99 1.8, 4.0 and 6.4 ms against 1.2, 2.6 and
  4.8 ms: the medians of three runs of 5 s each, as the table on
  lakelands#1373 gives them. SQLite was the same on both, bound by its
  durable commit (about 10 ms on that machine's disk), and the memory
  engine within 7 %.
- **The bounds of the HTTP door (lakelands#1523).** The `server`
  section's `bounds` hold what one caller may spend of the door: the
  requests a second per connection (`connection_rate`, 1000 unless set)
  and per principal over all its connections (`principal_rate`, 1000),
  the requests of one principal answered at once
  (`principal_in_flight`, 128), and the largest body read whole
  (`body_bytes`, 4 MiB). Each takes `"off"` for none, for a host whose
  proxy bounds its callers already. A request over a rate or in flight
  is answered `429` with `Retry-After` and `unavailable` with
  `rate_bound` or `in_flight_bound`, a body over the size `413` with
  `body_too_large`; nothing of it is parsed or written. An ingest holds
  its principal's slot until its last window is committed, and holds up
  to `body_bytes` of the answer its client has not read yet, so a
  longer answer needs a client that reads while it writes. A connection
  whose client has taken nothing of an answer, with nothing the server
  read from it, for fifteen seconds is closed, with a line naming the
  peer on the error stream; this holds on every HTTP door. Over MCP the
  body is read before the principal is counted, so an MCP request spends
  its read, up to `body_bytes`, before a principal's bound refuses it.
  `/livez` and `/readyz` are not counted. MCP over stdio is not bounded
  (`docs/decisions/095-the-http-door-bounds-what-one-caller-spends.md`).
- **Connections on PostgreSQL (lakelands#1324).** A process holds two
  connections for a lake it writes, `lakelands <schema>` in
  `pg_stat_activity`, a third while a graph of its vector index is
  built or dropped, two more while a rebuild of it runs, and none of
  its own for a lake it only reads. The reads of its lakes run side by
  side on readers they share, `lakelands readers <pid>`: up to 16 for
  each server, database, credentials, TLS and tuning, however many lakes
  and cores. One handle's reads hold at most 8 of them at once, so reads
  of a handle that wait on a lock, another session's or a rebuild's
  swap, leave the other 8 to the process's other handles; two handles
  whose reads all wait, of two lakes or a lake and its rebuild, hold all
  16. A read waits as long as the lock is held unless
  `engine.tuning.statement_timeout_secs` is set (`0`, the default, does
  not end it). At PostgreSQL's default `max_connections` of 100, three
  of them kept for superusers, a process can write 40 lakes on one
  server while none builds a graph, where it wrote 32 when each lake
  had a reader of its own.
- **An outage and a missing seam are cases, not sentences
  (lakelands#650).** `unavailable` carries a `Situation` and `unbound` a
  `Seam`: a code and its parameters (which lease and who holds it, which
  part of the log is damaged and how, which remote end failed and in
  what exchange), with the English sentence beside them for logs. A host
  renders the case in its users' language from its own catalog, and
  acts on it without reading words: a call of a verb that reaches
  outside the lake failed around its hand-out is `Situation::Executor`
  (not handed, with a `retry` that says how to send it again),
  `AnswerHeld` or `AnswerLost`. Over REST and MCP the error's
  JSON carries `code`, the parameters and `message`, and the error its
  own `message`; a code the host does not know yet, from a newer lake, is
  read as `Unknown` and shown by its message, and a plain name it does
  not know is shown as itself in backticks. A client and a lake on either
  side of this change cannot read each other's errors: move both
  together. The only free text is a `Detail`, an operating system's,
  database's or library's own words, or a host's reason for declining a
  call, scrubbed where they arise: never a record's key or values, and
  never a path on the host. A host scrubs its own reason and keeps it
  short; neither the `detail-sources` gate nor the store checks or bounds
  it. See
  `docs/decisions/015-errors-are-a-closed-set-writes-answer-an-outcome.md`,
  extended.
- **A refusal is a case too (lakelands#650).** A refusal of `invalid`,
  `constraint`, `precondition`, `declined` or `unanswered` carries its case as data:
  `code`, its parameters, `at` (the places it is said at, outermost
  first: a type, a field, a verb, …) and `message`. The catalog of every
  code, its parameters and its English sentence is
  [`docs/refusals.md`](refusals.md), generated from the code; a host
  renders from it, matches codes rather than words, and shows a code it
  does not know by its `message`. A code a release has shipped keeps its
  meaning and its parameters. A thing the caller may not see is refused
  exactly as an absent one, case and parameters alike. See
  `docs/decisions/015-errors-are-a-closed-set-writes-answer-an-outcome.md`,
  extended.
- **A declaration that recomputes a type is a step for a quiet moment.**
  A function declared again with a change, or a type declared again with
  another derived expression, computes the derived fields of every live record
  of the type again in that one append, under the writer; other writes
  wait. The store reads the type a page of records at a time, puts each
  record it changes and keeps none: it holds the declaration, not the
  records, so what it holds does not grow with the type
  (`docs/decisions/048-the-fold-keeps-the-event-not-the-records-it-changed.md`).
  A set that declares several functions of one type again, applied or
  accepted as a proposal, reads the type once and computes and puts each
  record once, at the set's last declaration: at 2 000
  records of 52 fields, a set of 50 such functions takes 0.56 ms a
  record on SQLite, where computing it again at each declaration took
  24.6 ms (lakelands#605). A read at a position inside the set finds
  the records as before it. At 100 000
  records of four small fields, one of them derived
  (`tests/recomputed.rs` in the SQLite and PostgreSQL engines, by
  hand), the writer is held 4.1 to 4.5 s on SQLite and 13.3 to 14 s on
  PostgreSQL, whichever of the two is declared again, and about 20 s
  and 51 to 56 s at 400 000; the peak of the append is 3 MB on SQLite
  and 9 MB on PostgreSQL at both sizes. Before that, a bundle of
  two changed functions held the writer 12 s on SQLite and 21 s on
  PostgreSQL at 100 000 records (50 s and 99 s at 400 000), at 4 MB and
  11 MB. The time grows with the type's records; the peak does not. One
  thing still grows with them: what the engine holds of an open
  transaction, which on the memory engine is every put. The calls an
  embedding or a function computed outside the lake makes due on that
  append do not: the declaration owes one sweep over the type, read
  after the append a page of 64 records at a time, the writer released
  between pages (lakelands#609). A rebuild, or an open that catches up,
  commits inside a page of the log after such a declaration, so there
  too each record is computed once for each declaration. Such a fold of
  the log makes no call due and holds none: a rebuild of 100 000
  embedded writes of a 1 000-byte text peaks at 4 MB on SQLite, where it
  held every write's call and peaked at 163 MB before
  (`tests/recomputed.rs` in the SQLite engine, by hand;
  `docs/decisions/022-functions-are-declarations.md`, extended). A type
  declared again that computes nothing (its description changed, say,
  or a field that is not computed was added) costs one pass of the
  engine over its records at the commit, a page at a time: 1.3 to 2.1 s
  at 100 000 records and 3 MB whatever the type holds. A type with an
  embedding or a field of a function computed outside the lake is never
  such a type: the store walks its records at every declaration of it,
  whatever changed.
- **The lake chooses an order index from what is ordered by; a host's
  setting wins (lakelands#1029, lakelands#1131).** A page ordered by a
  field `sort_index.<type>` does not name sorts the type, on every page:
  0.6 s on SQLite and 1.0 s on PostgreSQL at 100 000 records, and far
  more for a deep page by offset. So the lake chooses: once a field was
  ordered by on `limits.order_after_pages` (3) whole-sorted pages within
  `limits.order_window_secs` (10 minutes), on a type of at least
  `limits.order_min_records` (2 000) live records with fewer than
  `limits.order_max_fields` (2) chosen fields, the writer's process builds
  its order index beside the log, in chunks of `limits.order_chunk`
  (1 000) records between writes, and pages ordered by it read their
  page from then on. Nothing is logged: a feed, a mirror and an export
  carry nothing of it, and a projection rebuilt from the log learns it
  again from use. A field unused for `limits.order_unused_secs` (7 days)
  is dropped. All of these are members of the lake's `limits` in its
  location.
  - **The switch** is `limits.choose_order_index`, on by default. Off,
    only what the host sets is indexed, as before 0.17.0.
  - **What it costs:** each chosen field adds an index entry to every
    write: a single upsert about 0–2 % on SQLite and about 20 % on
    PostgreSQL in this release's runs, a bulk ingest within the runs'
    spread on SQLite and up to about 40 % on PostgreSQL.
    `limits.order_max_fields` bounds it, and its default is 2, the cost
    of a lake that chooses by default: at a type's second field, one
    field's cost taken twice (not measured at two), a single upsert about
    0–4 % slower on SQLite and about 40–50 % on PostgreSQL. A host that
    raises the bound to 4 pays up to four times one field's cost (not
    measured at four): a single upsert about 0–8 % slower on SQLite and
    80–100 % on PostgreSQL, a bulk ingest up to about 90 % on SQLite
    (within the runs' spread at one field) and up to about 170 % on
    PostgreSQL. A host for whom the default is too much lowers the bound
    or turns the switch off. A build writes in chunks, and a write sent meanwhile waited at
    most 160 ms on SQLite and 320 ms on PostgreSQL at 100 000 records,
    in chunks of 10 000 (the size measured then; the default is
    `limits.order_chunk`, 1 000); a host's own setting builds the same way (below).
  - **A binary before 0.17.0 writing or rebuilding the lake** (it reads
    it: the format and the layout are the same) leaves the chosen
    fields' rows behind. No read takes them from then on, and the next
    open by a writer of 0.17.0 or later drops the lake's choice; a
    writer that took its lease back without an open keeps chosen fields
    no read takes until it opens the lake again.
  - **A host's own `sort_index.<type>` always wins.** Written, it takes
    the lake's choice for the fields it names away; the setting and the
    lake share the type's rows field by field, so the lake still chooses
    the type's other fields (`CHOSEN_ORDER_BESIDE_SORT_INDEX`);
    retired, it hands those fields back. A host that knows its orders
    names them, and may write the setting while the lake takes writes:
    the build runs in parts beside the writer, a part of
    `limits.order_chunk` records each its own turn in the queue, and no
    read looks at the rows until the last part has kept them
    (`docs/decisions/099-work-beside-the-writer-runs-in-parts.md`). The
    setting's write returns when the build is whole. What a write waited
    meanwhile, measured, is in "What a build costs the writes beside it"
    below.
  - **Told:** `describe_type` tells a holder of `schema` who reads the
    field what the lake chose, in `chosen`, and what it still sorts
    whole, in `sorted_whole`, with its pages and their time; `lakelands
    serve --mcp` prints a line when one grows. A reader-only process counts
    its pages for `sorted_whole` but builds nothing.
  See `docs/decisions/041-a-sorted-page-reads-its-page.md`.
- **A view that is read often may be kept.** A view's read walks its
  source: seconds at a hundred thousand records. The setting
  `view_kept.<type>` asks the fold to keep the view's records in the
  projection, and a read of the view then reads those, at the head and
  at every position from the setting on
  (`docs/decisions/049-a-view-the-fold-keeps.md`). What it costs and
  where it does not hold:
  - **Turning it on builds in parts beside the writer,** as an index does
    (`docs/decisions/099-work-beside-the-writer-runs-in-parts.md`): the
    view's records are kept part by part, writes to its sources go on, and
    reads compute the view until the last part has kept it
    (`describe_type` says `building`). A set or a trigger over a view in its
    build is refused as `view_building`. A write waits for at most the
    part in front of it and the writes queued ahead; the build is not
    instant: 99 s and 1 210 s on SQLite and 269 s and 7 657 s on
    PostgreSQL at 1 000 000 and 10 000 000 records, the longest write 0.6 to
    2.8 s on SQLite and 3.9 to 26.7 s on PostgreSQL ("What a build costs the
    writes beside it", below).
  - **Every write to a source puts one state more** for each group it
    touches in each kept view, for good. An append reads the state of
    the kept views that read a type it wrote, one read each, and of no
    other; a lake with no `view_kept.` setting reads none.
  - **The view is made again,** by the same walk, by a declaration of
    the view or of a source, by a declaration that computes a source's
    records again (a function they call, declared again with a change),
    by a migration that reaches a source's records, and by a write of a
    setting its expressions name. Declare and migrate as for any large
    type: in a quiet moment. After a declaration that computes records
    again the view is made once those records are put: a read as of a
    position in between computes.
  - **A read computes, as before,** when it names a valid time, when it
    is as of a position before the view was made, and while a group of
    the view is not exact for its reader: a measure that fails over it,
    or a member whose argument does not fold. `describe_type` then says
    `not_whole` with the number of such groups, to a principal the
    view's read would answer.
  - **A write that takes an extreme's holder away reads the next one**
    from the extreme's order, in its own append: one entry, whatever
    the group's size, and a batch more for each run of entries the same
    append ended ahead of it. For a view with a `min` or `max`, the fold
    keeps that order beside the kept records, an entry for each member
    of each extreme, and every write to a member puts its entry again
    where its value or group moves. Making the view writes one entry for
    each member of each extreme and holds about 270 bytes for each until
    it commits; making it again writes as many, and ending it deletes
    its order in one statement. On SQLite a `max` over 10⁶ members was
    made in 28 s at a peak of 549 MB more and ended in 7 s, and a
    declaration of a source, which does both in one event, holds the
    writer about 35 s: declare in a quiet moment.
  - **A reader with the `restricted` grant** reads the groups whose
    faces differ (a restricted record is a member of each) beside the
    engine's page of the others (lakelands#628): a page in key order
    holds its rows and those groups, a count is the engine's and those
    groups, and `get` reads its one record. For every other reader, and
    for that one while no group differs, the page and the count are the
    engine's alone. A page in another order reads the engine's page too
    where `sort_index.<view>` asks for an order index on that field,
    below; without it, it reads the whole view for every reader
    (lakelands#668). An aggregate other than a count and a pattern's
    start read every group a page of kept records at a time, holding a
    page, not the view (lakelands#731).
  - **A kept view is indexed by its setting:** `sort_index.<view>`
    names fields the view declares, and a page ordered by one of them
    reads its page (lakelands#668). At 100 000 groups a page of 10 by a
    measure took 0.2 ms on SQLite and 1 ms on PostgreSQL where it took
    about 400 and 500 ms and held some 465 MB without the index. Each
    write that changes a kept group writes its rows too: some 5 to 8 %
    more on an ingest. The setting's write builds the index in one pass,
    0.8 s and 3.9 s at that size. A view that computes has no records
    to index, so `describe_type` names no indexed field for it
    (lakelands#748).
  - **Not every view can be kept:** only counts, sums and averages of
    what is certainly a number, and a `min`, `max`, `first` or `last`
    ordered by a number or an instant, under any group fields the write
    fixes, or none (a view of readings by meter and hour, or by the
    hour alone). The setting's write is
    refused otherwise and says which measure. `describe_type` says for a
    view whether it is kept, and why not.
- **A view's measure lands in its field's kind, or the view is not
  read.** A measure whose value its field would not take written, a sum
  past ±(2^53 − 1) into `number` or an instant out of the years 0000 to
  9999, refuses every read of its view, a read of another group too,
  naming the view, the measure and the group. So the day a sum outgrows
  `number`, its view answers nothing until the measure is declared
  `decimal`, which answers its digits: declare a sum that can grow so
  as `decimal` from the start. A kept view with such a group says
  `not_whole` and is computed, and so refused. The refused range ends
  at 10^21: from there a number is written with an exponent and read
  as a double by everyone, so a value of that size lands as its nearest
  double, in a view's measure, a derived field and a verb's set alike,
  and is no longer exact to the unit.
- **A kept view is made to be read at the head.** The records of a
  view kept as its sources are written (the setting `view_kept.<view>`)
  are put again at every write to their group, and SQLite and
  PostgreSQL read them by statements of their own. At the head a page
  or a count reads the states in force and none before them, however
  often a group was written: with 10 000 writes to each of 20 groups, a
  page in 0.05 ms on SQLite and about 1 ms on PostgreSQL, where a stored
  type's statements take 120 ms and 45 to 60 ms. As of an earlier
  position such a read steps from group to group and seeks each one's
  state there. That pays where groups are written often (the same view
  in 0.1 ms and 1 to 2 ms, against 80 ms and 33 to 39 ms) and costs on
  PostgreSQL where they are written seldom: at about 20 writes a group a
  page of 1 000 takes 14 to 15 ms where a stored type's statement takes
  8, and a count 67 to 78 ms against 39 to 43; SQLite is faster at both
  positions. A read `as_of` an earlier position is the rare one of a
  kept view.
- **Every answer carries its position.** A host that records what an
  agent saw records the position, and reads `as_of` it later. See
  `docs/decisions/009-every-response-carries-its-position.md`.
- **Order by the stored field, not by a day count computed at the
  read.** `order_by` a field computed at the read is refused as
  `order_at_read`. A host that wants records ordered by
  `floor((today() - due_date) / 1d)` orders by `due_date` instead: for a
  computation that rises or falls with one stored field the order is the
  same, descending where the count falls as the field rises.

## What a market tick costs

`crates/lakelands-cli/examples/tick_bench.rs` measures a tick workload through
`lakelands serve --mcp` (build and flags in its header). A tick has `symbol`, `at`
(under an order index), `price`, `size` and `seq`, keyed by all three; 5 000 series
of uneven size (weight `1 / (rank + 1)^0.9`) get their ticks in time order. The
first 20 000 records are written by 16 callers, an `upsert` each (writes a second, p99
of a write); the rest by one caller in `ingest` calls of 1 000 (records a second, p99 of
a call). A roll-up is a kept view grouped by `[symbol, date_bucket(at, …)]` with
`count`, `sum`, `min`, `max`, `first` and `last`: one roll-up is the hour, three are
the minute, the hour and the day, each grouped by a derived `date_bucket` field of the
tick type. The trigger's guard reads `preceding(price, at, symbol)` against a constant
bound and never fires, and the `in_force` cells' guard reads the bound in force
for the tick's symbol instead and never fires either. It is judged on every
write. Bytes are per record: the log's
files, the projection's tables, and the projection's indexes (`dbstat`). Reads are of
the largest series, the median of five, raw (`where symbol and at >= …`, paged by 1 000)
and from the finest roll-up (last hour) and the hour roll-up (last day).

Machine: a 13th-generation Intel laptop-class CPU with 14 cores and 38 GB of
memory, a virtual block disk (the guest reports it as rotational; it sits on shared
host storage), Linux. It was shared with other builds, a model server and
other benchmark runs, so the one-minute load average was 2 to 24 (the last column
of the driver's row, start and end of a cell; it misses peaks inside a cell). PostgreSQL 18 ran in a
container on the same machine, reached over TCP without TLS. Most cells ran
once, not a median; the two-run ones are said so beside them. The driver is
`tick_bench` on this branch at `fc0da1b1` (unchanged since `3c6d7c75`, the
commit that added it), the release build that ran; `origin/develop`'s copy of
the driver has neither `--series-index` nor `--build`, and it reads the load
average from macOS's `load averages:`, so it reads NaN on Linux. Run to run,
the same cell spread by up to 46% in writes a second and up to 58% in ingest
(the three-roll-up SQLite cell with no trigger ran twice: 298 and 339 writes a
second, 326 and 486 records a second, the second 49% more in ingest, and the
table has the second, whose bytes could be read; the series pair below ran each
setting twice, 401 and 587 writes a second without and 1 638 and 2 586 records
a second with, 46% and 58% again). Treat a difference under 58%, the wider of
the two measures, as none.
Reads of the day come from the day roll-up with three roll-ups and from the hour
roll-up with one. With a guard, the run first writes one tick far above its
series' last price and stops unless the outcome names the guard as fired. The
bytes a record of a PostgreSQL lake come from `pg_table_size` and
`pg_indexes_size`; the `preceding` cell with three roll-ups reads 4 948 bytes of
projection against 7 646 without a trigger, which the same data cannot explain, so
read PostgreSQL's projection bytes as good to a third (table bloat at the moment
of reading).

Cut, and why. Of the matrix of roll-ups 0, 1, 3 × triggers none, `preceding`,
`in_force` × two engines × two sizes, 18 cells ran. PostgreSQL at 1 000 000
records with three roll-ups runs 41 to 187 records a second, so a cell took 1.5
to 6.5 hours; PostgreSQL's `in_force` with three roll-ups and all its one-roll-up
cells, and every cell with a roll-up at 10 000 000 records on either engine, were
not started: at the rates below a three-roll-up cell at 10 000 000 would take 6 to
67 hours. PostgreSQL at 10 000 000 ran with no roll-up and no trigger only; SQLite at
10 000 000 ran the three no-roll-up cells. These cells are cut for time, and the
issue stays open for them if a host needs them.

SQLite and PostgreSQL, one table (`ingest` is one caller in calls of 1 000;
`writes/s` is 16 callers, an `upsert` each; reads are of the largest series, the
median of five):

| engine | records | roll-ups | trigger | writes/s | p99 ms | ingest rec/s | p99 ms a call | log B/rec | proj. B/rec | index B/rec | raw hour ms | raw day ms | roll-up hour / day ms |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| sqlite | 1 000 000 | 0 | none | 1156 | 97.3 | 4297 | 518.9 | 73 | 664 | 260 | 164.6 | 2043.5 | - |
| sqlite | 1 000 000 | 0 | preceding | 793 | 34.5 | 1268 | 1003.5 | 73 | 663 | 260 | 149.3 | 1997.4 | - |
| sqlite | 1 000 000 | 0 | in_force | 1127 | 35.5 | 3058 | 677.5 | 74 | 669 | 264 | 156.2 | 2042.6 | - |
| sqlite | 1 000 000 | 1 | none | 599 | 149.1 | 1075 | 1304.6 | 73 | 2199 | 273 | 159.4 | 2101.4 | 0.5 / 0.7 |
| sqlite | 1 000 000 | 1 | preceding | 485 | 105.1 | 653 | 2151.0 | 73 | 2198 | 273 | 152.7 | 2028.1 | 0.6 / 0.8 |
| sqlite | 1 000 000 | 1 | in_force | 562 | 87.9 | 983 | 1405.0 | 74 | 2206 | 277 | 160.8 | 2029.8 | 0.4 / 0.5 |
| sqlite | 1 000 000 | 3 | none | 339 | 264.5 | 486 | 2673.9 | 73 | 5426 | 361 | 138.9 | 1903.3 | 2.1 / 0.5 |
| sqlite | 1 000 000 | 3 | preceding | 337 | 201.6 | 348 | 5096.2 | 73 | 5426 | 360 | 161.0 | 1993.4 | 2.4 / 0.5 |
| sqlite | 1 000 000 | 3 | in_force | 365 | 146.0 | 465 | 4255.3 | 74 | 5426 | 365 | 154.6 | 1990.0 | 2.2 / 0.3 |
| postgres | 1 000 000 | 0 | none | 712 | 42.2 | 2958 | 1373.5 | 170 | 790 | 994 | 425.4 | 4131.8 | - |
| postgres | 1 000 000 | 0 | preceding | 197 | 421.3 | 152 | 12067.8 | 170 | 790 | 993 | 469.4 | 4015.1 | - |
| postgres | 1 000 000 | 0 | in_force | 318 | 73.1 | 582 | 3165.0 | 172 | 800 | 1004 | 348.4 | 3999.3 | - |
| postgres | 1 000 000 | 3 | none | 141 | 603.6 | 187 | 13798.8 | 170 | 7646 | 5242 | 604.6 | 14148.6 | 2.9 / 1.1 |
| postgres | 1 000 000 | 3 | preceding | 153 | 395.0 | 41 | 74130.6 | 170 | 4948 | 4774 | 590.0 | 9868.9 | 2.6 / 0.9 |
| sqlite | 10 000 000 | 0 | none | 909 | 29.4 | 3930 | 558.7 | 65 | 586 | 266 | 153.2 | 3636.3 | - |
| sqlite | 10 000 000 | 0 | preceding | 1091 | 28.1 | 564 | 8380.5 | 65 | 586 | 266 | 283.4 | 5603.7 | - |
| sqlite | 10 000 000 | 0 | in_force | 467 | 81.6 | 1944 | 1512.1 | 65 | 586 | 267 | 259.4 | 7671.2 | - |
| postgres | 10 000 000 | 0 | none | 333 | 133.7 | 1545 | 3024.0 | 159 | 798 | 1067 | 413.7 | 8133.0 | - |

What the numbers say:

- **A roll-up's fold dominates a write, on both engines.** On SQLite at 1 000 000
  records ingest falls from 4 297 records a second with none to 1 075 with one
  and 486 with three; single writes from 1 156 to 599 and 339. On PostgreSQL
  with three roll-ups ingest is 187 records a second and single writes 141 (p99
  604 ms), against 2 958 and 712 with none.
- **The log is not where the bytes go.** A record's log is 65 to 74 bytes on SQLite and 159 to
  172 on PostgreSQL; three roll-ups keep 5.8 KB (SQLite) and 10 to 13 KB (PostgreSQL) of
  projection and indexes a record, so the log is 1% to 3% of them.
- **A trigger's guard costs a write, and PostgreSQL pays far more than SQLite.**
  Against no trigger at 1 000 000 records with no roll-up: `preceding` takes ingest from 4 297 to 1 268
  records a second (−70%) and single writes from 1 156 to 793 on SQLite, and
  from 2 958 to 152 (−95%) and 712 to 197 (−72%) on PostgreSQL; SQLite's
  singles (793 against 1 156) are within the spread. `in_force` with four
  bounds a symbol takes ingest to 582 (−80%) and singles to 318 (−55%, within
  the spread) on PostgreSQL; on SQLite its ingest (3 058, −29%) and singles
  (1 127) are both within the spread. With one roll-up the guards' cost is
  within the spread too (`in_force` −9% ingest, −6% singles on SQLite); with
  three they are not separable from it, the fold being
  the whole write. At 10 000 000 records with no roll-up, SQLite's `preceding` takes ingest from
  3 930 to 564 (−86%) and `in_force` to 1 944 (−51%, within the spread), and the single writes of
  `preceding` (1 091) were not slower than none (909), at a load of 2 for the
  first and up to 24 for the last cell of `in_force`; these are single runs at
  a varying load, so a guard price that grows with the series (a symbol of 716 000 ticks
  against 72 000 at 1 000 000) is a reading of them, not a settled fact.
- **Reading a busy series' last hour raw takes 150 ms on SQLite and 350 to 600 ms
  on PostgreSQL at 1 000 000 records; its last day 2 s and 4 to 14 s;** from a roll-up
  under 3 ms. At 10 000 000 the raw day (124 000 ticks) takes 3.6 to 7.7 s on SQLite and 8.1 s on PostgreSQL.
- **Rates fall with the size of the lake on PostgreSQL** (no roll-up, no trigger):
  2 958 records a second at 1 000 000, 1 545 at 10 000 000, p99 of a call 1.4 s
  and 3.0 s; SQLite holds (4 297 and 3 930).

Which of lakelands#1516 and lakelands#1524 this workload needs: lakelands#1516
(append and fold side by side). The time goes to the fold, not to the append: with
no roll-up SQLite takes 4 300 records a second and with three 490, on the same log; and
PostgreSQL with three roll-ups takes 187, where the log is 1% of the bytes.
lakelands#1524 (sealed segments on other storage, and their compression) acts on
the log, which is 1% to 3% of the bytes here at any size measured, so these numbers
give it no need. How much lakelands#1516 would buy is not measured. A host
that keeps a roll-up per tick-rate series on PostgreSQL should size for the
fold's rate above, not the append's.

### A trigger that pairs a record in force

`--triggers in_force` declares a type `bound` (keyed by `symbol` and `from`, with `hi`)
and the trigger `price > in_force(bound.hi, bound.from <= at, bound.symbol = symbol)`,
with `--bounds` bounds a symbol (4 here) written before the feed. Every write reads
its symbol's partition once, so the cell is K = 4. What it adds to a write is in the
table above, against no trigger and against `preceding` with a constant bound: on
SQLite with no roll-up both ingest (29% lower) and single writes stay within the
spread; on PostgreSQL ingest falls 80%, outside it, and single writes 55%, inside it. The guard fires on a tick far above
its bound (the run stops unless the outcome names it). The other figures of the cost of a
partition, which the cell does not measure, are
reckoned in `docs/decisions/100-a-guard-may-read-the-record-in-force.md`: a read costs
5 to 7 µs a record of the partition with no order index, about 1 µs with `sort_index`
up to 4 096, and one seek with `series_index` on the series field and the order field,
for which a read of the partition's size is not paid (the conformance row hands the
engine at most two rows for a symbol of 40 bounds). A host with partitions of
hundreds of bounds, or a feed of many writes a second, declares `sort_index` or
`series_index` on `bound` first.
A writer with no read on `bound` fires nothing and is told nothing: its guard reads
null, reads no row of the type, and the write goes through.

### What the series pair adds to a write

`series_index.<type>` (`[["symbol", "at"]]`; `docs/decisions/097-a-read-in-a-window-walks-its-window.md`)
keeps an order index within each symbol. The lake keeps
the pair on its own for a trigger that reads `preceding`, `highest` or `lowest` (097 §The
pairs a trigger keeps); the setting is for any other read, and a list in it stands instead
of the triggers' pairs. On SQLite it was measured at a median 8.9 µs a
write at 100 000 records (16.2 → 28.2 µs; `docs/settings.md`). On PostgreSQL the same
tick cell (1 000 000 records, no roll-up, no trigger, `tick_bench --series-index`), two
runs each, in turn, at a load of 3 to 12:

| setting | writes/s | p99 ms | ingest rec/s | p99 ms a call of 1000 | proj. B/rec | index B/rec | raw hour / day read ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| without, run 1 | 587 | 43.4 | 2 480 | 1 753 | 790 | 994 | 531 / 5 862 |
| with, run 1 | 466 | 44.6 | 1 638 | 2 443 | 899 | 1 330 | 175 / 2 517 |
| without, run 2 | 401 | 79.1 | 2 142 | 1 801 | 790 | 994 | 452 / 3 828 |
| with, run 2 | 607 | 49.7 | 2 586 | 1 650 | 899 | 1 330 | 109 / 1 573 |

The runs of one setting differ by more than the two settings do (single writes 401 to
587 without, 466 to 607 with; ingest 2 142 to 2 480 and 1 638 to 2 586), so the
pair's cost to a write on PostgreSQL is not separable from the spread at this
load: the means are 494 and 537 writes a second and 2 311 and 2 112 records a second,
that is +9% in writes and −9% in ingest with the setting, the wrong sign for a cost in one of them. What is measured is the space: 109
bytes of projection and 336 of index more a record (+445 bytes, +25% of the
1 784 a record kept without), and the reads: an hour of the largest series fell from
531 and 452 ms to 175 and 109 (3 to 4 times), and its day from 5 862 and 3 828 ms
to 2 517 and 1 573 (2.3 to 2.4 times). `docs/settings.md` reckons 11% for an order field on PostgreSQL; this run could not tell
the pair from none, nor from that.

## What a build costs the writes beside it

Writing `sort_index.<type>`, `lookup_index.<type>` or `view_kept.<type>` on a type that
holds records builds in parts beside the writer (`docs/decisions/099-work-beside-the-writer-runs-in-parts.md`,
R7 to R9): a part is `limits.order_chunk` records (1 000 by default), each part its own
turn in the writer's queue, so **a write waits for the part in front of it, and for the
writes queued ahead of it, and for no more than that**. The bound is therefore the cost of
one part plus the queue, not the length of the whole build. Measured with `tick_bench --build`:
the tick type and its hour view are filled with N ticks, and then each setting is
written, one after the other, while 16 callers keep upserting ticks; the build's wall time runs
until `describe_type` no longer says `building`, and each write's wait is its call's time (so
it includes the queue of the 16 callers). Same machine, load and release as
above; one run each.

| engine | records | build | build wall | writes/s beside | p50 ms | p99 ms | p100 ms |
|---|---:|---|---:|---:|---:|---:|---:|
| sqlite | 1 000 000 | none (20 s) | - | 965 | 13.6 | 70.8 | 682 |
| sqlite | 1 000 000 | `sort_index` on `at` | 50 s | 329 | 29.2 | 481 | 2 197 |
| sqlite | 1 000 000 | `view_kept` on the hour view | 99 s | 169 | 67.6 | 469 | 631 |
| sqlite | 1 000 000 | `lookup_index` on `price` | not ended in 2.5 h | - | - | - | - |
| sqlite | 10 000 000 | none (20 s) | - | 630 | 18.4 | 204 | 306 |
| sqlite | 10 000 000 | `sort_index` on `at` | 809 s | 200 | 47.6 | 559 | 2 376 |
| sqlite | 10 000 000 | `view_kept` on the hour view | 1 210 s | 136 | 66.7 | 648 | 2 755 |
| postgres | 1 000 000 | none (20 s) | - | 516 | 25.5 | 221 | 915 |
| postgres | 1 000 000 | `sort_index` on `at` | 92 s | 178 | 65.9 | 538 | 1 760 |
| postgres | 1 000 000 | `view_kept` on the hour view | 269 s | 62 | 146.6 | 1 871 | 3 883 |
| postgres | 10 000 000 | none (20 s) | - | 252 | 56.9 | 119 | 1 299 |
| postgres | 10 000 000 | `sort_index` on `at` | 1 870 s | 86 | 142.8 | 844 | 7 106 |
| postgres | 10 000 000 | `view_kept` on the hour view | 7 657 s | 21 | 408.9 | 6 925 | 26 712 |

No write was refused. What this says:

- **Writes go on, at a share of the rate.** During a `sort_index` build the 16 callers
  took 34% (SQLite) to 35% (PostgreSQL) of their quiet rate at 1 000 000 records and 32%
  and 34% at 10 000 000; during a `view_kept` build 18% and 12% at 1 000 000 and 22% and 8% at
  10 000 000. The build and the callers share the writer.
- **The longest wait is a part and a queue, and it grows with the type.** On SQLite the longest
  wait was 2.2 s (`sort_index`) and 0.6 s (`view_kept`) at 1 000 000 records and 2.4 s and
  2.8 s at 10 000 000, against 0.7 s and 0.3 s with no build; p99 was 0.5 to 0.65 s.
  On PostgreSQL 1.8 s and 3.9 s at 1 000 000 and 7.1 s and 26.7 s at 10 000 000
  (p99 0.5 s and 1.9 s, then 0.8 s and 6.9 s), against 0.9 s and 1.3 s with no build. A part is
  1 000 records, so the part alone is far below these: the wait is mostly the
  queue of 15 other callers behind the build's turns; on PostgreSQL's kept build the
  part's own cost adds to it.
- **Stated bound.** At 16 callers, the longest wait measured was about 3 s on SQLite at 10 000 000
  records for either build, and 7 s (`sort_index`) or 27 s (`view_kept`) on PostgreSQL;
  its p99 stays under 1 s except the PostgreSQL kept build (1.9 s at 1 000 000, 6.9 s at 10 000 000).
  The build walls, of the builds that ended (50 s to 1 210 s on SQLite, 92 s to 7 657 s on
  PostgreSQL), include the
  16 callers taking most of the writer; they are not the time a build would take alone, and
  no run of the earlier path, the whole build in one append, was made at these sizes, so
  nothing here compares the two.
- **`lookup_index` is the exception, and a finding.** On SQLite its build did not end in
  2 h 30 min at 1 000 000 records (one core of the server at 95%, the 16 callers writing on). At smaller
  types, on 4 callers, it took 53 s at 30 000 records and 125 s at 60 000 (writes waited up to
  3.7 s) — more than linear — and on PostgreSQL 2.9 s at 30 000 records. It was not run on PostgreSQL
  at 1 000 000 and was cut at 10 000 000 on both engines. A host that adds a
  `lookup_index.<type>` to a large type on SQLite should not, until lakelands#1760 is settled.

## Building declarations in Rust

A host that builds declarations or reads descriptions through
`lakelands-api` keeps compiling when a later release adds a member to
them:

- **Build with the constructors or with `..Default::default()`.** For
  example, `FieldDecl { searchable: true, ..FieldDecl::of("note",
  StorageKind::Text) }`, `TypeDecl { fields, ..TypeDecl::named("invoice") }`,
  `RelationDecl::to("partner", "partner")`, and `SearchMode::lexical(text)`,
  `::vector` and `::hybrid` (0.9.0 added `weight` and `also` to a vector
  search and `weight` and `text_weight` to a hybrid one, and 0.16.0
  `model` to both and to a vector term, and to `Axis`, and 0.17.0
  `text_fields` to a lexical and a hybrid one, and 0.42.0
  `prefix_last` to a lexical one; a mode built by
  its constructor leaves them out, and a `VectorTerm` written as a
  struct literal names `model`). `TypeDecl`, `FieldDecl`, `RelationDecl`,
  `TypeDescription`, `FieldDescription`, `LakeDescription` and
  `TypeLifecycle` all implement `Default`. A name left at its default is
  empty, and the store refuses it at declare. A field's kind defaults to
  text.
- **Read descriptions with `..`.** A pattern such as
  `TypeDescription { name, fields, .. }` names only what it uses.
- **Expect closed enums to grow.** `Refusal`, `Projection` and
  `ProposedWrite` are closed on purpose
  (`docs/decisions/015-errors-are-a-closed-set-writes-answer-an-outcome.md`).
  A release that adds a case names it in its notes, under "Changes a host
  must make", with every other change a host's code has to follow.
  `crates/lakelands-api/tests/host_builds.rs` is the host's view, kept
  compiling.
