//! What the nodes of every language's tree have in common.

use core::fmt::Debug;
use core::hash::Hash;

/// A node of the parsed tree of any language.
///
/// The `NodeRef` of each backend module implements it, so one function can walk
/// them all. Code for one language does not need it: `NodeRef` has the same methods
/// itself. The trait is sealed.
///
/// C++, Rust and Swift trees store a part that a symbol refers back to once, under
/// each parent that refers to it. A walk visits it each time, so it can visit many
/// more nodes than are stored: bound a walk of symbols you do not trust.
///
/// ```rust
/// use demangler::Node;
///
/// /// The number of nodes under `node`, up to `limit`.
/// fn size<'t>(node: impl Node<'t>, limit: usize) -> usize {
///     let mut found = 1;
///     for child in node.children() {
///         if found >= limit {
///             break;
///         }
///         found += size(child, limit - found);
///     }
///     found
/// }
/// # #[cfg(feature = "ocaml")]
/// # {
/// let ast = demangler::ocaml::parse(b"camlStdlib__List__map_11", Default::default()).unwrap();
/// assert_eq!(size(ast.root(), 100), 1 + ast.root().child_count());
/// # }
/// ```
pub trait Node<'t>: Copy + Eq + Debug + sealed::Sealed {
    /// The backend's `Kind`.
    type Kind: Copy + Eq + Hash + Debug;
    /// The backend's `NodeData`, or `()` for C++, whose kinds say it all.
    type Data: Copy + PartialEq + Debug;
    /// The iterator over the children.
    type ChildIter: DoubleEndedIterator<Item = Self> + ExactSizeIterator + Clone + Debug;

    /// What the node is.
    fn kind(self) -> Self::Kind;

    /// What the node carries besides text and children.
    fn data(self) -> Self::Data;

    /// The node's text, if it has any.
    ///
    /// In C++ and Swift it is valid UTF-8, and `NodeRef::text` returns a `str`.
    fn text_bytes(self) -> Option<&'t [u8]>;

    /// The node's children, in order.
    fn children(self) -> Self::ChildIter;
}

mod sealed {
    pub trait Sealed {}
}

macro_rules! implement {
    ($backend:ident, $data:ty, |$node:ident| $value:expr, $text:expr) => {
        impl sealed::Sealed for crate::$backend::NodeRef<'_> {}

        impl<'t> Node<'t> for crate::$backend::NodeRef<'t> {
            type Kind = crate::$backend::Kind;
            type Data = $data;
            type ChildIter = crate::$backend::ChildIter<'t>;

            fn kind(self) -> Self::Kind {
                self.kind()
            }

            fn data(self) -> Self::Data {
                let $node = self;
                $value
            }

            fn text_bytes(self) -> Option<&'t [u8]> {
                self.text().map($text)
            }

            fn children(self) -> Self::ChildIter {
                self.children().iter()
            }
        }
    };
}

#[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
implement!(cpp, (), |_node| (), str::as_bytes);
#[cfg(feature = "rust")]
implement!(
    rust,
    crate::rust::NodeData<'t>,
    |node| node.data(),
    core::convert::identity
);
#[cfg(feature = "swift")]
implement!(
    swift,
    crate::swift::NodeData,
    |node| node.data(),
    str::as_bytes
);
#[cfg(feature = "go")]
implement!(
    go,
    crate::go::NodeData,
    |node| node.data(),
    core::convert::identity
);
#[cfg(feature = "objc")]
implement!(
    objc,
    crate::objc::NodeData,
    |node| node.data(),
    core::convert::identity
);
#[cfg(feature = "kotlin-native")]
implement!(
    kotlin_native,
    crate::kotlin_native::NodeData,
    |node| node.data(),
    core::convert::identity
);
#[cfg(feature = "d")]
implement!(
    d,
    crate::d::NodeData,
    |node| node.data(),
    core::convert::identity
);
#[cfg(feature = "jni")]
implement!(
    jni,
    crate::jni::NodeData,
    |node| node.data(),
    core::convert::identity
);
#[cfg(feature = "ada")]
implement!(
    ada,
    crate::ada::NodeData,
    |node| node.data(),
    core::convert::identity
);
#[cfg(feature = "fortran")]
implement!(
    fortran,
    crate::fortran::NodeData,
    |node| node.data(),
    core::convert::identity
);
#[cfg(feature = "delphi")]
implement!(
    delphi,
    crate::delphi::NodeData,
    |node| node.data(),
    core::convert::identity
);
#[cfg(feature = "ocaml")]
implement!(
    ocaml,
    crate::ocaml::NodeData,
    |node| node.data(),
    core::convert::identity
);
