//! The hash of the event at a position is read without a verify:
//! [`hash_at`] and [`head_hash`] work on any handle, through the change
//! feed, and are the hash `verify` finds at that position.

use lakelands_api::{hash_at, head_hash};

use crate::conformance::fixture::reason;
use crate::conformance::prelude::*;

check!(
    HEAD_HASH_AS_VERIFIED = the_hash_of_the_head_is_the_one_a_verify_of_it_finds,
    "lakelands#1953: `head_hash` answers the head and the hash of the event at it, as `verify` of that one position answers its `through` and `hash`"
);

check!(
    HASH_AT_AS_VERIFIED = the_hash_at_an_earlier_position_is_the_one_a_verify_of_it_finds,
    "lakelands#1953: `hash_at` of an earlier position answers the hash `verify` of that position finds"
);

check!(
    HASH_PAST_THE_HEAD = the_hash_past_the_head_is_refused_as_out_of_range,
    "lakelands#1953: `hash_at` of a position past the head is refused as `verify` refuses it: out of range, naming the head"
);

/// A lake with a few events, and its head.
async fn written(store: &dyn LakeStore) -> Result<Position, Failure> {
    let l = Lake::of(store);
    l.declare(type_decl("tick", vec![field("n", StorageKind::Number)]))
        .await?;
    for (i, key) in ["a", "b", "c"].into_iter().enumerate() {
        l.upsert("tick", key, json!({"n": i})).await?;
    }
    store.head().await.must("reading the head")
}

async fn the_hash_of_the_head_is_the_one_a_verify_of_it_finds(store: Store) -> Held {
    let head = written(store.as_ref()).await?;
    let (at, hash) = head_hash(store.as_ref()).await.must("head_hash")?;
    let verified = (store.verify(Some(head), Some(head)).await).must("verifying the head")?;
    ensure!(
        at == head && (at, &hash) == (verified.through, &verified.hash),
        "`head_hash` must answer the head {head} and its hash as a verify of it does: it \
         answered {at} and {hash:?}, the verify {:?} and {:?}",
        verified.through,
        verified.hash
    );
    Ok(())
}

async fn the_hash_at_an_earlier_position_is_the_one_a_verify_of_it_finds(store: Store) -> Held {
    let head = written(store.as_ref()).await?;
    ensure!(
        head.0 >= 2,
        "the check wrote too little: the head is {head}"
    );
    for p in [
        Position::GENESIS,
        Position(head.0 - 1),
        Position(head.0 / 2),
    ] {
        let hash = hash_at(store.as_ref(), p).await.must("hash_at")?;
        let verified = (store.verify(Some(p), Some(p)).await).must("verifying one position")?;
        ensure!(
            verified.through == p && verified.hash == hash,
            "`hash_at` of {p} must be the hash a verify of it finds, {:?}; it answered {hash:?}",
            verified.hash
        );
    }
    Ok(())
}

async fn the_hash_past_the_head_is_refused_as_out_of_range(store: Store) -> Held {
    let head = written(store.as_ref()).await?;
    let beyond = Position(head.0 + 1);
    let got = hash_at(store.as_ref(), beyond).await;
    let verified = store.verify(Some(beyond), Some(beyond)).await;
    ensure!(
        matches!(reason(&got), Some(Refusal::OutOfRange { head: h }) if *h == head),
        "`hash_at` of {beyond}, past the head {head}, must be refused as out of range naming \
         the head; it answered {got:?}"
    );
    ensure!(
        matches!(reason(&verified), Some(Refusal::OutOfRange { .. })),
        "a verify of {beyond} is refused as out of range, which `hash_at` must be as; it \
         answered {verified:?}"
    );
    Ok(())
}
