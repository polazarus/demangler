//! Memory a [`crate::Demangler`] keeps from one symbol to the next.
//!
//! Any thread may take it and give it back. None ever waits: memory in use
//! elsewhere is as good as absent, and the parse allocates its own.

use alloc::sync::Arc;

use super::lock::TryLock;
use super::{Arena, MAX_KEPT, MAX_POOLED, Room, Storage};

/// The most holders of a pool before new results are stored without spare room.
///
/// Every result with pooled memory is one, and a parse is up to three: threads that
/// share a demangler and drop their results must stay below, or they would copy each
/// result for nothing.
const CROWD: usize = 64;

/// The memory. Clones share it.
#[derive(Debug)]
pub struct Pool<S: Storage>(Arc<Kept<S>>);

#[derive(Debug, Default)]
struct Kept<S: Storage> {
    arenas: [TryLock<Option<Arena<S>>>; MAX_POOLED],
    scratch: TryLock<S::Scratch>,
}

impl<S: Storage> Default for Pool<S> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<S: Storage> Clone for Pool<S> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<S: Storage> Pool<S> {
    pub(super) fn take_arena(&self) -> Option<Arena<S>> {
        let mut slots = self.0.arenas.iter();
        slots.find_map(|slot| slot.with(Option::take).flatten())
    }

    /// Keep `arena`, unless it is oversized or no slot is free.
    fn give_arena(&self, arena: Arena<S>) {
        if arena.room() > MAX_KEPT {
            return;
        }
        let mut arena = Some(arena);
        for slot in &self.0.arenas {
            let _ = slot.with(|slot| {
                if slot.is_none() {
                    *slot = arena.take();
                }
            });
            if arena.is_none() {
                return;
            }
        }
    }

    fn take_scratch(&self) -> S::Scratch {
        let scratch = self.0.scratch.with(core::mem::take);
        scratch.unwrap_or_default()
    }

    /// Keep `scratch`, unless it is oversized.
    fn give_scratch(&self, scratch: S::Scratch) {
        if scratch.room() <= MAX_KEPT {
            // The old value is dropped after the lock is free.
            let _ = self
                .0
                .scratch
                .with(|kept| core::mem::replace(kept, scratch));
        }
    }

    /// True when the caller seems to keep its results: see [`CROWD`].
    fn is_crowded(&self) -> bool {
        Arc::strong_count(&self.0) > CROWD
    }

    /// True when a demangler or another result can still use the memory.
    fn is_shared(&self) -> bool {
        Arc::strong_count(&self.0) > 1
    }

    /// Arenas waiting for a symbol.
    #[cfg(test)]
    pub(crate) fn pooled(&self) -> usize {
        let slots = self.0.arenas.iter();
        slots
            .filter(|slot| slot.with(|arena| arena.is_some()) == Some(true))
            .count()
    }

    /// Room the kept working memory has.
    #[cfg(test)]
    pub(crate) fn scratch_room(&self) -> usize {
        self.0.scratch.with(|scratch| scratch.room()).unwrap()
    }
}

/// Working memory, and the pool to return it to.
#[derive(Debug)]
pub struct Loan<S: Storage> {
    pub(crate) scratch: S::Scratch,
    pool: Option<Pool<S>>,
}

impl<S: Storage> Loan<S> {
    pub(crate) fn new(pool: Option<&Pool<S>>) -> Self {
        Self {
            scratch: pool.map_or_else(S::Scratch::default, Pool::take_scratch),
            pool: pool.cloned(),
        }
    }
}

impl<S: Storage> Drop for Loan<S> {
    fn drop(&mut self) {
        if let Some(pool) = &self.pool {
            pool.give_scratch(core::mem::take(&mut self.scratch));
        }
    }
}

/// A [`Pool`] made when it is first needed. Clones share it.
#[derive(Debug)]
pub struct SharedPool<S: Storage>(TryLock<Option<Pool<S>>>);

impl<S: Storage> Default for SharedPool<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Storage> SharedPool<S> {
    pub(crate) const fn new() -> Self {
        Self(TryLock::new(None))
    }

    /// The pool, unless another thread is getting it right now.
    pub(crate) fn get(&self) -> Option<Pool<S>> {
        self.0
            .with(|pool| pool.get_or_insert_with(Pool::default).clone())
    }
}

impl<S: Storage> Clone for SharedPool<S> {
    fn clone(&self) -> Self {
        // Make the pool now, or each clone would later make one of its own.
        Self(TryLock::new(self.get()))
    }
}

/// An arena, and the pool to return it to.
#[derive(Debug, Clone)]
pub struct Lease<S: Storage> {
    pub(super) arena: Arena<S>,
    pool: Option<Pool<S>>,
}

impl<S: Storage> Lease<S> {
    pub(super) fn new(arena: Arena<S>, pool: Option<&Pool<S>>) -> Self {
        Self {
            arena,
            pool: pool.cloned(),
        }
    }

    /// If many results are alive, keep a copy that has no spare room, and give the
    /// memory that has some back for the next symbol.
    ///
    /// A caller that keeps results then holds less, and the next parse need not
    /// allocate as it grows. One that drops them never pays for a copy.
    pub(super) fn settle(&mut self) {
        if !self.pool.as_ref().is_some_and(Pool::is_crowded) {
            return;
        }
        let exact = self.arena.clone();
        // Dropping it gives the memory back.
        drop(Self {
            arena: core::mem::replace(&mut self.arena, exact),
            pool: self.pool.take(),
        });
    }
}

impl<S: Storage> Drop for Lease<S> {
    fn drop(&mut self) {
        // The last holder of the pool has nobody to keep the memory for.
        if let Some(pool) = &self.pool
            && pool.is_shared()
        {
            pool.give_arena(core::mem::take(&mut self.arena));
        }
    }
}

#[cfg(test)]
mod tests;
