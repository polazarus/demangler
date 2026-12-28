//! The names of a Swift symbol, for [`SymbolInfo`](crate::SymbolInfo).
//!
//! A Swift tree wraps the declaration it is about in any number of layers
//! (thunks, metadata, specializations, `static`); each declaration then holds
//! its context as its first child. The walk peels the layers off and follows
//! the contexts outwards.

use core::fmt;

use super::Ast;
use super::graph::Children;
use super::node::{Accessor, DeinitializerKind, Global, Kind, NodeRef};
use super::printer::Printer;
use crate::SymbolKind;

/// One Swift name.
#[derive(Debug, Clone, Copy)]
pub struct Name<'d> {
    text: Text<'d>,
    args: bool,
}

/// How a name is spelled.
#[derive(Debug, Clone, Copy)]
enum Text<'d> {
    /// An identifier, operator or fixed name.
    Plain(&'d str),
    /// `closure #1` or `implicit closure #1`.
    Closure {
        /// The compiler made the closure.
        implicit: bool,
        /// Its number within the context, from zero.
        index: u32,
    },
    /// `(unknown context at $1234)`.
    Anonymous(NodeRef<'d>),
    /// A name or type that has no single piece of text, as the printer
    /// writes it.
    Printed(NodeRef<'d>),
}

impl<'d> Name<'d> {
    const fn plain(text: &'d str) -> Self {
        Self {
            text: Text::Plain(text),
            args: false,
        }
    }

    pub(crate) const fn as_str(&self) -> Option<&'d str> {
        match self.text {
            Text::Plain(text) => Some(text),
            _ => None,
        }
    }

    pub(crate) const fn has_args(&self) -> bool {
        self.args
    }
}

impl fmt::Display for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.text {
            Text::Plain(text) => f.write_str(text),
            Text::Closure { implicit, index } => {
                if implicit {
                    f.write_str("implicit ")?;
                }
                write!(f, "closure #{}", u64::from(index) + 1)
            }
            Text::Anonymous(node) => {
                f.write_str("(unknown context at ")?;
                Printer::new(f).print(node)?;
                f.write_str(")")
            }
            Text::Printed(node) => Printer::new(f).print(node),
        }
    }
}

/// A symbol's names, innermost first.
#[derive(Debug, Clone)]
pub struct Names<'d> {
    /// The declaration or context to continue from.
    node: Option<NodeRef<'d>>,
}

impl<'d> Names<'d> {
    /// The next name outwards.
    pub(crate) fn next(&mut self) -> Option<Name<'d>> {
        let mut args = false;
        loop {
            let node = self.node.take()?;
            if let Some(inner) = subject(node) {
                args |= has_arguments(node);
                self.node = Some(inner);
                continue;
            }
            let (mut name, context) = declaration(node).unwrap_or((
                // A context that is not a declaration: a type being extended.
                Name {
                    text: Text::Printed(node),
                    args: false,
                },
                None,
            ));
            name.args |= args;
            self.node = context;
            return Some(name);
        }
    }
}

/// True for a layer that binds generic arguments.
fn has_arguments(node: NodeRef<'_>) -> bool {
    matches!(
        node.kind(),
        Kind::BoundGenericClass
            | Kind::BoundGenericStructure
            | Kind::BoundGenericEnum
            | Kind::BoundGenericProtocol
            | Kind::BoundGenericOtherNominal
            | Kind::BoundGenericFunction
    )
}

/// True for a node that stands before the symbol it modifies.
fn is_prefix(node: NodeRef<'_>) -> bool {
    match node.kind() {
        Kind::Attribute | Kind::GenericSpecialization | Kind::FunctionSignatureSpecialization => {
            true
        }
        Kind::Global => node.is_leaf(),
        _ => false,
    }
}

