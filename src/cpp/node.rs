//! Immutable node graph for the Itanium C++ AST.
//!
//! Nodes own their children as a sealed slice of [`NodeRef`] handles. A node
//! reused through a substitution is shared, not copied, so the finished graph
//! may be a DAG. Literal text borrows the input; reconstructed text is owned by
//! `Cow`.

use alloc::{borrow::Cow, boxed::Box, rc::Rc, vec::Vec};
use core::fmt;
use core::ops::Range;

/// Shared, reference-counted node handle.
///
/// Cloning a handle only bumps a reference count. Because the graph is
/// `Rc`-owned, [`Node`] (and therefore [`super::Ast`]) is `!Send + !Sync`.
pub type NodeRef<'a> = Rc<Node<'a>>;

/// Node kinds produced by the C++ parsers.
///
/// The core vocabulary is Itanium-shaped and deliberately separate from the
/// Swift and Rust vocabularies. The MSVC parser reuses it where the shape is
/// the same and adds documented MSVC-specific kinds where it is not. Child
/// order is part of the API; see [`Node`] for the per-kind child contract.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// Top-level container of an encoding.
    ///
    /// Children: `[shape]`, where `shape` is [`Kind::Function`], [`Kind::Data`]
    /// or one of the special-name kinds ([`Kind::VTable`], [`Kind::TypeInfo`],
    /// [`Kind::Thunk`], ...). The Itanium grammar has the same three-way split:
    /// `<encoding> ::= <function> | <data> | <special-name>`.
    Encoding,
    /// A function encoding.
    ///
    /// Children: `[name, return_type?, ParameterList, FunctionAttribute?,
    /// RequiresClause?]`. The return type is present only when the mangling
    /// encodes it (function templates); constructors, destructors and
    /// conversion operators do not encode one.
    /// `text` is the space-separated modifier list for the dialects that
    /// encode one (MSVC access/calling convention/cv qualifiers, legacy GNU v2
    /// `static`/cv qualifiers) and is absent for Itanium.
    Function,
    /// A data encoding.
    ///
    /// Children: `[name]`. `text` is the space-separated modifier list for the
    /// legacy dialects that encode one for data names (ARM `static`/cv
    /// qualifiers) and is absent otherwise.
    Data,
    /// A virtual table (`TV <type>`).
    ///
    /// Children: `[type]`.
    VTable,
    /// A virtual table group, the VTT (`TT <type>`).
    ///
    /// Children: `[type]`.
    Vtt,
    /// A run-time type information object (`TI <type>`).
    ///
    /// Children: `[type]`.
    TypeInfo,
    /// A run-time type information name (`TS <type>`).
    ///
    /// Children: `[type]`.
    TypeInfoName,
    /// A guard variable for a function-local static (`GV <name>`).
    ///
    /// Children: `[name]`.
    GuardVariable,
    /// A reference temporary (`GR <name> [<seq-id>] _`).
    ///
    /// Children: `[name]`. `text` is the temporary's index: `0` for the `_`
    /// form, otherwise the decoded sequence id.
    ReferenceTemporary,
    /// A thread-local storage init function (`TH <name>`).
    ///
    /// Children: `[name]`.
    TlsInit,
    /// A thread-local storage wrapper function (`TW <name>`).
    ///
    /// Children: `[name]`.
    TlsWrapper,
    /// A module initializer (`GI <module-name>`).
    ///
    /// Children: `[module_name]`.
    ModuleInitializer,
    /// A construction vtable (`TC <type> <type>`).
    ///
    /// Children: `[complete_object_type, base_object_type]`.
    CtorVtable,
    /// A virtual or non-virtual thunk (`Th`, `Tv`, `Tc`).
    ///
    /// Children: `[encoding]`. `text` is the rendered call offset: one offset
    /// for `Th`/`Tv`, two for the covariant `Tc` form, for example
    /// `offset(-8)` or `virtual offset(0, -16), offset(8)`.
    Thunk,
    /// A template parameter object (`TA <template-arg>`).
    ///
    /// Children: `[template-arg]`.
    TemplateParamObject,
    /// A name or type with template arguments (a template-id).
    ///
    /// Children: `[base_name_or_type, TemplateArgs]`.
    Name,
    /// A local name: a name declared inside a function or local class.
    ///
    /// Children: `[encoding, entity]`, where `encoding` is the enclosing
    /// function encoding and `entity` is the local name (an `Identifier` with
    /// the text `string literal` for the `Es` form). `text` is the
    /// discriminator digits when the mangling carries one.
    ///
    /// The MSVC parser also uses this kind for a scope-only local discriminator
    /// (`?<number>?<encoding>`). That form has children `[encoding]` and the
    /// discriminator in `text`.
    LocalName,
    /// A name with an ABI tag (`B <source-name>`).
    ///
    /// Children: `[name]`. `text` is the tag, without the `[abi:` decoration.
    /// Several tags nest.
    AbiTag,
    /// A nested name (a qualified name).
    ///
    /// Children are `[qualifier, unqualified_name]`, or `[name]` when a
    /// cv/ref qualifier applies to a single-component name. The qualifier is
    /// one of `UnqualifiedName`, `Name`, `NestedName`, `Substitution` or
    /// `TemplateParam`. The qualifier child is the nested-name prefix; there is
    /// no separate prefix node. `text` holds the encoded name's cv/ref
    /// qualifiers (for example `const &`) when present.
    NestedName,
    /// A simple (single-component) name.
    ///
    /// Children: `[Identifier | OperatorName | CtorDtorName]`.
    UnqualifiedName,
    /// A source-name identifier.
    ///
    /// `text` borrows the identifier bytes when they are valid UTF-8. A
    /// component that is not valid UTF-8 is owned and renders each invalid
    /// byte as `\xNN`; no input byte is dropped or replaced.
    Identifier,
    /// An unnamed type introduced by a lambda or a local class (`Ut`).
    ///
    /// `text` is the decoded type index, counting from one.
    UnnamedType,
    /// A closure type introduced by a lambda (`Ul <lambda-sig> E [<number>] _`).
    ///
    /// Children are the lambda's template parameter declarations followed by
    /// its parameter types, in that order; the declarations are
    /// [`Kind::TemplateParamDecl`] nodes. `text` is the decoded closure index,
    /// counting from one, or `block-literal` for the `Ub` form.
    Lambda,
    /// A vendor extended qualifier (`W <source-name>`, a MIPS extension).
    ///
    /// Children are the qualified name's components as usual; this node marks
    /// the vendor namespace the following component belongs to. `text` is the
    /// vendor name.
    VendorQualifier,
    /// A `decltype` type (`Dt <expression> E` or `DT <expression> E`).
    ///
    /// Children: `[expression]`.
    Decltype,
    /// An operator name. `text` is the operator spelling (for example
    /// `operator+`); a conversion operator has the text `operator` and one
    /// child, the conversion target type; a literal operator has the text
    /// `operator"" <suffix>` and one child, the suffix identifier.
    OperatorName,
    /// A constructor or destructor name. `text` is the ABI code (`C1`-`C5`,
    /// `CI1`, `CI2`, `D0`-`D2`, `D4` or `D5`).
    CtorDtorName,
    /// A well-known substitution (`St`, `Sa`, `Sb`, `Ss`, `Si`, `So`, `Sd`).
    ///
    /// `text` is the substituted name. Ordinary substitution references reuse
    /// the referenced node instead of producing a `Substitution` node.
    Substitution,
    /// A template argument list.
    ///
    /// Children: `[argument...]`.
    TemplateArgs,
    /// A template parameter reference. `text` is the encoded reference (`T_`,
    /// `T0_`, `TL1_`, ...).
    ///
    /// The MSVC parser also uses this kind for the pointer-to-member template
    /// arguments `$F`/`$G`/`$H`/`$I`/`$J` (text `$F` ... `$J`) and for the
    /// non-type arguments `$1` and `$E`, whose `text` is `$1` and `&symbol`.
    /// The member-pointer forms keep the referenced symbol, when the
    /// production encodes one, followed by each decoded offset as a
    /// [`Kind::Literal`] child.
    TemplateParam,
    /// A template parameter declaration inside a template argument list.
    ///
    /// `text` is the encoded keyword. Children depend on it:
    ///
    /// - `Ty`: none;
    /// - `Tn <type>`: `[type]`;
    /// - `Tk <name> [<template-args>]`: `[name]`, plus the argument list when
    ///   the concept is a template-id;
    /// - `Tt <decl>* E`: the nested declarations;
    /// - `Tp <decl>`: `[decl]`.
    TemplateParamDecl,
    /// A function parameter list.
    ///
    /// Children: `[Parameter...]`. The new-expression productions also use this
    /// kind for their parenthesized placement-argument and initializer lists,
    /// whose children are then expressions.
    ParameterList,
    /// A friend function name (`F <source-name>` or `F <operator-name>`).
    ///
    /// Children: `[name]`; prints as `friend <name>`.
    FriendName,
    /// A requires-clause (`Q <expression>`).
    ///
    /// Children: `[expression]`. The clause is written after a function's
    /// parameters, after a lambda's template parameter list, and inside a
    /// template argument list, where the reference demangler drops it.
    RequiresClause,
    /// A requires-expression (`rq <requirement>+ E` or
    /// `rQ <type>* _ <requirement>+ E`).
    ///
    /// Children: an optional leading [`Kind::ParameterList`] of parameter
    /// types, then the [`Kind::Requirement`] nodes. Prints as
    /// `requires [(<params>)] { <requirement>; ... }`.
    RequiresExpression,
    /// One requirement of a requires-expression.
    ///
    /// `text` selects the form:
    ///
    /// - `simple`: `[expression]`, printed bare;
    /// - `compound` / `compound noexcept`: `[expression]`, or
    ///   `[expression, type]` for a trailing return-type requirement, printed
    ///   `{<expression>}[ noexcept][ -> <type>]`;
    /// - `typename`: `[type]`, printed `typename <type>`;
    /// - `requires`: `[expression]`, printed `requires <expression>`.
    Requirement,
    /// The type of a C++26 pack indexing expression (`Dy <pack> <index>`).
    ///
    /// Children: `[pack, index]`; prints as `(<pack>)[<index>]`.
    PackIndexType,
    /// One function parameter.
    ///
    /// Children: `[type]`.
    Parameter,
    /// A builtin type. `text` is the readable type name (`int`,
    /// `unsigned long`, `_BitInt(8)`, ...).
    ///
    /// Children: `[size]` for a `DB`/`DU` `_BitInt` whose size is an
    /// instantiation-dependent expression; the name then holds the type without
    /// the parentheses (`_BitInt`, `unsigned _BitInt`).
    BuiltinType,
    /// A pointer type.
    ///
    /// Children: `[pointee]`.
    PointerType,
    /// An lvalue reference type.
    ///
    /// Children: `[pointee]`.
    ReferenceType,
    /// An rvalue reference type.
    ///
    /// Children: `[pointee]`.
    RvalueReferenceType,
    /// A cv-qualified type. `text` is the qualifier string.
    ///
    /// Children: `[type]`.
    QualifiedType,
    /// An array type. `text` is the encoded element count, or `None` for an
    /// unknown bound (`A_`).
    ///
    /// Children: `[element]`.
    ArrayType,
    /// A function type.
    ///
    /// Children: `[return_type, ParameterList]`. The return type is part of the
    /// encoded function type and is never dropped. The MSVC and legacy GNU v2
    /// encodings carry no return type, so they build the one-child form
    /// `[ParameterList]`. `text` holds a ref-qualifier (Itanium) or the
    /// cv-qualifiers of a member function pointer (legacy GNU v2).
    FunctionType,
    /// A pointer to member type.
    ///
    /// Children: `[class, member]`.
    MemberPointerType,
    /// A vendor extended type (`u <source-name>`).
    ///
    /// Children: `[Identifier]`.
    VendorType,
    /// A vendor extended type qualifier (`U <source-name> [<template-args>]
    /// <type>`).
    ///
    /// Children: `[type]`, plus the qualifier's template argument list when
    /// the qualifier is a template-id. `text` is the qualifier name and the
    /// type it qualifies prints first: `U4_farrVKPi` is
    /// `int* const volatile restrict _far` and `U7_ExtIntIXT_EEi` is
    /// `int _ExtInt<79>`.
    VendorExtQualifier,
    /// An Objective-C protocol-qualified object type (`U <objc-name>
    /// <objc-type>`).
    ///
    /// Children: `[type]`. `text` is the protocol name. The `objc_object` type
    /// prints as `id<proto>`; any other type prints as `<type><proto>`.
    ObjCProtocolType,
    /// A type with a suffix spelling, the `Dk`/`DK` constrained placeholders.
    ///
    /// Children: `[base]`. `text` is the suffix, including its leading space:
    /// `Dk1C` is the type `C auto` and `DK1C` is `C decltype(auto)`.
    PostfixQualifiedType,
    /// An elaborated type specifier (`Ts <name>`, `Tu <name>`, `Te <name>`).
    ///
    /// Children: `[name]`. `text` is the tag keyword: `struct`, `union` or
    /// `enum`.
    ElaboratedType,
    /// A vector type (`Dv <dimension> _ <element>`).
    ///
    /// Children: `[element]`, or `[dimension_expression, element]` when the
    /// dimension is an instantiation-dependent expression. `text` is the
    /// encoded dimension digits in the first form and absent in the second.
    VectorType,
    /// A function attribute (`Ua9enable_ifI <template-arg>* E`).
    ///
    /// Children are the attribute's arguments. `text` is the attribute name;
    /// the attribute prints as `[enable_if:arg, ...]` after the parameter list.
    FunctionAttribute,
    /// A parameter pack.
    ///
    /// Children are the pack elements: one pattern for `Dp <type>`, or the
    /// template arguments of a `J...E` argument pack.
    Pack,
    /// The exception specification of a function type.
    ///
    /// Children are the operands: none for `Do` (a plain `noexcept`), one
    /// expression for `DO <expression> E`, or one type per listed exception for
    /// `Dw <type>* E`. `text` is `noexcept` or `throw`.
    ExceptionSpec,
    /// A function type's explicit object parameter (`N H ... E`).
    ///
    /// Children: `[type]`. The encoding marks its first parameter, which
    /// prints as `this <type>`.
    ExplicitObjectParameter,
    /// A globally qualified unresolved name (`gs <base-unresolved-name>`).
    ///
    /// Children: `[name]`; the name prints with a leading `::`.
    GlobalName,
    /// A destructor name (`dn <destructor-name>`).
    ///
    /// Children: `[name]`; prints as `~<name>`.
    DestructorName,
    /// A structured binding name (`DC <source-name>+ E`).
    ///
    /// Children are the bound names; they print as a bracketed list.
    StructuredBinding,
    /// A subobject expression (`so <type> <expression> <offset> ... E`).
    ///
    /// Children: `[type, expression]`. `text` is the rendered byte offset
    /// (`0`, `16`, `-8`); the union selectors and the one-past-the-end marker
    /// are not part of the demangled text. Prints as
    /// `<expression>.<type> at offset <offset>`.
    Subobject,
    /// A module name (`W [P] <source-name>` repeated).
    ///
    /// Children are the sub-names. `text` holds one flag per child: `1` for a
    /// partition (`WP <source-name>`), `0` otherwise. Sub-names after the
    /// first are separated by `:` for a partition and `.` otherwise.
    ModuleName,
    /// An invocation function for a block (`___Z <encoding> _block_invoke`).
    ///
    /// Children: `[encoding]`.
    BlockInvoke,
    /// A trailing `.suffix` on a symbol, which is not part of the mangling.
    ///
    /// Children: `[encoding]`. `text` is the suffix including its leading dot,
    /// for example `.eh`.
    DotSuffix,
    /// LLVM's allocation-token decoration on a symbol (`__alloc_token_`
    /// prefix).
    ///
    /// Children: `[shape]`, where `shape` is the decorated encoding. `text` is
    /// the reported decoration, `.alloc_token`. The decoration is a prefix of
    /// the symbol but the reference demangler writes it in parentheses after
    /// the demangled name, following any `.suffix`.
    AllocToken,
    /// A literal expression, the `<expr-primary>` production.
    ///
    /// Children: `[type]`, or `[encoding]` for the external-name form
    /// `L <mangled-name> E`. `text` is the literal value as encoded (`1`, `n3`,
    /// `3f800000`), and `None` for a string literal (`L <array type> E`) or an
    /// external name.
    Literal,
    /// An expression, as used in template arguments and `decltype`.
    ///
    /// Children are the operands in source order. `text` names the form:
    /// the operator spelling for operator expressions (`operator+`, ...), or
    /// one of `call`, `call-parenthesized`, `conversion`, `type-list`,
    /// `initializer-list`, `cast`, `typeid`, `sizeof`, `alignof`, `noexcept`,
    /// `throw`, `member` (`.`), `pointer-member` (`->`), `member-pointer`
    /// (`.*`), `pointer-to-member` (`->*`), `pack`, `sizeof-pack`,
    /// `sizeof-pack-list`, `template-param`, `braced-field`, `braced-index`,
    /// `braced-range`, `new`, `new[]`, `delete`, `delete[]` (each of the last
    /// four prefixed with `::` for the global form), `fold-left` and
    /// `fold-right` for the non-operator productions, `pack-index` for a
    /// C++26 pack subscript and `member-cast` for the `mc` pointer-to-member
    /// conversion.
    ///
    /// A `pack-index` node's children are `[pack, index]` and it prints as
    /// `(<pack>)[<index>]`; a `member-cast` node's children are
    /// `[type, expression]` and it prints as `(<type>)(<expression>)`.
    ///
    /// A `fold-left`/`fold-right` node's first child is the operator name, then
    /// the pack, then the optional initializer. A `new`/`new[]` node's children
    /// are `[placement, type, initializers]`, where the two lists are
    /// [`Kind::ParameterList`] nodes. A `call-parenthesized` node's first child
    /// is the parenthesized callee and the rest are the arguments.
    Expression,
    /// An MSVC data symbol.
    ///
    /// Children: `[name, type]`. `text` is the storage class: `global`,
    /// `private-static`, `protected-static`, `public-static` or
    /// `function-local-static`.
    Variable,
    /// An MSVC member function encoding.
    ///
    /// Children: `[name, return_type?, ParameterList]`. Constructors,
    /// destructors and other structors have no return type. `text` is the
    /// space-separated modifier list: access (`public`, `protected`,
    /// `private`), `static` or `virtual`, the calling convention, and any
    /// cv/ref qualifiers (`const`, `volatile`, `__restrict`, `__unaligned`,
    /// `&`, `&&`).
    MemberFunction,
    /// An MSVC virtual function table (`??_7`) or local vftable (`??_S`).
    ///
    /// Children: `[class, target_class...]`, where the target classes are the
    /// `{for ...}` base classes. `text` is `const` for a const vftable and
    /// `local` for the `??_S` local form; both may appear as `local const`.
    Vftable,
    /// An MSVC virtual base table (`??_8`).
    ///
    /// Children: `[class, target_class...]`. `text` is `const` for a const
    /// vbtable.
    Vbtable,
    /// An MSVC run-time type information descriptor (`??_R0` through `??_R4`,
    /// and `.?` type descriptor names).
    ///
    /// `text` is the descriptor kind: `type-descriptor`,
    /// `type-descriptor-name`, `base-class-descriptor`,
    /// `base-class-array`, `class-hierarchy-descriptor` or
    /// `complete-object-locator`. A base-class descriptor appends its four
    /// decoded fields, for example `base-class-descriptor (0, -1, 0, 64)`.
    /// Children are `[type]` for a type descriptor and `[class]` for the other
    /// descriptors.
    Rtti,
    /// An MSVC dynamic initializer (`??__E`).
    ///
    /// Children: `[initialized_entity, signature?]`. The signature is the
    /// encoded function encoding, present when the initialized entity is a
    /// static data member and absent for a plain function entity.
    DynamicInitializer,
    /// An MSVC dynamic atexit destructor (`??__F`).
    ///
    /// Children: `[destroyed_entity, signature?]`, as for
    /// [`Kind::DynamicInitializer`].
    DynamicAtexitDestructor,
    /// An MSVC encoded string literal (`??_C`).
    ///
    /// `text` is the decoded literal with trailing NUL characters removed.
    StringLiteral,
    /// An MSVC MD5-mangled name (`??@<32 hex digits>@`).
    ///
    /// `text` is the 32-character hexadecimal digest.
    Md5Name,
    /// An MSVC vcall thunk (`??_9`).
    ///
    /// Children: `[class]`. `text` is the rendered vtable offset and calling
    /// convention, for example `vcall{8, __cdecl}`.
    VCallThunk,
    /// A tagged MSVC type name (`struct`, `class`, `union`, `enum`).
    ///
    /// Children: `[name]`. `text` is the tag keyword.
    TaggedType,
    /// A legacy C++ special name with no Itanium or MSVC equivalent.
    ///
    /// Children: `[shape]`, where `shape` is the wrapped entity. `text` names
    /// the wrapper: `constructors` for the ARM/EDG `__sti__` static
    /// initialiser and `destructors` for the `__std__` static destructor. The
    /// legacy printer renders `global <text> keyed to <shape>`.
    LegacySpecial,
    /// A production the parser can delimit but not model yet.
    ///
    /// `text` is the raw encoded text of the production. Opaque nodes are
    /// reported as partial coverage by the corpus test; they are never emitted
    /// for a fully modelled production.
    Opaque,
}

