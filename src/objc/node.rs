//! Objective-C symbol model and budgets.
//!
//! Objective-C has no single C++-style mangling: the linker exposes runtime
//! metadata under a handful of documented prefixes, and developer tools also
//! show method spellings. The model mirrors those name families instead of
//! inventing a source-level syntax.
//!
//! The parser allocates nothing. The input,
//! work, depth and output budgets bound untrusted names.

use crate::flat::{Flat, flat_nodes};

flat_nodes!();

/// The nodes of one symbol: a root and at most three parts.
pub(super) type Tree<'a> = Flat<'a, Kind, NodeData, 3>;

/// What an Objective-C node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// Apple, Mach-O or GNUstep runtime metadata, at the root; its
    /// [`NodeData::Metadata`] tells which record. Children, each when the record
    /// has one: the [`Self::Subject`], the [`Self::Category`] and the
    /// [`Self::Member`].
    Metadata,
    /// `-[Class selector:]` or `+[Class selector:]`, at the root, told apart by
    /// [`NodeData::Method`]. Children: the [`Self::Class`], the
    /// [`Self::Category`] if there is one and the [`Self::Selector`].
    Method,
    /// `__block_descriptor_…` or `___block_descriptor_…`, at the root. The text
    /// is the compiler's data after the prefix.
    BlockDescriptor,

    /// The class, protocol or index a metadata record belongs to.
    Subject,
    /// The class of a method.
    Class,
    /// The name of a category, or several separated by `|`.
    Category,
    /// The instance variable or other member a metadata record is about.
    Member,
    /// The selector of a method, with its colons.
    Selector,
}

/// What an Objective-C node carries besides text and children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeData {
    /// Nothing.
    None,
    /// Which record a [`Kind::Metadata`] is.
    Metadata(MetadataKind),
    /// Which methods a [`Kind::Method`] is one of.
    Method(MethodKind),
}

/// A runtime metadata kind.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MetadataKind {
    /// A class object (`_OBJC_CLASS_$_Foo`, `_OBJC_CLASS_Foo`, …).
    Class,
    /// A metaclass object.
    Metaclass,
    /// A class reference (`_OBJC_REF_CLASS_Foo`).
    ClassRef,
    /// A class initialiser (`_OBJC_INIT_CLASS_Foo`).
    ClassInit,
    /// A class name string (`_OBJC_ClassName_Object`).
    ClassName,
    /// A category (`__OBJC_$_CATEGORY_Foo_$_Bar`).
    Category,
    /// An instance-method list.
    InstanceMethods,
    /// A class-method list.
    ClassMethods,
    /// A property list.
    PropertyList,
    /// A class property list.
    ClassPropertyList,
    /// An Objective-C exception type (`_OBJC_EHTYPE_$_Foo`).
    ExceptionType,
    /// An instance-ivar list.
    InstanceVariables,
    /// A class-ivar list.
    ClassVariables,
    /// A protocol.
    Protocol,
    /// A protocol reference.
    ProtocolRef,
    /// A protocol label.
    ProtocolLabel,
    /// A protocol's required instance methods.
    ProtocolInstanceMethods,
    /// A protocol's required class methods.
    ProtocolClassMethods,
    /// A protocol's optional instance methods.
    ProtocolOptionalInstanceMethods,
    /// A protocol's optional class methods.
    ProtocolOptionalClassMethods,
    /// A protocol's property list.
    ProtocolPropertyList,
    /// A protocol's parent protocol references.
    ProtocolRefs,
    /// A protocol's method type strings.
    ProtocolMethodTypes,
    /// A category's instance-method list.
    CategoryInstanceMethods,
    /// A category's class-method list.
    CategoryClassMethods,
    /// A category's property list.
    CategoryPropertyList,
    /// A category's adopted protocols.
    CategoryProtocols,
    /// A class's adopted protocols.
    ClassProtocols,
    /// A class's read-only metadata.
    ClassData,
    /// A metaclass's read-only metadata.
    MetaclassData,
    /// One instance variable (`_OBJC_IVAR_$_Foo._ivar`).
    Ivar,
    /// A GNUstep ivar offset (`__objc_ivar_offset_Foo._ivar`).
    IvarOffset,
    /// A GNUstep ivar offset value.
    IvarOffsetValue,
    /// A method name string (`_OBJC_METH_VAR_NAME_0`).
    MethodName,
    /// A method type string (`_OBJC_METH_VAR_TYPE_0`).
    MethodType,
    /// The runtime module (`_OBJC_Module`).
    Module,
    /// The runtime symbol list (`_OBJC_SYMBOLS`).
    Symbols,
    /// The selector table (`_OBJC_SELECTOR_TABLE`).
    SelectorTable,
    /// Selector references (`_OBJC_SELECTOR_REFERENCES_`).
    SelectorReferences,
}

impl MetadataKind {
    /// The canonical description used by the printer.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Metaclass => "metaclass",
            Self::ClassRef => "class ref",
            Self::ClassInit => "class init",
            Self::ClassName => "class name",
            Self::Category => "category",
            Self::InstanceMethods => "instance methods",
            Self::ClassMethods => "class methods",
            Self::PropertyList => "property list",
            Self::ClassPropertyList => "class property list",
            Self::ExceptionType => "exception type",
            Self::InstanceVariables => "instance variables",
            Self::ClassVariables => "class variables",
            Self::Protocol => "protocol",
            Self::ProtocolRef => "protocol ref",
            Self::ProtocolLabel => "protocol label",
            Self::ProtocolInstanceMethods => "protocol instance methods",
            Self::ProtocolClassMethods => "protocol class methods",
            Self::ProtocolOptionalInstanceMethods => "protocol optional instance methods",
            Self::ProtocolOptionalClassMethods => "protocol optional class methods",
            Self::ProtocolPropertyList => "protocol property list",
            Self::ProtocolRefs => "protocol refs",
            Self::ProtocolMethodTypes => "protocol method types",
            Self::CategoryInstanceMethods => "category instance methods",
            Self::CategoryClassMethods => "category class methods",
            Self::CategoryPropertyList => "category property list",
            Self::CategoryProtocols => "category protocols",
            Self::ClassProtocols => "class protocols",
            Self::ClassData => "class data",
            Self::MetaclassData => "metaclass data",
            Self::Ivar => "ivar",
            Self::IvarOffset => "ivar offset",
            Self::IvarOffsetValue => "ivar offset value",
            Self::MethodName => "method name",
            Self::MethodType => "method type",
            Self::Module => "module",
            Self::Symbols => "symbols",
            Self::SelectorTable => "selector table",
            Self::SelectorReferences => "selector references",
        }
    }
}

/// The receiver kind of a method display form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MethodKind {
    /// `-[Class selector:]`.
    Instance,
    /// `+[Class selector:]`.
    Class,
}

impl MethodKind {
    /// The sigil printed before the bracket.
    #[must_use]
    pub const fn sign(self) -> char {
        match self {
            Self::Instance => '-',
            Self::Class => '+',
        }
    }
}
