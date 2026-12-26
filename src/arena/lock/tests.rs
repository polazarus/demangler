extern crate std;

use super::*;
use std::panic::{AssertUnwindSafe, catch_unwind};

#[test]
fn a_value_in_use_is_refused() {
    let lock = TryLock::new(1);
    let seen = lock.with(|value| {
        *value += 1;
        lock.with(|value| *value)
    });
    assert_eq!(seen, Some(None));
    assert_eq!(lock.with(|value| *value), Some(2));
}

#[test]
fn a_panic_frees_the_lock() {
    let lock = TryLock::new(1);
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        lock.with(|value| {
            *value = 2;
            panic!("in use");
        })
    }));
    assert!(panicked.is_err());
    assert_eq!(lock.with(|value| *value), Some(2));
}

#[test]
fn threads_take_turns() {
    // Few under Miri, which is what checks the memory order.
    let rounds = if cfg!(miri) { 50 } else { 20_000 };
    let lock = TryLock::new((0_u32, 0_u32));
    let done: u32 = std::thread::scope(|scope| {
        let threads: std::vec::Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    (0..rounds)
                        .filter_map(|_| {
                            lock.with(|(left, right)| {
                                *left += 1;
                                assert_eq!(*left, *right + 1);
                                *right += 1;
                            })
                        })
                        .count()
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|thread| u32::try_from(thread.join().unwrap()).unwrap())
            .sum()
    });
    assert_eq!(lock.with(|value| *value), Some((done, done)));
}