/// A node's sealed children, stored inline up to two.
///
/// Most nodes wrap one child or pair two, so only longer lists allocate.
pub enum Children<'a> {
    None,
    One([NodeRef<'a>; 1]),
    Two([NodeRef<'a>; 2]),
    Many(Box<[NodeRef<'a>]>),
}

impl<'a> Children<'a> {
    fn as_slice(&self) -> &[NodeRef<'a>] {
        match self {
            Self::None => &[],
            Self::One(children) => children,
            Self::Two(children) => children,
            Self::Many(children) => children,
        }
    }
}

impl<'a> From<[NodeRef<'a>; 1]> for Children<'a> {
    fn from(children: [NodeRef<'a>; 1]) -> Self {
        Self::One(children)
    }
}

impl<'a> From<[NodeRef<'a>; 2]> for Children<'a> {
    fn from(children: [NodeRef<'a>; 2]) -> Self {
        Self::Two(children)
    }
}

impl<'a> From<Vec<NodeRef<'a>>> for Children<'a> {
    fn from(children: Vec<NodeRef<'a>>) -> Self {
        if children.is_empty() {
            return Self::None;
        }
        // Moving a short list inline also avoids the reallocation that sealing
        // a vector with spare capacity costs.
        match <[NodeRef<'a>; 1]>::try_from(children) {
            Ok(one) => Self::One(one),
            Err(children) => <[NodeRef<'a>; 2]>::try_from(children).map_or_else(
                |children| Self::Many(children.into_boxed_slice()),
                Self::Two,
            ),
        }
    }
}

/// One immutable AST node.
///
/// Nodes are constructed by the parser and are never mutated. Public accessors
/// expose the kind, text, input span and sealed children without exposing any
/// interior mutability.
pub struct Node<'a> {
    kind: Kind,
    text: Option<Cow<'a, str>>,
    span: Option<Range<u32>>,
    children: Children<'a>,
    /// Expanded printer visits for this node, counting a shared child once per
    /// reference (saturating).
    print_visits: usize,
    /// Structural printer depth for this node (saturating).
    print_depth: u32,
    /// Conservative expanded output bytes for this node (saturating).
    print_bytes: usize,
}

/// Conservative fixed output bytes charged for every node, covering printer
/// labels, separators and escaping. C++ printers have many short literals.
const PRINT_NODE_OVERHEAD: usize = 256;

impl<'a> Node<'a> {
    /// Build a node from parsed parts.
    pub(crate) fn new(
        kind: Kind,
        text: Option<Cow<'a, str>>,
        span: Option<Range<u32>>,
        children: impl Into<Children<'a>>,
    ) -> NodeRef<'a> {
        Self::build(kind, text, span, children.into(), false)
    }

    /// Build a node; with `flat_prefix` the first child does not deepen the
    /// printer stack.
    fn build(
        kind: Kind,
        text: Option<Cow<'a, str>>,
        span: Option<Range<u32>>,
        children: Children<'a>,
        flat_prefix: bool,
    ) -> NodeRef<'a> {
        let text_len = text.as_deref().map_or(0, str::len).saturating_mul(4);
        let mut print_visits = 1_usize;
        let mut print_depth = 1_u32;
        let mut print_bytes = text_len.saturating_add(PRINT_NODE_OVERHEAD);
        for (index, child) in children.as_slice().iter().enumerate() {
            print_visits = print_visits.saturating_add(child.print_visits());
            let frame = u32::from(!(flat_prefix && index == 0));
            print_depth = print_depth.max(child.print_depth().saturating_add(frame));
            print_bytes = print_bytes.saturating_add(child.print_bytes());
        }
        Rc::new(Self {
            kind,
            text,
            span,
            children,
            print_visits,
            print_depth,
            print_bytes,
        })
    }

    /// Build a scope-chain link whose first child is a prefix the printer
    /// walks in a loop rather than by recursion.
    ///
    /// The Microsoft printer flattens a left-nested `NestedName` chain, so the
    /// prefix does not add a printer stack frame; only the other children do.
    #[cfg(feature = "cpp-msvc")]
    pub(crate) fn new_flat_prefix(
        kind: Kind,
        text: Option<Cow<'a, str>>,
        span: Option<Range<u32>>,
        children: impl Into<Children<'a>>,
    ) -> NodeRef<'a> {
        Self::build(kind, text, span, children.into(), true)
    }

    /// The node kind.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// The node's text, if it has any.
    ///
    /// Borrowed text points into the input symbol. Reconstructed text is owned
    /// by the node; a name component whose bytes are not valid UTF-8 is owned
    /// and escapes each invalid byte as `\xNN`.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// The byte range of the mangled input that produced this node.
    ///
    /// The range covers the whole encoded production, including delimiters and
    /// source-name length prefixes. It is `None` only when the range does not
    /// fit in `u32`.
    #[must_use]
    pub fn span(&self) -> Option<Range<u32>> {
        self.span.clone()
    }

    /// The node's children in order.
    #[must_use]
    pub fn children(&self) -> &[NodeRef<'a>] {
        self.children.as_slice()
    }

    /// The child at `index`, if present.
    #[must_use]
    pub fn child(&self, index: usize) -> Option<NodeRef<'a>> {
        self.children().get(index).cloned()
    }

    /// The number of children.
    #[must_use]
    pub fn child_count(&self) -> usize {
        self.children().len()
    }

    /// True when the node has no children.
    #[must_use]
    pub fn is_leaf(&self) -> bool {
        self.children().is_empty()
    }

    /// Expanded printer visits, counting a shared child once per reference.
    #[must_use]
    pub(crate) const fn print_visits(&self) -> usize {
        self.print_visits
    }

    /// Structural printer depth.
    #[must_use]
    pub(crate) const fn print_depth(&self) -> u32 {
        self.print_depth
    }

    /// Conservative expanded output bytes.
    #[must_use]
    pub(crate) const fn print_bytes(&self) -> usize {
        self.print_bytes
    }
}

impl fmt::Debug for Node<'_> {
    /// Print the node without walking the graph, so a shared DAG cannot make
    /// `Debug` unbounded.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Node")
            .field("kind", &self.kind)
            .field("text", &self.text)
            .field("span", &self.span)
            .field("children", &self.children().len())
            .finish()
    }
}

#[cfg(test)]
mod tests;
