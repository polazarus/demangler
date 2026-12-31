extern crate std;

use super::*;
use alloc::string::String;
use alloc::vec::Vec;

/// Nodes that are plain numbers.
#[derive(Debug, Clone, Default)]
struct Numbers;

impl Storage for Numbers {
    type Node = u32;
    type Text = String;
    type Symbol = [u8];
    type Scratch = Vec<u8>;
}

fn with_room(room: usize) -> Arena<Numbers> {
    Arena {
        nodes: Vec::with_capacity(room),
        ..Arena::default()
    }
}

#[test]
fn a_few_arenas_of_ordinary_size_are_kept() {
    let pool = Pool::<Numbers>::default();
    pool.give_arena(with_room(MAX_KEPT + 1));
    assert_eq!(pool.pooled(), 0);
    for _ in 0..=MAX_POOLED {
        pool.give_arena(with_room(8));
    }
    assert_eq!(pool.pooled(), MAX_POOLED);
    assert!(pool.take_arena().is_some_and(|arena| arena.room() >= 8));
    assert_eq!(pool.pooled(), MAX_POOLED - 1);
}

#[test]
fn memory_in_use_is_passed_over() {
    let pool = Pool::<Numbers>::default();
    pool.give_arena(with_room(8));
    pool.give_arena(with_room(16));
    let second = pool.0.arenas[0].with(|_| pool.take_arena()).unwrap();
    assert!(second.is_some_and(|arena| arena.room() >= 16));
    pool.give_scratch(Vec::with_capacity(8));
    let scratch = pool.0.scratch.with(|_| {
        // Neither can be taken nor given now.
        pool.give_scratch(Vec::with_capacity(32));
        pool.take_scratch().capacity()
    });
    assert_eq!(scratch, Some(0));
    assert!((8..32).contains(&pool.scratch_room()));
}

#[test]
fn clones_of_a_shared_pool_share_it() {
    let first = SharedPool::<Numbers>::new();
    let second = first.clone();
    first.get().unwrap().give_arena(with_room(8));
    assert_eq!(second.get().unwrap().pooled(), 1);
    // Busy, as when another thread is getting it.
    assert_eq!(first.0.with(|_| first.get().is_none()), Some(true));
}

/// The first few leases keep their room; the next ones get a copy without any.
#[test]
fn leases_settle_when_many_are_alive() {
    let pool = Pool::<Numbers>::default();
    let mut leases = Vec::new();
    for round in 0..2 * CROWD {
        let arena = pool.take_arena().unwrap_or_else(|| with_room(64));
        let mut lease = Lease::new(arena, Some(&pool));
        lease.arena.clear();
        let _ = lease.arena.push(7);
        lease.settle();
        // Its room went back to the pool, so the next one need not allocate it.
        let settled = lease.arena.room() < 64;
        // The pool itself is one of its holders.
        assert_eq!(settled, round + 2 > CROWD);
        assert_eq!(pool.pooled(), usize::from(settled));
        assert_eq!(lease.arena.nodes, [7]);
        leases.push(lease);
    }
    assert_eq!(leases.len(), 2 * CROWD);
    drop(leases);
    let mut lease = Lease::new(pool.take_arena().unwrap(), Some(&pool));
    lease.settle();
    assert!(lease.arena.room() >= 64, "few are alive again");
}
