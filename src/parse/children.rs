//! The child list shared by the reference-counted AST backends.

use alloc::vec::Vec;

/// A node's children, stored inline up to two.
///
/// Most nodes wrap one child or pair two, so only longer lists allocate.
#[derive(Clone)]
pub enum Children<T> {
    None,
    One([T; 1]),
    Two([T; 2]),
    Many(Vec<T>),
}

impl<T> Children<T> {
    pub(crate) fn as_slice(&self) -> &[T] {
        match self {
            Self::None => &[],
            Self::One(children) => children,
            Self::Two(children) => children,
            Self::Many(children) => children,
        }
    }

    /// Append a child, moving the list to the heap at the third one.
    pub(crate) fn push(&mut self, child: T) {
        *self = match core::mem::replace(self, Self::None) {
            Self::None => Self::One([child]),
            Self::One([first]) => Self::Two([first, child]),
            Self::Two([first, second]) => {
                let mut children = Vec::with_capacity(4);
                children.extend([first, second, child]);
                Self::Many(children)
            }
            Self::Many(mut children) => {
                children.push(child);
                Self::Many(children)
            }
        };
    }
}

impl<T: core::fmt::Debug> core::fmt::Debug for Children<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.as_slice().fmt(f)
    }
}

impl<T> From<[T; 1]> for Children<T> {
    fn from(children: [T; 1]) -> Self {
        Self::One(children)
    }
}

impl<T> From<[T; 2]> for Children<T> {
    fn from(children: [T; 2]) -> Self {
        Self::Two(children)
    }
}

impl<T> From<Vec<T>> for Children<T> {
    fn from(children: Vec<T>) -> Self {
        if children.is_empty() {
            return Self::None;
        }
        match <[T; 1]>::try_from(children) {
            Ok(one) => Self::One(one),
            Err(children) => <[T; 2]>::try_from(children).map_or_else(Self::Many, Self::Two),
        }
    }
}
