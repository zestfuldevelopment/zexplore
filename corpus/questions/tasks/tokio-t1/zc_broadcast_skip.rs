//! Behaviour check for `broadcast::Receiver::skip_to_latest`.
#![cfg(feature = "full")]

use std::sync::Arc;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::TryRecvError;

#[test]
fn keeps_only_the_most_recent_message() {
    let (tx, mut rx) = broadcast::channel(8);
    for i in 1..=5 {
        tx.send(i).unwrap();
    }
    assert_eq!(rx.skip_to_latest(), 4);
    assert_eq!(rx.len(), 1);
    assert_eq!(rx.try_recv(), Ok(5));
    assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
}

#[test]
fn does_nothing_with_zero_or_one_unread() {
    let (tx, mut rx) = broadcast::channel(4);
    assert_eq!(rx.skip_to_latest(), 0);
    tx.send(1).unwrap();
    assert_eq!(rx.skip_to_latest(), 0);
    assert_eq!(rx.skip_to_latest(), 0);
    assert_eq!(rx.try_recv(), Ok(1));
    assert_eq!(rx.skip_to_latest(), 0);
    assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
}

#[test]
fn counts_lagged_messages_and_leaves_no_lag_error() {
    let (tx, mut rx) = broadcast::channel(4);
    for i in 1..=10 {
        tx.send(i).unwrap();
    }
    assert_eq!(rx.skip_to_latest(), 9);
    assert_eq!(rx.try_recv(), Ok(10));
    assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
}

#[test]
fn works_with_capacity_one() {
    let (tx, mut rx) = broadcast::channel(1);
    for i in 1..=3 {
        tx.send(i).unwrap();
    }
    assert_eq!(rx.skip_to_latest(), 2);
    assert_eq!(rx.try_recv(), Ok(3));
}

#[test]
fn skipped_messages_are_released_like_received_ones() {
    let (tx, mut rx) = broadcast::channel(8);
    let values: Vec<Arc<u32>> = (1..=5).map(Arc::new).collect();
    for value in &values {
        tx.send(value.clone()).unwrap();
    }
    assert_eq!(tx.len(), 5);

    assert_eq!(rx.skip_to_latest(), 4);

    assert_eq!(tx.len(), 1);
    for value in &values[..4] {
        assert_eq!(Arc::strong_count(value), 1, "skipped value still held");
    }
    assert_eq!(Arc::strong_count(&values[4]), 2);
}

#[test]
fn other_receivers_are_unaffected() {
    let (tx, mut rx) = broadcast::channel(8);
    let mut other = tx.subscribe();
    for i in 1..=3 {
        tx.send(i).unwrap();
    }
    assert_eq!(rx.skip_to_latest(), 2);
    assert_eq!(tx.len(), 3);
    assert_eq!(other.try_recv(), Ok(1));
    assert_eq!(other.try_recv(), Ok(2));
    assert_eq!(other.try_recv(), Ok(3));
    assert_eq!(rx.try_recv(), Ok(3));
    assert_eq!(tx.len(), 0);
}

#[test]
fn can_be_called_again_after_more_messages() {
    let (tx, mut rx) = broadcast::channel(8);
    tx.send(1).unwrap();
    tx.send(2).unwrap();
    assert_eq!(rx.skip_to_latest(), 1);
    tx.send(3).unwrap();
    tx.send(4).unwrap();
    assert_eq!(rx.skip_to_latest(), 2);
    assert_eq!(rx.try_recv(), Ok(4));
}

#[test]
fn delivers_the_latest_after_all_senders_are_gone() {
    let (tx, mut rx) = broadcast::channel(8);
    for i in 1..=3 {
        tx.send(i).unwrap();
    }
    drop(tx);
    assert_eq!(rx.skip_to_latest(), 2);
    assert_eq!(rx.try_recv(), Ok(3));
    assert_eq!(rx.try_recv(), Err(TryRecvError::Closed));
    assert_eq!(rx.skip_to_latest(), 0);
}
