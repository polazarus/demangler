//! Stands in for the pool on targets without atomic operations, which have no
//! `Arc`: every parse allocates, and the public types stay the same.

use core::convert::Infallible;
use core::marker::PhantomData;

use super::{Arena, Storage};

/// No memory is ever kept.
#[derive(Debug, Clone)]
pub struct Pool<S: Storage>(Infallible, PhantomData<S>);

impl<S: Storage> Pool<S> {
    pub(super) const fn take_arena(&self) -> Option<Arena<S>> {
        match self.0 {}
    }
}

/// Working memory of one parse.
#[derive(Debug)]
pub struct Loan<S: Storage> {
    pub(crate) scratch: S::Scratch,
}

impl<S: Storage> Loan<S> {
    pub(crate) fn new(_pool: Option<&Pool<S>>) -> Self {
        Self {
            scratch: S::Scratch::default(),
        }
    }
}

/// Never has a pool.
#[derive(Debug, Clone, Default)]
pub struct SharedPool<S: Storage>(PhantomData<S>);

impl<S: Storage> SharedPool<S> {
    pub(crate) const fn new() -> Self {
        Self(PhantomData)
    }

    #[expect(clippy::unused_self, reason = "the pool of other targets needs it")]
    pub(crate) const fn get(&self) -> Option<Pool<S>> {
        None
    }
}

/// An arena.
#[derive(Debug, Clone)]
pub struct Lease<S: Storage> {
    pub(super) arena: Arena<S>,
}

impl<S: Storage> Lease<S> {
    pub(super) const fn new(arena: Arena<S>, _pool: Option<&Pool<S>>) -> Self {
        Self { arena }
    }

    /// There is no pool to give spare memory to.
    #[expect(clippy::unused_self, reason = "the pool of other targets needs it")]
    pub(super) const fn settle(&mut self) {}
}