/// The first node of a list that is not a prefix.
fn first_subject(nodes: Children<'_>) -> Option<NodeRef<'_>> {
    nodes.iter().find(|&node| !is_prefix(node))
}

/// The node a layer is about, or `None` when `node` is not a layer.
fn subject(node: NodeRef<'_>) -> Option<NodeRef<'_>> {
    let children = node.children();
    match node.kind() {
        Kind::TopLevel => {
            let mut subjects = children
                .iter()
                .filter(|&child| !is_prefix(child) && child.kind() != Kind::Suffix);
            let found = subjects.next()?;
            // A list of several symbols has no name of its own.
            subjects.next().is_none().then_some(found)
        }
        Kind::Global => match node.global_code()? {
            Global::ProtocolWitnessThunk => children.get(1),
            // Handled as declarations: the name is not in the context's node.
            Global::GlobalVariableOnceFunction | Global::GlobalVariableOnceToken => None,
            _ => first_subject(children),
        },
        Kind::AutoDiffFunction
        | Kind::AutoDiffDerivativeVTableThunk
        | Kind::AutoDiffSubsetParametersThunk
        | Kind::DifferentiabilityWitness => first_subject(children),
        // The first child is the extending module or the generic signature.
        Kind::Extension | Kind::DependentGenericType => children.get(1),
        Kind::Type
        | Kind::TypeMangling
        | Kind::Static
        | Kind::Accessor
        | Kind::Initializer
        | Kind::DefaultArgumentInitializer
        | Kind::PropertyWrapperBackingInitializer
        | Kind::PropertyWrappedFieldInitAccessor
        | Kind::PropertyWrapperInitFromProjectedValue
        | Kind::IVarInitializer
        | Kind::IVarDestroyer
        | Kind::EnumCase
        | Kind::ValueWitness
        | Kind::VTableThunk
        | Kind::KeyPathThunkHelper
        | Kind::CoroutineContinuationPrototype
        | Kind::OpaqueReturnTypeOf
        | Kind::ProtocolConformance => children.first(),
        // The parser also gives a nominal type itself one of these kinds.
        _ if has_arguments(node) && !names_itself(node) => children.first(),
        _ => None,
    }
}

/// True when the second child is the node's own name.
fn names_itself(node: NodeRef<'_>) -> bool {
    node.children()
        .get(1)
        .is_some_and(|child| child.kind().is_decl_name())
}

/// The name a declaration gives, and its context.
fn declaration(node: NodeRef<'_>) -> Option<(Name<'_>, Option<NodeRef<'_>>)> {
    let children = node.children();
    let context = children.first();
    let name = match node.kind() {
        Kind::Module | Kind::Identifier => return Some((Name::plain(node.text()?), None)),
        Kind::Function
        | Kind::Variable
        | Kind::Macro
        | Kind::GenericTypeParamDecl
        | Kind::FreestandingMacroExpansion
        | Kind::AttachedMacroExpansion
        | Kind::MacroExpansionUniqueName => declared(children.get(1)?),
        kind if (kind.is_any_generic() || has_arguments(node)) && names_itself(node) => {
            declared(children.get(1)?)
        }
        Kind::Subscript => Name::plain("subscript"),
        Kind::Allocator if in_class(context) => Name::plain("__allocating_init"),
        Kind::Allocator | Kind::Constructor => Name::plain("init"),
        Kind::Deinitializer => Name::plain(match node.deinitializer_kind() {
            DeinitializerKind::Deallocating if in_class(context) => "__deallocating_deinit",
            DeinitializerKind::IsolatedDeallocating if in_class(context) => {
                "__isolated_deallocating_deinit"
            }
            _ => "deinit",
        }),
        Kind::ExplicitClosure | Kind::ImplicitClosure => Name {
            text: Text::Closure {
                implicit: node.kind() == Kind::ImplicitClosure,
                index: node.entity_index(),
            },
            args: false,
        },
        Kind::AnonymousContext => {
            let name = Name {
                text: Text::Anonymous(context?),
                args: children.get(2).is_some_and(|types| !types.is_leaf()),
            };
            return Some((name, children.get(1)));
        }
        // The protocol an associated type belongs to comes second.
        Kind::DependentAssociatedTypeRef => return Some((declared(context?), children.get(1))),
        // One variable's lazy initialization; several have no single name.
        Kind::Global => {
            let names = children.get(1)?.children();
            if names.len() != 1 {
                return None;
            }
            declared(names.first()?)
        }
        _ => return None,
    };
    Some((name, context))
}

/// A declaration's name, without a private or local name's discriminator.
fn declared(node: NodeRef<'_>) -> Name<'_> {
    let mut name = node;
    while matches!(name.kind(), Kind::LocalDeclName | Kind::PrivateDeclName)
        && let Some(inner) = name.children().get(1)
    {
        name = inner;
    }
    match (name.kind(), name.text()) {
        (
            Kind::Identifier | Kind::InfixOperator | Kind::PrefixOperator | Kind::PostfixOperator,
            Some(text),
        ) => Name::plain(text),
        _ => Name {
            text: Text::Printed(name),
            args: false,
        },
    }
}

/// True when the printer gives this context's initializers their class names.
fn in_class(context: Option<NodeRef<'_>>) -> bool {
    context.is_some_and(|context| matches!(context.kind(), Kind::Class | Kind::BoundGenericClass))
}

/// What one node makes of the symbol, or `None` when that is up to the node it
/// is about.
fn kind_of(node: NodeRef<'_>) -> Option<SymbolKind> {
    Some(match node.kind() {
        Kind::TopLevel => {
            return node
                .children()
                .iter()
                .take_while(|&child| is_prefix(child))
                .find_map(kind_of);
        }
        Kind::Global => global_kind(node.global_code()?),
        // Each attribute marks a thunk: `@objc`, `@nonobjc`, `dynamic`, ...
        Kind::Attribute
        | Kind::AutoDiffDerivativeVTableThunk
        | Kind::AutoDiffSubsetParametersThunk
        | Kind::AutoDiffSelfReorderingReabstractionThunk
        | Kind::VTableThunk
        | Kind::KeyPathThunkHelper => SymbolKind::Thunk,
        Kind::Function => SymbolKind::Function,
        Kind::Variable | Kind::Subscript => match node.accessor_code() {
            None | Some(Accessor::Pseudo) => SymbolKind::Variable,
            Some(_) => SymbolKind::Accessor,
        },
        Kind::Accessor => SymbolKind::Accessor,
        Kind::Allocator | Kind::Constructor => SymbolKind::Constructor,
        Kind::Deinitializer => SymbolKind::Destructor,
        Kind::ExplicitClosure | Kind::ImplicitClosure => SymbolKind::Closure,
        Kind::Initializer
        | Kind::DefaultArgumentInitializer
        | Kind::PropertyWrapperBackingInitializer
        | Kind::PropertyWrappedFieldInitAccessor
        | Kind::PropertyWrapperInitFromProjectedValue
        | Kind::IVarInitializer
        | Kind::IVarDestroyer
        | Kind::EnumCase
        | Kind::ValueWitness
        | Kind::CoroutineContinuationPrototype
        | Kind::AutoDiffFunction
        | Kind::DifferentiabilityWitness
        | Kind::FreestandingMacroExpansion
        | Kind::AttachedMacroExpansion
        | Kind::MacroExpansionUniqueName => SymbolKind::CompilerGenerated,
        _ => return None,
    })
}

/// What a global wrapper makes of the symbol it is about.
const fn global_kind(code: Global) -> SymbolKind {
    match code {
        Global::TypeMetadata
        | Global::FullTypeMetadata
        | Global::TypeMetadataPattern
        | Global::ClassMetaclass
        | Global::NominalTypeDescriptor
        | Global::NominalTypeDescriptorRecord
        | Global::ProtocolDescriptor
        | Global::ProtocolDescriptorRecord
        | Global::OpaqueTypeDescriptor
        | Global::OpaqueTypeDescriptorRecord => SymbolKind::TypeInfo,
        Global::ProtocolWitnessTable
        | Global::ProtocolWitnessTablePattern
        | Global::GenericProtocolWitnessTable
        | Global::ResilientProtocolWitnessTable
        | Global::ProtocolSelfConformanceWitnessTable
        | Global::ValueWitnessTable => SymbolKind::VTable,
        Global::PartialApplyForwarder
        | Global::PartialApplyObjcForwarder
        | Global::ReabstractionThunk
        | Global::ReabstractionThunkHelper
        | Global::DispatchThunk
        | Global::DirectMethodReferenceThunk
        | Global::ProtocolWitnessThunk
        | Global::ProtocolSelfConformanceWitnessThunk
        | Global::BackDeploymentThunk
        | Global::DistributedThunk
        | Global::DynamicallyReplaceableFunctionImpl => SymbolKind::Thunk,
        // Accessors, caches, records, outlined copies and split functions.
        _ => SymbolKind::CompilerGenerated,
    }
}

/// True for a node that is a type, where the top level has no
/// [`Kind::Type`] around it.
const fn is_type_kind(kind: Kind) -> bool {
    kind.is_nominal()
        || matches!(
            kind,
            Kind::BoundGenericProtocol
                | Kind::Tuple
                | Kind::BuiltinTypeName
                | Kind::BuiltinVector
                | Kind::BuiltinFixedArray
                | Kind::BuiltinBorrow
                | Kind::FunctionType
                | Kind::NoEscapeFunctionType
                | Kind::ThinFunctionType
                | Kind::CFunctionPointer
                | Kind::ObjCBlock
                | Kind::EscapingObjCBlock
                | Kind::CalledOnceFunctionType
                | Kind::CalledAtMostOnceFunctionType
                | Kind::AutoClosureType
                | Kind::EscapingAutoClosureType
                | Kind::ImplFunctionType
                | Kind::Metatype
                | Kind::ExistentialMetatype
                | Kind::ProtocolListType
                | Kind::ProtocolListWithAnyObject
                | Kind::ProtocolListWithClass
                | Kind::SugaredOptional
                | Kind::SugaredArray
                | Kind::SugaredInlineArray
                | Kind::SugaredDictionary
                | Kind::SugaredParen
        )
}

/// The function that the symbol is, and not one that it is about.
pub fn function<'d>(ast: &'d Ast<'_>) -> Option<NodeRef<'d>> {
    let mut node = subject(ast.root())?;
    while node.kind() == Kind::Static {
        node = node.children().first()?;
    }
    Some(node)
}

/// The node whose text is the symbol's own name: an identifier, or a declaration
/// such as `init` that has none.
pub fn own<'d>(ast: &'d Ast<'_>) -> Option<NodeRef<'d>> {
    let mut node = ast.root();
    while let Some(inner) = subject(node) {
        node = inner;
    }
    let _ = declaration(node)?;
    let children = node.children();
    let mut name = match node.kind() {
        Kind::Module
        | Kind::Identifier
        | Kind::Subscript
        | Kind::Allocator
        | Kind::Constructor
        | Kind::Deinitializer
        | Kind::ExplicitClosure
        | Kind::ImplicitClosure => return Some(node),
        Kind::AnonymousContext | Kind::DependentAssociatedTypeRef => children.first()?,
        Kind::Global => children.get(1)?.children().first()?,
        _ => children.get(1)?,
    };
    while matches!(name.kind(), Kind::LocalDeclName | Kind::PrivateDeclName)
        && let Some(inner) = name.children().get(1)
    {
        name = inner;
    }
    Some(name)
}

/// The kind of a parsed symbol, and its names.
///
/// The outermost layer decides the kind, the innermost one the names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let mut node = ast.root();
    let mut kind = kind_of(node);
    let mut is_type = false;
    while let Some(inner) = subject(node) {
        is_type |= matches!(node.kind(), Kind::Type | Kind::TypeMangling);
        node = inner;
        kind = kind.or_else(|| kind_of(node));
    }
    let kind = match kind {
        Some(kind) => kind,
        None if is_type || is_type_kind(node.kind()) => SymbolKind::Type,
        None => SymbolKind::Unspecified,
    };
    let named = declaration(node).is_some();
    (
        kind,
        Names {
            node: named.then_some(node),
        },
    )
}
