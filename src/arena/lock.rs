//! A lock that is never waited for.

use core::cell::UnsafeCell;
use core::fmt;
use core::panic::{RefUnwindSafe, UnwindSafe};
use core::sync::atomic::{AtomicBool, Ordering};

/// A value that one thread at a time may use. `std` has `Mutex::try_lock` for
/// this, `core` nothing.
#[derive(Default)]
pub struct TryLock<T> {
    busy: AtomicBool,
    value: UnsafeCell<T>,
}

// SAFETY: `with` is the only access to the value through a shared reference,
// and gives it to one thread at a time, so `T: Send` is enough.
#[expect(unsafe_code, reason = "`core` has no lock")]
unsafe impl<T: Send> Sync for TryLock<T> {}

// A panic in `with` frees the lock. The pool keeps memory in it, whose content
// is cleared before use.
impl<T: UnwindSafe> UnwindSafe for TryLock<T> {}
impl<T: UnwindSafe> RefUnwindSafe for TryLock<T> {}

impl<T> TryLock<T> {
    pub(super) const fn new(value: T) -> Self {
        Self {
            busy: AtomicBool::new(false),
            value: UnsafeCell::new(value),
        }
    }

    /// The result of `f` on the value, or `None` at once when it is in use, by
    /// another thread or by a caller of this one.
    pub(super) fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        /// Frees the lock, also when `f` panics.
        struct Free<'a>(&'a AtomicBool);

        impl Drop for Free<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }

        if self.busy.swap(true, Ordering::Acquire) {
            return None;
        }
        let _free = Free(&self.busy);
        // SAFETY: `busy` was false and stays true until `_free` is dropped, so
        // there is no other reference to the value. This one cannot outlive
        // `f`, which takes it with any lifetime.
        #[expect(unsafe_code, reason = "`core` has no lock")]
        let value = unsafe { &mut *self.value.get() };
        Some(f(value))
    }
}

impl<T> fmt::Debug for TryLock<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TryLock").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
