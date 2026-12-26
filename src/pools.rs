//! Memory a [`crate::Demangler`] keeps from one symbol to the next.

/// One pool for each backend that has one. Clones share them.
#[derive(Debug, Clone, Default)]
pub struct Pools {
    #[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
    pub(crate) cpp: crate::arena::SharedPool<crate::cpp::Storage>,
    #[cfg(feature = "rust")]
    pub(crate) rust: crate::arena::SharedPool<crate::rust::Storage>,
    #[cfg(feature = "swift")]
    pub(crate) swift: crate::arena::SharedPool<crate::swift::Storage>,
    #[cfg(feature = "kotlin-native")]
    pub(crate) kotlin_native: crate::arena::SharedPool<crate::kotlin_native::Storage>,
    #[cfg(feature = "d")]
    pub(crate) d: crate::arena::SharedPool<crate::d::Storage>,
}

impl Pools {
    pub(crate) const fn new() -> Self {
        Self {
            #[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
            cpp: crate::arena::SharedPool::new(),
            #[cfg(feature = "rust")]
            rust: crate::arena::SharedPool::new(),
            #[cfg(feature = "swift")]
            swift: crate::arena::SharedPool::new(),
            #[cfg(feature = "kotlin-native")]
            kotlin_native: crate::arena::SharedPool::new(),
            #[cfg(feature = "d")]
            d: crate::arena::SharedPool::new(),
        }
    }
}
