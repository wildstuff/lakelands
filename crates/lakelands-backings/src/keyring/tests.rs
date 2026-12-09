use lakelands_api::error::{Case, Situation};
use lakelands_api::id::KeyId;
use lakelands_api::seam::KeyStore;
use lakelands_api::{Error, LakeId, SourceId};

use super::FileKeyring;

/// Whether `bytes` hold `key` anywhere.
fn holds(bytes: &[u8], key: &[u8]) -> bool {
    bytes.windows(key.len()).any(|w| w == key)
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lakelands-keyring-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A key made is given back under its version, by another keyring over
/// the same directory too, and a second version is given beside it.
#[test]
fn a_key_is_kept_by_version_across_keyrings() {
    let dir = scratch("kept");
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    let ring = FileKeyring::new(&dir);
    assert!(ring.destroys_versions());
    assert!(ring.ids(&lake, &crm).unwrap().is_empty());
    let one = ring.create(&lake, &crm).unwrap();
    let key = ring.key(&lake, &crm, &one).unwrap().unwrap();
    let again = FileKeyring::new(&dir);
    assert_eq!(again.key(&lake, &crm, &one).unwrap().unwrap().0, key.0);
    let two = again.create(&lake, &crm).unwrap();
    assert_eq!(again.ids(&lake, &crm).unwrap(), [one.clone(), two.clone()]);
    let random = |id: &lakelands_api::id::KeyId| {
        id.as_str().len() == 32 && id.as_str().bytes().all(|b| b.is_ascii_hexdigit())
    };
    assert!(random(&one) && random(&two) && one != two, "{one} {two}");
    assert_ne!(again.key(&lake, &crm, &two).unwrap().unwrap().0, key.0);
    let other = SourceId::from("erp");
    assert!(again.ids(&lake, &other).unwrap().is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(dir.join("orders.keys.db"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "the file is its owner's alone");
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "and so is the directory it made");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A destroyed source's keys are gone, from another keyring over the same
/// directory too, and it is never given a key again.
#[test]
fn a_destroyed_source_has_no_key_and_gets_none() {
    let dir = scratch("destroyed");
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    let ring = FileKeyring::new(&dir);
    let one = ring.create(&lake, &crm).unwrap();
    let key = ring.key(&lake, &crm, &one).unwrap().unwrap().0;
    ring.destroy(&lake, &crm).unwrap();
    let again = FileKeyring::new(&dir);
    assert!(again.key(&lake, &crm, &one).unwrap().is_none());
    assert!(again.ids(&lake, &crm).unwrap().is_empty());
    let refused = again.create(&lake, &crm);
    let destroyed = |e: &Error| {
        matches!(e, Error::Refused { reason: lakelands_api::Refusal::Invalid(said), .. }
            if matches!(&said.case, Case::KeyDestroyed { source } if source == "crm"))
    };
    assert!(refused.as_ref().is_err_and(destroyed), "{refused:?}");
    let file = std::fs::read(dir.join("orders.keys.db")).unwrap();
    assert!(
        !holds(&file, &key),
        "the destroyed key is gone from the file"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A key file as a lake of format 23 holds one is read by this keyring
/// as it is: `crm`'s version and `hr`'s key apart are given, and `web`,
/// which is destroyed, gives none. A change to the file's form that would
/// no longer read it turns this red.
#[test]
fn a_key_file_is_read_as_written() {
    let dir = scratch("as-written");
    std::fs::create_dir_all(&dir).unwrap();
    let (version, apart) = ("11".repeat(16), "22".repeat(16));
    let (held, held_apart) = ("ab".repeat(32), "cd".repeat(32));
    let file = serde_json::json!({"sources": {
        "crm": {"keys": [[version, held]]},
        "hr": {"keys": [], "apart": [[apart, held_apart]]},
        "web": {"keys": [], "destroyed": true},
    }});
    std::fs::write(dir.join("kept.keys.json"), file.to_string()).unwrap();
    let (ring, lake) = (FileKeyring::new(&dir), LakeId::from("kept"));
    let (crm, hr, web) = (
        SourceId::from("crm"),
        SourceId::from("hr"),
        SourceId::from("web"),
    );
    let key = ring.key(&lake, &crm, &version.as_str().into()).unwrap();
    assert_eq!(key.unwrap().0, [0xab; 32]);
    let key = ring.key(&lake, &hr, &apart.as_str().into()).unwrap();
    assert_eq!(key.unwrap().0, [0xcd; 32]);
    assert!(
        ring.key(&lake, &web, &version.as_str().into())
            .unwrap()
            .is_none()
    );
    assert!(ring.ids(&lake, &web).unwrap().is_empty());
    assert!(!dir.join("kept.keys.json").exists(), "the move removes it");
    let again = FileKeyring::new(&dir);
    let key = again.key(&lake, &crm, &version.as_str().into()).unwrap();
    assert_eq!(key.unwrap().0, [0xab; 32], "read from the database");
    let refused = again.create(&lake, &web).unwrap_err();
    let destroyed = matches!(
        refused.case().map(|s| &s.case),
        Some(Case::KeyDestroyed { .. })
    );
    assert!(destroyed, "a destroyed source is moved as one: {refused}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A key file of the wrong shape is refused in words that name the form and
/// never the value it held: a misfiled key reaches no error, and a version
/// written as a sequence is told its members are named, not given by
/// position.
#[test]
fn a_key_file_of_the_wrong_shape_names_the_form_and_not_the_key() {
    let dir = scratch("wrong-shape");
    std::fs::create_dir_all(&dir).unwrap();
    let held = "ab".repeat(32);
    let lake = LakeId::from("kept");
    let crm = SourceId::from("crm");
    std::fs::write(
        dir.join("kept.keys.json"),
        format!(r#"{{"sources": "{held}"}}"#),
    )
    .unwrap();
    let said = FileKeyring::new(&dir)
        .ids(&lake, &crm)
        .unwrap_err()
        .to_string();
    assert!(said.contains("not of the expected shape"), "{said}");
    assert!(!said.contains(&held), "{said}");
    std::fs::write(
        dir.join("kept.keys.json"),
        format!(r#"{{"sources": {{"crm": [["{held}"]]}}}}"#),
    )
    .unwrap();
    let said = FileKeyring::new(&dir)
        .ids(&lake, &crm)
        .unwrap_err()
        .to_string();
    assert!(said.contains("named, not given by position"), "{said}");
    for member in ["`keys`", "`apart`", "`destroyed`"] {
        assert!(said.contains(member), "{member} in {said}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A version destroyed goes with every older one, from another keyring
/// over the same directory too; the newer ones still open, a version not
/// held is refused, and the source is given a key again.
#[test]
fn a_destroyed_version_takes_the_older_ones_and_leaves_the_newer() {
    let dir = scratch("version");
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    let ring = FileKeyring::new(&dir);
    let ids: Vec<_> = (0..3).map(|_| ring.create(&lake, &crm).unwrap()).collect();
    let newest = ring.key(&lake, &crm, &ids[2]).unwrap().unwrap().0;
    ring.destroy_version(&lake, &crm, &ids[1]).unwrap();
    let again = FileKeyring::new(&dir);
    assert_eq!(again.ids(&lake, &crm).unwrap(), [ids[2].clone()]);
    assert!(again.key(&lake, &crm, &ids[0]).unwrap().is_none());
    assert!(again.key(&lake, &crm, &ids[1]).unwrap().is_none());
    assert_eq!(again.key(&lake, &crm, &ids[2]).unwrap().unwrap().0, newest);
    for (source, id) in [(&crm, &ids[0]), (&SourceId::from("erp"), &ids[2])] {
        let refused = again.destroy_version(&lake, source, id).unwrap_err();
        let not_held = matches!(
            refused.case().map(|s| &s.case),
            Some(Case::KeyVersionNotHeld { .. })
        );
        assert!(not_held, "{refused}");
    }
    assert_eq!(again.ids(&lake, &crm).unwrap(), [ids[2].clone()]);
    again.destroy_version(&lake, &crm, &ids[2]).unwrap();
    assert!(again.ids(&lake, &crm).unwrap().is_empty());
    let next = again.create(&lake, &crm).unwrap();
    assert_eq!(again.ids(&lake, &crm).unwrap(), [next]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A key made apart is answered by `key`, never listed among the versions,
/// destroyed alone, from another keyring over the same directory too, and
/// with the source's versions by `destroy`, after which none is made (065).
#[test]
fn a_key_apart_is_destroyed_alone_and_with_the_source() {
    let dir = scratch("apart");
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    let ring = FileKeyring::new(&dir);
    let v1 = ring.create(&lake, &crm).unwrap();
    let (a1, a2) = (
        ring.create_apart(&lake, &crm).unwrap(),
        ring.create_apart(&lake, &crm).unwrap(),
    );
    assert_eq!(ring.ids(&lake, &crm).unwrap(), std::slice::from_ref(&v1));
    assert!(ring.key(&lake, &crm, &a1).unwrap().is_some());
    ring.destroy_apart(&lake, &crm, &a1).unwrap();
    ring.destroy_apart(&lake, &crm, &a1).unwrap();
    let again = FileKeyring::new(&dir);
    assert!(again.key(&lake, &crm, &a1).unwrap().is_none());
    assert!(again.key(&lake, &crm, &a2).unwrap().is_some());
    assert!(again.key(&lake, &crm, &v1).unwrap().is_some());
    again.destroy(&lake, &crm).unwrap();
    assert!(again.key(&lake, &crm, &a2).unwrap().is_none());
    let refused = again.create_apart(&lake, &crm).unwrap_err();
    let destroyed = matches!(
        refused.case().map(|s| &s.case),
        Some(Case::KeyDestroyed { .. })
    );
    assert!(destroyed, "{refused}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Keys made apart in one request are one for each entry, in order, each
/// of its source and given back by another keyring over the same
/// directory; a request naming a destroyed source makes none (087).
#[test]
fn keys_apart_made_in_one_request_are_kept_whole_or_not_at_all() {
    let dir = scratch("apart-many");
    let (lake, crm, erp) = (
        LakeId::from("orders"),
        SourceId::from("crm"),
        SourceId::from("erp"),
    );
    let ring = FileKeyring::new(&dir);
    let asked = [crm.clone(), erp.clone(), crm.clone()];
    let made = ring.create_apart_many(&lake, &asked).unwrap();
    assert_eq!(made.len(), 3);
    assert!(made[0].0 != made[2].0, "{made:?}");
    let again = FileKeyring::new(&dir);
    for (source, (id, key)) in asked.iter().zip(&made) {
        let kept = again.key(&lake, source, id).unwrap().expect("kept");
        assert_eq!(kept.0, key.0, "{id}");
    }
    assert!(again.key(&lake, &crm, &made[1].0).unwrap().is_none());
    again.destroy(&lake, &erp).unwrap();
    let refused = again
        .create_apart_many(&lake, &[crm.clone(), erp])
        .unwrap_err();
    let destroyed = matches!(
        refused.case().map(|s| &s.case),
        Some(Case::KeyDestroyed { .. })
    );
    assert!(destroyed, "{refused}");
    let db = rusqlite::Connection::open(dir.join("orders.keys.db")).unwrap();
    let apart: i64 = db
        .query_row(
            "SELECT count(*) FROM keys WHERE source = 'crm' AND apart = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(apart, 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The keys a destroy takes are in neither the database nor its journal
/// afterwards: a key apart destroyed alone, a version with the older ones,
/// and a source with all of its keys. The file deletes with
/// `secure_delete` on; without it the bytes stay in a freed cell.
#[test]
fn a_destroyed_key_is_in_neither_the_file_nor_its_journal() {
    let dir = scratch("secure-delete");
    let (lake, crm, erp) = (
        LakeId::from("orders"),
        SourceId::from("crm"),
        SourceId::from("erp"),
    );
    let ring = FileKeyring::new(&dir);
    let key = |source: &SourceId, id: &lakelands_api::id::KeyId| {
        ring.key(&lake, source, id).unwrap().unwrap().0
    };
    let versions: Vec<_> = (0..3).map(|_| ring.create(&lake, &crm).unwrap()).collect();
    let apart = ring.create_apart(&lake, &crm).unwrap();
    let other = ring.create(&lake, &erp).unwrap();
    let other_apart = ring.create_apart(&lake, &erp).unwrap();
    let gone = [
        key(&crm, &apart),
        key(&crm, &versions[0]),
        key(&crm, &versions[1]),
        key(&erp, &other),
        key(&erp, &other_apart),
    ];
    let kept = key(&crm, &versions[2]);
    ring.destroy_apart(&lake, &crm, &apart).unwrap();
    ring.destroy_version(&lake, &crm, &versions[1]).unwrap();
    ring.destroy(&lake, &erp).unwrap();
    let file = std::fs::read(dir.join("orders.keys.db")).unwrap();
    let journal = ["orders.keys.db-journal", "orders.keys.db-wal"]
        .map(|j| std::fs::read(dir.join(j)).unwrap_or_default())
        .concat();
    assert!(holds(&file, &kept), "the newest version is still held");
    for (n, key) in gone.iter().enumerate() {
        assert!(!holds(&file, key), "key {n} is gone from the file");
        assert!(!holds(&journal, key), "key {n} is gone from the journal");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The change counter in a SQLite file's header, which each committed
/// write transaction moves by one.
fn changes(path: &std::path::Path) -> u32 {
    let file = std::fs::read(path).unwrap();
    u32::from_be_bytes(file[24..28].try_into().unwrap())
}

/// The keys of a window are one transaction, so one commit and its syncs,
/// however many sources it names (087).
#[test]
fn keys_apart_made_in_one_request_are_one_transaction() {
    let dir = scratch("one-transaction");
    let lake = LakeId::from("orders");
    let ring = FileKeyring::new(&dir);
    ring.create(&lake, &SourceId::from("crm")).unwrap();
    let path = dir.join("orders.keys.db");
    let before = changes(&path);
    let asked: Vec<_> = (0..8).map(|n| SourceId::from(format!("s{n}"))).collect();
    let made = ring.create_apart_many(&lake, &asked).unwrap();
    assert_eq!(made.len(), 8);
    assert_eq!(changes(&path), before + 1, "one commit for eight keys");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A JSON file beside a database that is not laid out (a move stopped
/// before its commit) is moved by the next use; beside a database laid
/// out (a move stopped before the removal, or a stale copy put back), the
/// database stands and the JSON file is removed unread.
#[test]
fn a_move_stopped_midway_completes_and_a_database_laid_out_stands() {
    let dir = scratch("move");
    std::fs::create_dir_all(&dir).unwrap();
    let (lake, crm) = (LakeId::from("kept"), SourceId::from("crm"));
    let (json, db) = (dir.join("kept.keys.json"), dir.join("kept.keys.db"));
    let version = "11".repeat(16);
    let file = serde_json::json!({"sources": {"crm": {"keys": [[version, "ab".repeat(32)]]}}});
    std::fs::write(&json, file.to_string()).unwrap();
    std::fs::write(&db, b"").unwrap();
    let ring = FileKeyring::new(&dir);
    let key = ring.key(&lake, &crm, &version.as_str().into()).unwrap();
    assert_eq!(key.unwrap().0, [0xab; 32], "the stopped move completes");
    assert!(!json.exists() && db.exists());

    let newer = ring.create(&lake, &crm).unwrap();
    ring.destroy_version(&lake, &crm, &version.as_str().into())
        .unwrap();
    std::fs::write(&json, file.to_string()).unwrap();
    let again = FileKeyring::new(&dir);
    let key = again.key(&lake, &crm, &version.as_str().into()).unwrap();
    assert!(key.is_none(), "the database stands over the stale copy");
    assert_eq!(again.ids(&lake, &crm).unwrap(), [newer]);
    assert!(!json.exists(), "and the stale copy is removed");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A backup is a database copy, its owner's alone, which a keyring that
/// holds no file for the lake restores; so is the JSON copy an earlier
/// release wrote. A keyring that holds a file restores nothing over it,
/// and a restore undone leaves no file.
#[test]
fn a_backup_is_a_database_and_a_copy_of_either_form_restores() {
    let (dir, copies) = (scratch("back-up"), scratch("back-up-copies"));
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    let ring = FileKeyring::new(&dir);
    assert!(ring.back_up(&lake, &copies).unwrap().is_none());
    let one = ring.create(&lake, &crm).unwrap();
    let apart = ring.create_apart(&lake, &crm).unwrap();
    ring.destroy(&lake, &SourceId::from("web")).unwrap();
    let key = ring.key(&lake, &crm, &one).unwrap().unwrap().0;
    std::fs::create_dir_all(&copies).unwrap();
    std::fs::write(copies.join("orders.keys.json"), "{}").unwrap();
    let copy = ring.back_up(&lake, &copies).unwrap().unwrap();
    assert_eq!(copy, copies.join("orders.keys.db"));
    assert!(
        !copies.join("orders.keys.json").exists(),
        "the older copy goes"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "the copy is its owner's alone");
    }
    // A second backup, with no older copy beside it, replaces the first.
    let later = ring.create(&lake, &crm).unwrap();
    assert_eq!(ring.back_up(&lake, &copies).unwrap(), Some(copy.clone()));
    let read = super::read_db(&copy).unwrap();
    assert!(
        read.keys.iter().any(|k| k.id == later),
        "the copy is the newer"
    );

    let restored = scratch("back-up-restored");
    let fresh = FileKeyring::new(&restored);
    assert!(fresh.restore(&lake, &copies).unwrap());
    assert_eq!(fresh.key(&lake, &crm, &one).unwrap().unwrap().0, key);
    assert!(fresh.key(&lake, &crm, &apart).unwrap().is_some());
    assert_eq!(fresh.ids(&lake, &crm).unwrap(), [one.clone(), later]);
    assert!(fresh.create(&lake, &SourceId::from("web")).is_err());
    assert!(
        !fresh.restore(&lake, &copies).unwrap(),
        "its own file stands"
    );
    fresh.unrestore(&lake).unwrap();
    assert!(!restored.join("orders.keys.db").exists());
    assert!(fresh.ids(&lake, &crm).unwrap().is_empty());

    let json = scratch("back-up-json");
    std::fs::create_dir_all(&json).unwrap();
    let version = "11".repeat(16);
    let file = serde_json::json!({"sources": {"crm": {"keys": [[version, "ab".repeat(32)]]}}});
    std::fs::write(json.join("orders.keys.json"), file.to_string()).unwrap();
    assert!(fresh.restore(&lake, &json).unwrap());
    let key = fresh.key(&lake, &crm, &version.as_str().into()).unwrap();
    assert_eq!(key.unwrap().0, [0xab; 32]);
    assert!(restored.join("orders.keys.db").exists());
    assert!(
        !restored.join("orders.keys.json").exists(),
        "no JSON is written"
    );
    let missing = scratch("back-up-missing");
    assert!(FileKeyring::new(&missing).restore(&lake, &missing).is_err());
    for d in [dir, copies, restored, json] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Two keyrings over one directory, as two processes hold it, make keys at
/// once and lose none: SQLite's lock keeps their transactions apart.
#[test]
fn two_keyrings_over_one_file_lose_no_key() {
    let dir = scratch("two");
    let lake = LakeId::from("orders");
    let made: Vec<_> = std::thread::scope(|s| {
        let runs: Vec<_> = (0..2)
            .map(|n| {
                let (dir, lake) = (&dir, &lake);
                s.spawn(move || {
                    let ring = FileKeyring::new(dir);
                    let source = SourceId::from(format!("s{n}"));
                    let made: Vec<_> = (0..20)
                        .map(|_| ring.create(lake, &source).unwrap())
                        .collect();
                    (source, made)
                })
            })
            .collect();
        runs.into_iter().map(|r| r.join().unwrap()).collect()
    });
    let ring = FileKeyring::new(&dir);
    for (source, ids) in made {
        assert_eq!(ring.ids(&lake, &source).unwrap(), ids);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A copy taken into the keyring's own directory is refused in words — the
/// rename would put the copy over the live database under the open
/// connection, and a running keyring's next write would fail — and a key
/// is still written after the refusal.
#[test]
fn a_copy_written_beside_the_keys_is_refused_and_a_key_still_follows() {
    let dir = scratch("beside");
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    let ring = FileKeyring::new(&dir);
    let one = ring.create(&lake, &crm).unwrap();
    let said = format!("{:?}", ring.back_up(&lake, &dir).unwrap_err());
    assert!(
        said.contains("the keyring's own") && said.contains("keep it apart"),
        "{said}"
    );
    assert_eq!(ring.ids(&lake, &crm).unwrap(), [one]);
    let two = ring.create(&lake, &crm).unwrap();
    assert_eq!(ring.key(&lake, &crm, &two).unwrap().unwrap().0.len(), 32);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A keyring whose own file is the JSON an earlier release wrote, not yet
/// moved, holds a file: a restore puts nothing over it, and its keys
/// answer after.
#[test]
fn a_keyring_holding_its_json_restores_nothing_over_it() {
    let (dir, copies) = (scratch("held-json"), scratch("held-json-copies"));
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    let copy = FileKeyring::new(&copies);
    copy.create(&lake, &crm).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let version = "22".repeat(16);
    let file = serde_json::json!({"sources": {"crm": {"keys": [[version, "cd".repeat(32)]]}}});
    std::fs::write(dir.join("orders.keys.json"), file.to_string()).unwrap();
    let ring = FileKeyring::new(&dir);
    assert!(
        !ring.restore(&lake, &copies).unwrap(),
        "its own file stands"
    );
    assert!(!dir.join("orders.keys.db").exists(), "nothing is written");
    assert_eq!(
        ring.ids(&lake, &crm).unwrap(),
        [KeyId::from(version.as_str())]
    );
    for d in [dir, copies] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// A database of a layout this release does not read, a newer one, is
/// refused in words, its own or a copy, and left as it is; a file that is not a database is refused
/// as storage that failed, not as a disk with no room.
#[test]
fn a_database_of_another_layout_or_none_is_refused_and_kept() {
    let (dir, copies) = (scratch("layout"), scratch("layout-copies"));
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    for d in [&dir, &copies] {
        std::fs::create_dir_all(d).unwrap();
        let db = rusqlite::Connection::open(d.join("orders.keys.db")).unwrap();
        db.execute_batch("PRAGMA user_version = 2").unwrap();
    }
    let ring = FileKeyring::new(&dir);
    let said = format!("{:?}", ring.ids(&lake, &crm).unwrap_err());
    assert!(said.contains("of layout 2, newer than layout 1"), "{said}");
    let fresh = FileKeyring::new(scratch("layout-fresh"));
    let said = format!("{:?}", fresh.restore(&lake, &copies).unwrap_err());
    assert!(said.contains("of layout 2, newer than layout 1"), "{said}");
    let db = rusqlite::Connection::open(dir.join("orders.keys.db")).unwrap();
    let layout: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(layout, 2, "the file is left as it was");

    let damaged = scratch("damaged");
    std::fs::create_dir_all(&damaged).unwrap();
    std::fs::write(damaged.join("orders.keys.db"), [0x5a; 4096]).unwrap();
    let said = format!(
        "{:?}",
        FileKeyring::new(&damaged).ids(&lake, &crm).unwrap_err()
    );
    assert!(
        said.contains("Storage") && said.contains("SQLite 26"),
        "{said}"
    );
    for d in [dir, copies, damaged, scratch("layout-fresh")] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// The time as the database in `dir` says it, in the form it writes a key's.
fn now(dir: &std::path::Path) -> String {
    let db = rusqlite::Connection::open(dir.join("orders.keys.db")).unwrap();
    let sql = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Each key says, in its row, when it was made; a key moved from JSON,
/// which never said, says nothing; a restored copy says what it said.
#[test]
fn a_key_says_when_it_was_made_and_a_moved_one_says_nothing() {
    let (dir, copies) = (scratch("made"), scratch("made-copies"));
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    std::fs::create_dir_all(&dir).unwrap();
    let moved = "33".repeat(16);
    let file = serde_json::json!({"sources": {"crm": {"keys": [[moved, "ef".repeat(32)]]}}});
    std::fs::write(dir.join("orders.keys.json"), file.to_string()).unwrap();
    let ring = FileKeyring::new(&dir);
    ring.ids(&lake, &crm).unwrap();
    let before = now(&dir);
    let one = ring.create(&lake, &crm).unwrap();
    let apart = ring.create_apart(&lake, &crm).unwrap();
    let after = now(&dir);
    let made = |dir: &std::path::Path, id: &str| -> Option<String> {
        let db = rusqlite::Connection::open(dir.join("orders.keys.db")).unwrap();
        let sql = "SELECT made FROM keys WHERE id = ?1";
        db.query_row(sql, [id], |r| r.get(0)).unwrap()
    };
    for id in [one.as_str(), apart.as_str()] {
        let at = made(&dir, id).expect("a key made here says when");
        assert!(before <= at && at <= after, "{before} <= {at} <= {after}");
        assert_eq!(at.len(), "2026-12-08T10:00:00.000Z".len(), "{at}");
    }
    assert_eq!(made(&dir, &moved), None, "a moved key says nothing");

    ring.back_up(&lake, &copies).unwrap().unwrap();
    let restored = scratch("made-restored");
    assert!(FileKeyring::new(&restored).restore(&lake, &copies).unwrap());
    assert_eq!(made(&restored, one.as_str()), made(&dir, one.as_str()));
    assert_eq!(made(&restored, &moved), None);
    for d in [dir, copies, restored] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// The database holds keys and destroyed sources, and nothing a selection
/// reads: no delivery id, no time seen, no position, no value of a record.
#[test]
fn the_database_holds_nothing_a_selection_reads() {
    let dir = scratch("columns");
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    let ring = FileKeyring::new(&dir);
    ring.create_apart_many(&lake, &[crm.clone(), crm.clone()])
        .unwrap();
    ring.destroy(&lake, &SourceId::from("web")).unwrap();
    let db = rusqlite::Connection::open(dir.join("orders.keys.db")).unwrap();
    let names = |sql: &str| -> Vec<String> {
        let mut q = db.prepare(sql).unwrap();
        q.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let tables = "SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name";
    assert_eq!(names(tables), ["destroyed", "keys"]);
    let keys = names("SELECT name FROM pragma_table_info('keys')");
    assert_eq!(keys, ["n", "source", "id", "apart", "key", "made"]);
    let destroyed = names("SELECT name FROM pragma_table_info('destroyed')");
    assert_eq!(destroyed, ["source"]);
    let layout: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(layout, 1, "the database says its own format version");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A restore undone takes the database and every journal beside it: one
/// left behind would belong to a database that is gone.
#[test]
fn a_restore_undone_leaves_no_journal() {
    let (dir, copies) = (scratch("undone"), scratch("undone-copies"));
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    let copy = FileKeyring::new(&copies);
    copy.create(&lake, &crm).unwrap();
    let ring = FileKeyring::new(&dir);
    assert!(ring.restore(&lake, &copies).unwrap());
    let names = ["", "-journal", "-wal", "-shm"].map(|j| format!("orders.keys.db{j}"));
    for name in &names[1..] {
        std::fs::write(dir.join(name), b"left").unwrap();
    }
    ring.unrestore(&lake).unwrap();
    for name in &names {
        assert!(!dir.join(name).exists(), "{name} is gone");
    }
    for d in [dir, copies] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// A keyring's own file that does not open as this layout is not one it
/// holds: a restore refuses it in words and leaves it. A database not laid
/// out holds no key, so a restore fills it.
#[test]
fn a_file_that_is_no_keyring_is_not_held() {
    let (dir, copies) = (scratch("not-held"), scratch("not-held-copies"));
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    let one = FileKeyring::new(&copies).create(&lake, &crm).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("orders.keys.db");
    std::fs::write(&db, [0x5a; 4096]).unwrap();
    let ring = FileKeyring::new(&dir);
    let said = format!("{:?}", ring.restore(&lake, &copies).unwrap_err());
    assert!(said.contains("SQLite 26"), "{said}");
    assert_eq!(std::fs::read(&db).unwrap(), [0x5a; 4096], "left as it was");

    std::fs::remove_file(&db).unwrap();
    let newer = rusqlite::Connection::open(&db).unwrap();
    newer.execute_batch("PRAGMA user_version = 2").unwrap();
    let said = format!("{:?}", ring.restore(&lake, &copies).unwrap_err());
    assert!(said.contains("of layout 2, newer than layout 1"), "{said}");

    std::fs::write(&db, b"").unwrap();
    assert!(ring.restore(&lake, &copies).unwrap(), "nothing was held");
    assert_eq!(ring.ids(&lake, &crm).unwrap(), [one]);
    for d in [dir, copies] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// A damaged copy, of either form, is refused as damaged, which waiting
/// does not mend, and nothing is written.
#[test]
fn a_damaged_copy_is_refused_as_damaged() {
    let (dir, copies) = (scratch("bad-copy"), scratch("bad-copies"));
    let lake = LakeId::from("orders");
    std::fs::create_dir_all(&copies).unwrap();
    let short = serde_json::json!({"sources": {"crm": {"keys": [["11", "ab"]]}}}).to_string();
    for (name, bytes) in [
        ("orders.keys.db", &[0x5a; 4096][..]),
        ("orders.keys.db", b""),
        ("orders.keys.json", b"{"),
        ("orders.keys.json", b"{}"),
        ("orders.keys.json", short.as_bytes()),
    ] {
        let _ = std::fs::remove_file(copies.join("orders.keys.db"));
        std::fs::write(copies.join(name), bytes).unwrap();
        let refused = FileKeyring::new(&dir).restore(&lake, &copies).unwrap_err();
        let damaged = matches!(refused.situation(), Some(Situation::Damaged { .. }));
        assert!(damaged, "{name}: {refused:?}");
        assert!(!dir.join("orders.keys.db").exists(), "nothing is written");
    }
    for d in [dir, copies] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// A keyring whose file can grow no further says there is no room, not
/// that its storage failed, and still holds the keys it held.
#[test]
fn a_full_file_is_refused_as_no_room() {
    let dir = scratch("full");
    let (lake, crm) = (LakeId::from("orders"), SourceId::from("crm"));
    let ring = FileKeyring::new(&dir);
    let one = ring.create(&lake, &crm).unwrap();
    // The cap is the connection's own: at the pages it holds now.
    let cap = |conn: &rusqlite::Connection| {
        let pages: i64 = conn.pragma_query_value(None, "page_count", |r| r.get(0))?;
        conn.pragma_update(None, "max_page_count", pages)
    };
    cap(&ring.open.lock().unwrap()[&lake]).unwrap();
    let many = vec![crm.clone(); 1000];
    let refused = ring.create_apart_many(&lake, &many).err().unwrap();
    let full = matches!(refused.situation(), Some(Situation::NoRoom { .. }));
    assert!(full, "{refused:?}");
    assert!(ring.key(&lake, &crm, &one).unwrap().is_some());
    let _ = std::fs::remove_dir_all(&dir);
}
