fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lakelands-lease-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_dropped_lease_is_released_while_a_copy_of_its_descriptor_lives() {
    let dir = scratch("dropped");
    let lease = super::LeaseFile::new(&dir);
    let held = lease.take("first", || Ok(0)).unwrap();
    let copy = held.file.try_clone().unwrap();
    assert!(
        lease.take("second", || Ok(0)).is_err(),
        "the lease is held once"
    );
    drop(held);
    assert!(
        lease.take("third", || Ok(0)).is_ok(),
        "the lock outlived the dropped lease"
    );
    drop(copy);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A take refused because another handle holds the lease answers
/// `LeaseHeld`, even where the operating system refuses the read that
/// would name the holder: Windows makes the lock cover the file's bytes,
/// so the second handle's read fails with a lock violation and must not
/// be reported as a storage failure (lakelands#1688).
#[test]
fn a_take_while_another_handle_holds_the_lease_answers_held() {
    let dir = scratch("held");
    let lease = super::LeaseFile::new(&dir);
    let first = lease.take("first", || Ok(0)).unwrap();
    let told = match lease.take("second", || Ok(0)) {
        Ok(_) => panic!("the lease was taken twice"),
        Err(e) => e.to_string(),
    };
    assert!(told.contains("writer lease is held"), "{told}");
    drop(first);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A read the operating system refused because another handle holds the
/// file's lock names no holder; a failure that is not the lock's is still
/// told.
#[test]
fn a_read_refused_by_another_handles_lock_names_no_holder() {
    let refused = std::io::Error::from_raw_os_error(super::LOCK_VIOLATION);
    assert_eq!(
        super::answer(Err(refused)).unwrap(),
        (0, String::new()),
        "the lock's refusal is not a storage failure"
    );
    let failed = std::io::Error::from_raw_os_error(5);
    assert!(
        super::answer(Err(failed)).is_err(),
        "a failure that is not the lock's is still told"
    );
}

/// A holder checks the fence in the file it holds locked, never in a
/// second handle: the path can stop naming that file and the holder still
/// reads its own (lakelands#1688).
#[test]
fn a_held_lease_is_read_through_the_file_it_holds() {
    let dir = scratch("read-held");
    let lease = super::LeaseFile::new(&dir);
    let mut held = lease.take("holder", || Ok(0)).unwrap();
    let fence = held.lease.fence;
    std::fs::rename(dir.join("lease"), dir.join("lease.moved")).unwrap();
    assert_eq!(
        lease.recorded(&mut held).unwrap(),
        (fence, "holder".to_owned())
    );
    assert_eq!(
        lease.current().unwrap(),
        (0, String::new()),
        "a second handle reads the path, not the file held"
    );
    drop(held);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a reader without the lock reads while a renewal overwrites the
/// file in place: the new record's first bytes over the old one's rest,
/// cut anywhere. It is told the old record, the new one, or that the file
/// is damaged, never a fence and holder neither of them records
/// (lakelands#2170).
#[test]
fn a_record_read_while_it_is_overwritten_is_the_old_one_the_new_one_or_refused() {
    let dir = scratch("torn");
    let path = dir.join("lease");
    let written = |fence: u64| {
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        let recorded = super::Recorded {
            fence,
            holder: "holder".to_owned(),
            ..Default::default()
        };
        super::write(&mut file, &recorded, true).unwrap();
        std::fs::read(&path).unwrap()
    };
    for (was, is) in [(19, 20), (99, 100), (5, 61)] {
        let (old, new) = (written(was), written(is));
        for cut in 0..=new.len() {
            let mut torn = new[..cut].to_vec();
            torn.extend(old.get(cut..).unwrap_or_default());
            let text = String::from_utf8(torn).unwrap();
            if let Ok((fence, holder)) = super::answer(Ok(text.clone())) {
                assert!(
                    [(was, "holder"), (is, "holder")].contains(&(fence, holder.as_str())),
                    "{text:?}, cut at {cut} renewing {was} to {is}, was read as fence {fence} held by {holder:?}"
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A reader without the lock, reading while the holder renews over and
/// over, is told the holder and a fence the holder had.
#[test]
fn a_reader_beside_a_renewing_holder_reads_a_fence_it_had() {
    let dir = scratch("renewing");
    let lease = super::LeaseFile::new(&dir);
    let mut held = lease.take("holder", || Ok(0)).unwrap();
    let first = held.lease.fence;
    let renewals = 40;
    std::thread::scope(|s| {
        let reader = s.spawn(|| {
            for _ in 0..renewals {
                let (fence, holder) = lease.current().expect("a read beside a renewal");
                // Windows' lock covers the file's bytes: a read beside the
                // holder is refused there and names no holder.
                let refused = cfg!(windows) && (fence, holder.as_str()) == (0, "");
                assert!(
                    refused || (holder == "holder" && (first..=first + renewals).contains(&fence)),
                    "read fence {fence} held by {holder:?} beside renewals from {first}"
                );
            }
        });
        for _ in 0..renewals {
            assert!(lease.renew(&mut held).unwrap());
        }
        reader.join().unwrap();
    });
    drop(held);
    let _ = std::fs::remove_dir_all(&dir);
}
