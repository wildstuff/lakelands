/* WARNING: Script requires that SQLITE_DBCONFIG_DEFENSIVE be disabled */
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE meta (
    k TEXT PRIMARY KEY,
    v INTEGER NOT NULL
);
INSERT INTO meta VALUES('layout',12);
INSERT INTO meta VALUES('text_stats',5);
INSERT INTO meta VALUES('folded',5);
CREATE TABLE declarations (
    ident TEXT NOT NULL, since INTEGER NOT NULL, until INTEGER,
    state TEXT NOT NULL,
    PRIMARY KEY (ident, since)
);
INSERT INTO declarations VALUES('type sys.setting',2,NULL,'{"declaration":{"declare":"type","name":"sys.setting","key":["key"],"fields":[{"name":"key","type":{"kind":"text"},"required":true,"authority":"authored","on_input_change":"keep","sensitive":false,"searchable":false},{"name":"value","type":{"kind":"json"},"required":true,"authority":"authored","on_input_change":"keep","sensitive":false,"searchable":false},{"name":"group","type":{"kind":"text"},"required":false,"authority":"authored","on_input_change":"keep","sensitive":false,"searchable":false},{"name":"periods","type":{"kind":"json"},"required":false,"authority":"authored","on_input_change":"keep","sensitive":false,"searchable":false}],"field_meta":true,"description":"One named setting of the lake: `setting(''key'')` reads its value."},"version":1,"schema_hash":"1a8ca369d05f9069c2bf012a9c378c35690653c3bc6728ea13704d4b0bd31239","since":2}');
INSERT INTO declarations VALUES('type sys.aging_rule',3,NULL,'{"declaration":{"declare":"type","name":"sys.aging_rule","key":["name"],"fields":[{"name":"name","type":{"kind":"text"},"required":true,"authority":"authored","on_input_change":"keep","sensitive":false,"searchable":false},{"name":"on","type":{"kind":"text"},"required":true,"authority":"authored","on_input_change":"keep","sensitive":false,"searchable":false},{"name":"field","type":{"kind":"text"},"required":true,"authority":"authored","on_input_change":"keep","sensitive":false,"searchable":false},{"name":"from","type":{"kind":"json"},"required":true,"authority":"authored","on_input_change":"keep","sensitive":false,"searchable":false},{"name":"to","type":{"kind":"json"},"required":true,"authority":"authored","on_input_change":"keep","sensitive":false,"searchable":false},{"name":"when","type":{"kind":"text"},"required":true,"authority":"authored","on_input_change":"keep","sensitive":false,"searchable":false},{"name":"description","type":{"kind":"text"},"required":false,"authority":"authored","on_input_change":"keep","sensitive":false,"searchable":false}],"field_meta":true,"description":"One aging rule: on a date, move `field` of every record of `on` from `from` to `to` when `when` holds."},"version":1,"schema_hash":"9db5e7a2e8b28a1714f7ef20a8e795b823134697865bf055cfdbc7d703100211","since":3}');
INSERT INTO declarations VALUES('type note',4,NULL,'{"declaration":{"declare":"type","name":"note","fields":[{"name":"title","type":{"kind":"text"},"required":false,"authority":"source","on_input_change":"keep","sensitive":false,"searchable":false,"erasable":true}],"field_meta":true},"version":1,"schema_hash":"0b094056bdea71c0949fa47242ef210254ca55c73d6464f6cd48b55ab1e6b57b","since":4}');
CREATE TABLE keys (
    ty TEXT NOT NULL, key TEXT NOT NULL, id INTEGER NOT NULL,
    PRIMARY KEY (ty, key)
) WITHOUT ROWID;
INSERT INTO keys VALUES('note','a',1);
CREATE TABLE records (
    ty TEXT NOT NULL, id INTEGER NOT NULL, since INTEGER NOT NULL, until INTEGER,
    flags INTEGER NOT NULL, state TEXT NOT NULL,
    PRIMARY KEY (id, since)
);
INSERT INTO records VALUES('note',1,5,NULL,0,'{"version":1,"fields":{"title":"kept"},"base":{"known_at":"2026-12-25T22:09:20.188997Z","origin":"source","source":"crm","writer":"human:owner"},"made":5}');
CREATE TABLE view_order (
    name TEXT NOT NULL, key TEXT NOT NULL, entry BLOB NOT NULL,
    PRIMARY KEY (name, key)
) WITHOUT ROWID;
CREATE TABLE proposals (
    id TEXT NOT NULL, since INTEGER NOT NULL, until INTEGER,
    state TEXT NOT NULL,
    PRIMARY KEY (id, since)
);
CREATE TABLE quarantined (
    source TEXT NOT NULL, delivery TEXT NOT NULL, ix INTEGER NOT NULL,
    since INTEGER NOT NULL, until INTEGER,
    state TEXT NOT NULL,
    PRIMARY KEY (source, delivery, ix, since)
);
CREATE TABLE members (
    object_set TEXT NOT NULL, ty TEXT NOT NULL, key TEXT NOT NULL,
    since INTEGER NOT NULL, until INTEGER,
    state INTEGER NOT NULL,
    PRIMARY KEY (object_set, ty, key, since)
);
CREATE TABLE outputs (
    seam TEXT NOT NULL, input TEXT NOT NULL, since INTEGER NOT NULL, until INTEGER,
    state TEXT NOT NULL,
    PRIMARY KEY (seam, input, since)
);
INSERT INTO outputs VALUES('sys:sealed','5be9323f8c17f3fd94f0a408302094ae11b4c9b9082b3f259f1f39c5b950d568',5,NULL,'[["1c873020dca52b9eadcd58339e0232ce",5,1798236560188997]]');
INSERT INTO outputs VALUES('sys:sealed','107fcb78883107ab2d4a9a86d67e872cb940988ec0829cfbd1f4bc6ef6f3ba12',5,NULL,'["crm"]');
CREATE TABLE applied (
    id BLOB PRIMARY KEY,
    at INTEGER NOT NULL
) WITHOUT ROWID;
INSERT INTO applied VALUES(x'3d23e4b3eefa933bf5bf45287843dffe',2);
INSERT INTO applied VALUES(x'8df56ec4b2475f7fe88873074ce3cdd0',4);
INSERT INTO applied VALUES(x'be047ca413cdde6ed10aee5657a4c21f',3);
INSERT INTO applied VALUES(x'c98294811d0b4698a52cdebcbd59bf78',1);
INSERT INTO applied VALUES(x'e7f616f9be69230728d4cdb673238b7b',5);
INSERT INTO applied VALUES(x'e80de67a6bf697cf86c351ec54dd3eec',0);
CREATE TABLE routes (
    at INTEGER NOT NULL, kind INTEGER NOT NULL, ty INTEGER, key INTEGER, source INTEGER
);
INSERT INTO routes VALUES(0,1,NULL,NULL,NULL);
INSERT INTO routes VALUES(1,3,NULL,NULL,NULL);
INSERT INTO routes VALUES(2,4,1,NULL,NULL);
INSERT INTO routes VALUES(3,4,2,NULL,NULL);
INSERT INTO routes VALUES(4,4,3,NULL,NULL);
INSERT INTO routes VALUES(5,8,3,1,4);
CREATE TABLE names (
    id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE
);
INSERT INTO names VALUES(1,'sys.setting');
INSERT INTO names VALUES(2,'sys.aging_rule');
INSERT INTO names VALUES(3,'note');
INSERT INTO names VALUES(4,'crm');
CREATE TABLE bases (
    id INTEGER PRIMARY KEY, block TEXT NOT NULL UNIQUE
);
CREATE TABLE text_index (
    ty TEXT NOT NULL, field TEXT NOT NULL, value TEXT NOT NULL, key TEXT NOT NULL,
    PRIMARY KEY (ty, field, value, key)
) WITHOUT ROWID;
CREATE TABLE lookup_fields (
    ty TEXT NOT NULL, field TEXT NOT NULL, PRIMARY KEY (ty, field)
) WITHOUT ROWID;
CREATE TABLE edges (
    src_ty TEXT NOT NULL, src_key TEXT NOT NULL, relation TEXT NOT NULL,
    dst_ty TEXT NOT NULL, dst_key TEXT NOT NULL
);
CREATE TABLE sort_index (
    ty TEXT NOT NULL, field TEXT NOT NULL, key TEXT NOT NULL, sort_key BLOB NOT NULL,
    PRIMARY KEY (ty, key, field)
) WITHOUT ROWID;
CREATE TABLE search_rows (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ty TEXT NOT NULL, key TEXT NOT NULL,
    UNIQUE (ty, key)
);
PRAGMA writable_schema=ON;
INSERT INTO sqlite_schema(type,name,tbl_name,rootpage,sql)VALUES('table','full_text','full_text',0,'CREATE VIRTUAL TABLE full_text USING fts5(
    tokens, tokenize = ''ascii''
)');
CREATE TABLE IF NOT EXISTS 'full_text_data'(id INTEGER PRIMARY KEY, block BLOB);
INSERT INTO full_text_data VALUES(1,x'');
INSERT INTO full_text_data VALUES(10,x'00000001000000');
CREATE TABLE IF NOT EXISTS 'full_text_idx'(segid, term, pgno, PRIMARY KEY(segid, term)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS 'full_text_content'(id INTEGER PRIMARY KEY, c0);
CREATE TABLE IF NOT EXISTS 'full_text_docsize'(id INTEGER PRIMARY KEY, sz BLOB);
CREATE TABLE IF NOT EXISTS 'full_text_config'(k PRIMARY KEY, v) WITHOUT ROWID;
INSERT INTO full_text_config VALUES('secure-delete',1);
INSERT INTO full_text_config VALUES('version',4);
CREATE TABLE vectors (
    ty TEXT NOT NULL, key TEXT NOT NULL, field TEXT NOT NULL,
    since INTEGER NOT NULL, until INTEGER, single INTEGER NOT NULL, data BLOB NOT NULL,
    PRIMARY KEY (ty, key, field, since)
);
CREATE TABLE text_stats (
    ty TEXT NOT NULL, field TEXT NOT NULL, held INTEGER NOT NULL,
    records INTEGER NOT NULL, tokens INTEGER NOT NULL,
    PRIMARY KEY (ty, field, held)
) WITHOUT ROWID;
CREATE TABLE text_lengths (
    ty TEXT NOT NULL, key TEXT NOT NULL, field TEXT NOT NULL,
    held INTEGER NOT NULL, tokens INTEGER NOT NULL,
    PRIMARY KEY (ty, key, field)
) WITHOUT ROWID;
CREATE TABLE thinned_types (
    ty TEXT NOT NULL, "by" TEXT NOT NULL, "before" INTEGER NOT NULL,
    at INTEGER NOT NULL, through INTEGER NOT NULL, gone INTEGER NOT NULL,
    PRIMARY KEY (ty, "by", "before")
) WITHOUT ROWID;
CREATE TABLE thinned (
    ty TEXT NOT NULL, key TEXT NOT NULL, "before" INTEGER NOT NULL, at INTEGER NOT NULL,
    PRIMARY KEY (ty, key)
) WITHOUT ROWID;
CREATE UNIQUE INDEX keys_id ON keys (id);
CREATE INDEX records_at ON records (ty, until, id);
CREATE INDEX declarations_until ON declarations (until);
CREATE INDEX records_since ON records (ty, since);
CREATE INDEX proposals_newest ON proposals (json_extract(state, '$.position'));
CREATE INDEX quarantined_at ON quarantined
    (json_extract(state, '$.type'), json_extract(state, '$.key'), until);
CREATE INDEX routes_kind ON routes (kind, at);
CREATE INDEX routes_ty ON routes (ty, at);
CREATE INDEX routes_key ON routes (key, at);
CREATE INDEX routes_source ON routes (source, at);
CREATE INDEX edges_src ON edges (src_ty, src_key);
CREATE INDEX edges_dst ON edges (dst_ty, dst_key);
CREATE INDEX sort_index_asc ON sort_index (ty, field, sort_key, key);
CREATE INDEX vectors_head ON vectors (ty, field, key) WHERE until IS NULL;
PRAGMA writable_schema=OFF;
COMMIT;
