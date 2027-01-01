//! Itanium C++ ABI demangling printer.
//!
//! Renders a parsed [`Ast`] as demangled C++ text. The text follows the
//! conventions of the LLVM demangler (`llvm-cxxfilt`), which the vendored
//! libc++abi corpus pins (`refs/cpp/itanium/DemangleTestCases.inc`).
//!
//! Printing has two halves. Declarators cannot be written left to right from
//! the tree alone: `RA5_i` is `int (&) [5]`, with the reference inside the
//! parentheses and the array bounds after them, and a function's return type
//! surrounds the function's own name. Every node therefore exposes a left part
//! ([`Printer::print_left`]) and, when [`Printer::has_rhs`] holds, a right part
//! ([`Printer::print_right`]). Expressions additionally carry a precedence so
//! that operands are parenthesised exactly where C++ needs it.
//!
//! The node graph may be a DAG, so a print is bounded by three deterministic
//! budgets: recursion depth, node visits and output bytes.
//!
//! Two productions are lossy in the AST, and the printer documents the gap at
//! the point of use:
//!
//! - cast expressions (`dc`, `sc`, `cc`, `rc`) share the `Expression` node but
//!   carry their distinct spelling in `text`;
//! - an argument pack (`J...E`) and a pack expansion type (`Dp <type>`) share
//!   [`Kind::Pack`]; the parser records which one it built in the node text.

use crate::role::{Role, Sink};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use super::Ast;
use super::graph::Children;
use super::names::role;
use super::node::{Kind, NodeRef};
use super::print_buffer::{PrintBuffer, PrintLimits};
use crate::ParseErrorKind;

/// Pack index sentinel: no pack expansion is in progress.
const NO_PACK: usize = usize::MAX;

/// Render `ast` and return the printer's visit/depth/byte counts.
#[cfg(test)]
pub fn stats<W: Sink + ?Sized>(
    ast: &Ast<'_>,
    out: &mut W,
) -> Result<(usize, u32, usize), fmt::Error> {
    let mut printer = Printer::new();
    printer.print(ast.root())?;
    let (visits, depth, bytes) = (
        printer.buf.visits(),
        printer.buf.max_depth(),
        printer.buf.bytes(),
    );
    out.write_str(printer.buf.text())?;
    Ok((visits, depth, bytes))
}

/// Print `ast` within `limits` and drop the text, or name what stops it.
///
/// A template parameter prints as the argument it stands for, so a short symbol can
/// ask for text that doubles at every nesting level. Only a run can tell.
pub fn trial(ast: &Ast<'_>, limits: PrintLimits) -> Result<(), ParseErrorKind> {
    let mut printer = Printer::new();
    printer.buf.limit(limits);
    printer
        .print(ast.root())
        .map_err(|fmt::Error| printer.buf.exhausted().unwrap_or(ParseErrorKind::Invalid))
}

/// Render `ast` into `out`.
pub fn print<W: Sink + ?Sized>(ast: &Ast<'_>, out: &mut W) -> fmt::Result {
    let mut printer = Printer::new();
    if out.has_roles() {
        printer.buf.record_roles();
        printer.own = super::names::own(ast);
    }
    match super::names::function(ast.root()) {
        Some(function) if out.omits_signature() => {
            let name = Printer::required(function, 0)?;
            printer.with_arguments_of(name, |printer| printer.print(name))?;
        }
        _ => printer.print(ast.root())?,
    }
    printer.buf.write_to(out)
}

/// Operator precedence, weakest last.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Precedence {
    Primary,
    Postfix,
    Unary,
    Cast,
    PtrMem,
    Multiplicative,
    Additive,
    Shift,
    Spaceship,
    Relational,
    Equality,
    And,
    Xor,
    Ior,
    AndIf,
    OrIf,
    Conditional,
    Assign,
    Comma,
    Default,
}

/// A declarator property that decides how a type is parenthesised.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TypeProperty {
    /// The type has a right part.
    Right,
    /// The type is a (possibly qualified) array.
    Array,
    /// The type is a (possibly qualified) function.
    Function,
}

/// The base name of a name prefix, used by constructors and destructors.
enum BaseName<'a> {
    /// A name node whose leaf identifier is the base name.
    Name(NodeRef<'a>),
    /// The base name of a well-known substitution.
    Text(&'static str),
}

/// What a `<template-param>` may refer to at some point of the print.
#[derive(Clone, Copy)]
struct Scope<'a> {
    kind: ScopeKind<'a>,
    /// The scope around this one, as an index into [`Printer::scopes`].
    outer: Option<usize>,
}

#[derive(Clone, Copy)]
enum ScopeKind<'a> {
    /// The template arguments of the entity being printed.
    Arguments(NodeRef<'a>),
    /// The signature of a lambda, whose `auto` parameters are encoded as template
    /// parameters.
    Lambda(NodeRef<'a>),
}

/// The meaning of a `<template-param>` where it is printed.
enum Parameter<'a> {
    /// A template argument, and the scope its own parameters refer to.
    Argument(NodeRef<'a>, Option<usize>),
    /// A parameter in the signature of a lambda.
    Lambda(NodeRef<'a>),
    /// A parameter inside the argument it stands for, which prints as nothing.
    Itself,
    /// No argument list in scope has this parameter.
    Missing,
}

/// One pass over an [`Ast`], writing text into an owned buffer.
struct Printer<'a> {
    /// Output text, recursion depth and node-visit accounting.
    buf: PrintBuffer,
    /// The node that names the symbol, when the sink wants the roles.
    own: Option<NodeRef<'a>>,
    /// Element of the pack being expanded, or [`NO_PACK`].
    pack_index: usize,
    /// Number of elements in the pack being expanded, or [`NO_PACK`].
    pack_max: usize,
    /// The scopes entered and not left yet; [`Self::scope`] tells which are visible.
    scopes: Vec<Scope<'a>>,
    /// The innermost visible scope.
    ///
    /// A template parameter means what it says where it is printed, not where it was
    /// parsed: a compiler writes the `T_` of two templates as one substitution. An
    /// argument is printed in the scope around its list, so every parameter leads
    /// outwards and none can lead back to itself.
    scope: Option<usize>,
    /// Template template parameters whose inner declarations are being
    /// printed, outermost first.
    ///
    /// Each one introduces one more template parameter level above the lambda
    /// signature it belongs to.
    template_template_decls: Vec<NodeRef<'a>>,
    /// Invented `$T`-style indices, counted per parameter kind in print order.
    synthetic_indices: BTreeMap<usize, usize>,
    /// Next invented index for each parameter kind: type, non-type, template.
    synthetic_next: [usize; 3],
    /// Base name of the name component most recently printed.
    base: Option<BaseName<'a>>,
    /// Depth of open parentheses inside template arguments.
    paren_depth: u32,
    /// True while printing template arguments.
    inside_template: bool,
}

impl<'a> Printer<'a> {
    fn new() -> Self {
        Self {
            buf: PrintBuffer::new(),
            own: None,
            pack_index: NO_PACK,
            pack_max: NO_PACK,
            scopes: Vec::new(),
            scope: None,
            template_template_decls: Vec::new(),
            synthetic_indices: BTreeMap::new(),
            synthetic_next: [0; 3],
            base: None,
            paren_depth: 0,
            inside_template: false,
        }
    }

    fn write_decimal(&mut self, value: usize) -> fmt::Result {
        let mut buffer = [0_u8; 20];
        let mut index = buffer.len();
        let mut value = value;
        loop {
            index -= 1;
            buffer[index] = b'0' + u8::try_from(value % 10).unwrap_or(0);
            value /= 10;
            if value == 0 {
                break;
            }
        }
        let text = core::str::from_utf8(&buffer[index..]).map_err(|_| fmt::Error)?;
        self.buf.write(text)
    }

    /// Open a parenthesis, tracking it inside template arguments.
    fn print_open(&mut self, ch: char) -> fmt::Result {
        if self.inside_template {
            self.paren_depth += 1;
        }
        self.buf.write_char(ch)
    }

    /// Close a parenthesis opened with [`Self::print_open`].
    fn print_close(&mut self, ch: char) -> fmt::Result {
        if self.inside_template {
            self.paren_depth = self.paren_depth.saturating_sub(1);
        }
        self.buf.write_char(ch)
    }

    const fn in_parens_in_template_args(&self) -> bool {
        self.paren_depth > 0
    }

    fn required(node: NodeRef<'a>, index: usize) -> Result<NodeRef<'a>, fmt::Error> {
        node.child(index).ok_or(fmt::Error)
    }

    // -- the left/right protocol ------------------------------------------

    /// Print a node: its left part and, if it has one, its right part.
    fn print(&mut self, node: NodeRef<'a>) -> fmt::Result {
        self.buf.enter()?;
        let result = (|| {
            self.print_left(node)?;
            if self.has_rhs(node)? {
                self.print_right(node)?;
            }
            Ok(())
        })();
        self.buf.leave();
        result
    }

    /// Print a node as an operand, parenthesising it when its precedence is
    /// weaker than `precedence`.
    fn print_as_operand(
        &mut self,
        node: NodeRef<'a>,
        precedence: Precedence,
        strictly_weaker: bool,
    ) -> fmt::Result {
        let paren = self.precedence(node)? >= precedence as u8 + u8::from(strictly_weaker);
        if paren {
            self.print_open('(')?;
        }
        self.print(node)?;
        if paren {
            self.print_close(')')?;
        }
        Ok(())
    }

    /// Print a comma-separated list of operands, dropping separators whose
    /// element printed nothing (an empty pack expansion).
    fn print_with_comma(&mut self, nodes: impl IntoIterator<Item = NodeRef<'a>>) -> fmt::Result {
        let mut first = true;
        for node in nodes {
            let before = self.buf.position();
            if !first {
                self.buf.write(", ")?;
            }
            let after = self.buf.position();
            self.print_as_operand(node, Precedence::Comma, false)?;
            if after == self.buf.position() {
                self.buf.truncate(before);
                continue;
            }
            first = false;
        }
        Ok(())
    }

    /// True when the node has a component that prints after its children.
    ///
    /// Only the qualified-type wrapper, packs and resolved template parameters
    /// forward this property: a pointer, reference or member pointer is itself
    /// printed whole once its pointee's right part is done.
    fn has_rhs(&mut self, node: NodeRef<'a>) -> Result<bool, fmt::Error> {
        self.type_property(node, TypeProperty::Right)
    }

    /// True for a (possibly qualified) array type.
    fn has_array(&mut self, node: NodeRef<'a>) -> Result<bool, fmt::Error> {
        self.type_property(node, TypeProperty::Array)
    }

    /// True for a (possibly qualified) function type.
    fn has_function(&mut self, node: NodeRef<'a>) -> Result<bool, fmt::Error> {
        self.type_property(node, TypeProperty::Function)
    }

    fn type_property(
        &mut self,
        node: NodeRef<'a>,
        property: TypeProperty,
    ) -> Result<bool, fmt::Error> {
        Ok(match node.kind() {
            Kind::ArrayType => property != TypeProperty::Function,
            Kind::FunctionType => property != TypeProperty::Array,
            Kind::QualifiedType | Kind::AbiTag => {
                let inner = Self::required(node, 0)?;
                self.type_property(inner, property)?
            }
            Kind::PointerType | Kind::ReferenceType | Kind::RvalueReferenceType => {
                if property == TypeProperty::Right {
                    let inner = Self::required(node, 0)?;
                    self.type_property(inner, property)?
                } else {
                    false
                }
            }
            Kind::MemberPointerType => {
                if property == TypeProperty::Right {
                    let member = Self::required(node, 1)?;
                    self.type_property(member, property)?
                } else {
                    false
                }
            }
            Kind::Function => property == TypeProperty::Right,
            Kind::TemplateParam => match self.parameter(node)? {
                Parameter::Argument(argument, scope) => {
                    self.within(scope, |printer| printer.type_property(argument, property))?
                }
                _ => false,
            },
            // A `J...E` argument pack reports the property of the element it
            // is currently printing; a `Dp` expansion reports none.
            Kind::Pack => {
                if !Self::is_argument_pack(node)? {
                    return Ok(false);
                }
                self.start_pack_expansion(node);
                match node.child(self.pack_index) {
                    Some(element) => self.type_property(element, property)?,
                    None => false,
                }
            }
            _ => false,
        })
    }

    /// The expression precedence of a node; declarations and names are
    /// primary.
    fn precedence(&mut self, node: NodeRef<'a>) -> Result<u8, fmt::Error> {
        let precedence = match node.kind() {
            Kind::Expression => expression_precedence(node)?,
            Kind::TemplateParam => {
                if let Parameter::Argument(argument, scope) = self.parameter(node)? {
                    return self.within(scope, |printer| printer.precedence(argument));
                }
                Precedence::Primary
            }
            _ => Precedence::Primary,
        };
        Ok(precedence as u8)
    }

    // -- left parts --------------------------------------------------------

    fn print_left(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let before = self.buf.set_role(role(node, self.own));
        let result = self.print_left_part(node);
        let _ = self.buf.set_role(before);
        result
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per node kind the printer renders"
    )]
    fn print_left_part(&mut self, node: NodeRef<'a>) -> fmt::Result {
        match node.kind() {
            Kind::Data => {
                let name = Self::required(node, 0)?;
                self.with_arguments_of(name, |printer| printer.print(name))
            }
            Kind::Encoding | Kind::UnqualifiedName | Kind::Parameter => {
                self.print(Self::required(node, 0)?)
            }
            Kind::Function => self.print_function_left(node),
            Kind::TransactionClone => self.print_special_name("transaction clone for ", node),
            Kind::ComplexType => {
                self.print(Self::required(node, 0)?)?;
                self.print_qualifiers(node)
            }
            Kind::VTable => self.print_special_name("vtable for ", node),
            Kind::Vtt => self.print_special_name("VTT for ", node),
            Kind::TypeInfo => self.print_special_name("typeinfo for ", node),
            Kind::TypeInfoName => self.print_special_name("typeinfo name for ", node),
            Kind::GuardVariable => self.print_special_name("guard variable for ", node),
            Kind::ReferenceTemporary => self.print_special_name("reference temporary for ", node),
            Kind::TlsInit => {
                self.print_special_name("thread-local initialization routine for ", node)
            }
            Kind::TlsWrapper => self.print_special_name("thread-local wrapper routine for ", node),
            Kind::CtorVtable => {
                self.buf.write("construction vtable for ")?;
                self.print(Self::required(node, 1)?)?;
                self.buf.write("-in-")?;
                self.print(Self::required(node, 0)?)
            }
            Kind::Thunk => self.print_thunk(node),
            Kind::TemplateParamObject => {
                self.print_special_name("template parameter object for ", node)
            }
            Kind::BlockInvoke => self.print_special_name("invocation function for block in ", node),
            // A decoration the demangler reports in parentheses after the
            // name: a trailing `.suffix` and LLVM's allocation-token prefix
            // print the same way, and a suffix comes first because it wraps the
            // name before the token decorates the symbol.
            Kind::DotSuffix | Kind::AllocToken => {
                self.print(Self::required(node, 0)?)?;
                self.buf.write(" (")?;
                self.buf.write(node.text().ok_or(fmt::Error)?)?;
                self.buf.write_char(')')
            }
            Kind::Name | Kind::NestedName | Kind::LocalName | Kind::AbiTag => self.print_name(node),
            Kind::Identifier | Kind::Substitution => self.print_identifier(node),
            Kind::FriendName => {
                self.buf.write("friend ")?;
                self.print(Self::required(node, 0)?)
            }
            Kind::Requirement => self.print_requirement(node),
            Kind::RequiresExpression => self.print_requires_expression(node),
            Kind::PackIndexType => {
                let pack = Self::required(node, 0)?;
                let index = Self::required(node, 1)?;
                self.print_open('(')?;
                self.print_pack_subscript_operand(pack, false)?;
                self.print_close(')')?;
                self.buf.write_char('[')?;
                self.print(index)?;
                self.buf.write_char(']')
            }
            Kind::VendorQualifier => self.buf.write(node.text().ok_or(fmt::Error)?),
            Kind::OperatorName => self.print_operator_name(node),
            Kind::CtorDtorName => self.print_ctor_dtor(node),
            Kind::UnnamedType => {
                // The AST stores the one-based type index; the ABI number is two
                // less, and is omitted for the first type.
                let index = node.text().and_then(parse_usize).ok_or(fmt::Error)?;
                self.buf.write("'unnamed")?;
                if index > 1 {
                    self.write_decimal(index - 2)?;
                }
                self.buf.write("'")
            }
            Kind::Lambda => self.print_lambda(node),
            Kind::TemplateArgs => self.print_template_args(node),
            Kind::TemplateParam => match self.parameter(node)? {
                Parameter::Argument(argument, scope) => self.within(scope, |printer| {
                    printer.print_template_param_argument(argument)
                }),
                Parameter::Lambda(lambda) => self.print_lambda_template_param(node, lambda),
                Parameter::Itself => Ok(()),
                Parameter::Missing => Err(fmt::Error),
            },
            Kind::TemplateParamDecl => self.print_template_param_decl(node),
            Kind::ParameterList => self.print_parameters(node),
            Kind::Pack => self.print_pack(node),
            Kind::Literal => self.print_literal(node),
            Kind::Expression => self.print_expression(node),
            Kind::Decltype => {
                self.buf.write("decltype")?;
                self.print_open('(')?;
                self.print(Self::required(node, 0)?)?;
                self.print_close(')')
            }
            Kind::VendorType => {
                // `u <source-name>`: a vendor extended type, printed as the
                // extended name.
                self.print(Self::required(node, 0)?)
            }
            Kind::VendorExtQualifier => {
                // `U <source-name> [<template-args>] <type>`: the type first,
                // then the qualifier.
                self.print(Self::required(node, 0)?)?;
                self.buf.write(" ")?;
                self.buf.write(node.text().ok_or(fmt::Error)?)?;
                node.child(1)
                    .map_or(Ok(()), |arguments| self.print(arguments))
            }
            Kind::ObjCProtocolType => {
                let inner = Self::required(node, 0)?;
                let protocol = node.text().ok_or(fmt::Error)?;
                if is_objc_object(inner)? {
                    self.buf.write("id")?;
                } else {
                    self.print(inner)?;
                }
                self.buf.write_char('<')?;
                self.buf.write(protocol)?;
                self.buf.write_char('>')
            }
            Kind::PostfixQualifiedType => {
                self.print(Self::required(node, 0)?)?;
                self.buf.write(node.text().ok_or(fmt::Error)?)
            }
            Kind::ElaboratedType => {
                self.buf.write(node.text().ok_or(fmt::Error)?)?;
                self.buf.write(" ")?;
                self.print(Self::required(node, 0)?)
            }
            Kind::VectorType => {
                let element = Self::required(node, node.child_count() - 1)?;
                self.print(element)?;
                self.buf.write(" vector[")?;
                match (node.text(), node.child_count()) {
                    (Some(dimension), _) => self.buf.write(dimension)?,
                    (None, 2) => self.print(Self::required(node, 0)?)?,
                    _ => {}
                }
                self.buf.write_char(']')
            }
            Kind::ExceptionSpec => {
                self.buf.write(node.text().ok_or(fmt::Error)?)?;
                if node.is_leaf() {
                    return Ok(());
                }
                self.print_open('(')?;
                if node.text() == Some("noexcept") {
                    self.print_as_operand(Self::required(node, 0)?, Precedence::Default, false)?;
                } else {
                    self.print_with_comma(node.children())?;
                }
                self.print_close(')')
            }
            Kind::ExplicitObjectParameter => {
                self.buf.write("this ")?;
                self.print(Self::required(node, 0)?)
            }
            Kind::GlobalName => {
                self.buf.write("::")?;
                self.print(Self::required(node, 0)?)
            }
            Kind::DestructorName => {
                self.buf.write_char('~')?;
                self.print(Self::required(node, 0)?)
            }
            Kind::StructuredBinding => {
                self.buf.write_char('[')?;
                self.print_with_comma(node.children())?;
                self.buf.write_char(']')
            }
            Kind::Subobject => {
                let ty = Self::required(node, 0)?;
                let expression = Self::required(node, 1)?;
                self.print(expression)?;
                self.buf.write(".<")?;
                self.print(ty)?;
                self.buf.write(" at offset ")?;
                self.buf.write(node.text().ok_or(fmt::Error)?)?;
                self.buf.write_char('>')
            }
            Kind::ModuleName => {
                let flags = node.text().ok_or(fmt::Error)?;
                for (index, name) in node.children().iter().enumerate() {
                    if index > 0 {
                        let partition = flags.as_bytes().get(index) == Some(&b'1');
                        self.buf.write_char(if partition { ':' } else { '.' })?;
                    }
                    self.print(name)?;
                }
                Ok(())
            }
            Kind::ModuleInitializer => {
                self.buf.write("initializer for module ")?;
                self.print(Self::required(node, 0)?)
            }
            Kind::FunctionAttribute => {
                self.buf.write("[")?;
                self.buf.write(node.text().ok_or(fmt::Error)?)?;
                self.buf.write_char(':')?;
                self.print_with_comma(node.children())?;
                self.buf.write_char(']')
            }
            Kind::BuiltinType => {
                self.buf.write(node.text().ok_or(fmt::Error)?)?;
                match node.child(0) {
                    // A `DB`/`DU` `_BitInt` with a dependent size.
                    Some(size) => {
                        self.print_open('(')?;
                        self.print(size)?;
                        self.print_close(')')
                    }
                    None => Ok(()),
                }
            }
            Kind::PointerType => {
                let pointee = Self::required(node, 0)?;
                if is_objc_id(pointee) {
                    // `id<proto>` is already a pointer, so `P` adds nothing.
                    return self.print_left(pointee);
                }
                self.print_left(pointee)?;
                if self.has_array(pointee)? {
                    self.buf.write(" ")?;
                }
                if self.has_array(pointee)? || self.has_function(pointee)? {
                    self.buf.write_char('(')?;
                }
                self.buf.write("*")
            }
            Kind::ReferenceType | Kind::RvalueReferenceType => {
                let Some((rvalue, pointee, scope)) = self.collapse_reference(node)? else {
                    return Ok(());
                };
                self.within(scope, |printer| {
                    printer.print_left(pointee)?;
                    if printer.has_array(pointee)? {
                        printer.buf.write(" ")?;
                    }
                    if printer.has_array(pointee)? || printer.has_function(pointee)? {
                        printer.buf.write_char('(')?;
                    }
                    Ok(())
                })?;
                self.buf.write(if rvalue { "&&" } else { "&" })
            }
            Kind::QualifiedType => {
                let child = Self::required(node, 0)?;
                self.print_left(child)?;
                if child.kind() != Kind::FunctionType {
                    self.print_qualifiers(node)?;
                }
                Ok(())
            }
            Kind::ArrayType => {
                let base = Self::required(node, node.child_count() - 1)?;
                self.print_left(base)
            }
            Kind::FunctionType => {
                self.print_left(Self::required(node, 0)?)?;
                self.buf.write(" ")
            }
            Kind::MemberPointerType => {
                let member = Self::required(node, 1)?;
                self.print_left(member)?;
                if self.has_array(member)? || self.has_function(member)? {
                    self.buf.write_char('(')?;
                } else {
                    self.buf.write(" ")?;
                }
                self.print(Self::required(node, 0)?)?;
                self.buf.write("::*")
            }
            // `Opaque`, and a kind this printer does not know (which can only
            // come from a newer AST vocabulary): refuse to print rather than
            // emit misleading text.
            _ => Err(fmt::Error),
        }
    }

    // -- right parts -------------------------------------------------------

    fn print_right(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let before = self.buf.set_role(role(node, self.own));
        let result = self.print_right_part(node);
        let _ = self.buf.set_role(before);
        result
    }

    fn print_right_part(&mut self, node: NodeRef<'a>) -> fmt::Result {
        match node.kind() {
            Kind::PointerType => {
                let pointee = Self::required(node, 0)?;
                if self.has_array(pointee)? || self.has_function(pointee)? {
                    self.buf.write_char(')')?;
                }
                self.print_right(pointee)
            }
            Kind::ReferenceType | Kind::RvalueReferenceType => {
                let Some((_, pointee, scope)) = self.collapse_reference(node)? else {
                    return Ok(());
                };
                self.within(scope, |printer| {
                    if printer.has_array(pointee)? || printer.has_function(pointee)? {
                        printer.buf.write_char(')')?;
                    }
                    printer.print_right(pointee)
                })
            }
            Kind::QualifiedType => {
                let child = Self::required(node, 0)?;
                if child.kind() == Kind::FunctionType {
                    // The qualifiers belong to the function type: they print
                    // before its ref-qualifier.
                    self.print_function_type_right(child, node.text())?;
                    Ok(())
                } else {
                    self.print_right(child)
                }
            }
            Kind::ArrayType => {
                if self.buf.last_char() != Some(']') {
                    self.buf.write(" ")?;
                }
                self.buf.write_char('[')?;
                match (node.text(), node.child_count()) {
                    (Some(dimension), _) => self.buf.write(dimension)?,
                    (None, 2) => self.print(Self::required(node, 0)?)?,
                    _ => {}
                }
                self.buf.write_char(']')?;
                let base = Self::required(node, node.child_count() - 1)?;
                self.print_right(base)
            }
            Kind::FunctionType => self.print_function_type_right(node, None),
            Kind::MemberPointerType => {
                let member = Self::required(node, 1)?;
                if self.has_array(member)? || self.has_function(member)? {
                    self.buf.write_char(')')?;
                }
                self.print_right(member)
            }
            Kind::Function => self.print_function_right(node),
            Kind::TemplateParam => {
                match self.parameter(node)? {
                    Parameter::Argument(argument, scope) => self.within(scope, |printer| {
                        printer.print_template_param_right(argument)
                    }),
                    // A lambda's artificial parameter has no right part; its
                    // name was printed by the declarator.
                    _ => Ok(()),
                }
            }
            Kind::Pack => self.print_pack_right(node),
            _ => Ok(()),
        }
    }

    /// Print the cv-qualifiers of a qualified type.
    fn print_qualifiers(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let text = node.text().ok_or(fmt::Error)?;
        self.buf.write(" ")?;
        self.buf.write(text)
    }

    /// Print the right part of a function type: parameters, the return type's
    /// right part, then any cv-qualifiers and the ref-qualifier.
    fn print_function_type_right(
        &mut self,
        node: NodeRef<'a>,
        cv_qualifiers: Option<&str>,
    ) -> fmt::Result {
        self.print_open('(')?;
        self.print_parameters(Self::required(node, 1)?)?;
        self.print_close(')')?;
        self.print_right(Self::required(node, 0)?)?;
        if let Some(qualifiers) = cv_qualifiers {
            self.buf.write(" ")?;
            self.buf.write_role(Role::Qualifier, qualifiers)?;
        }
        if let Some(text) = node.text() {
            let ref_qualifier = text.strip_prefix("extern \"C\"").map_or(text, str::trim);
            if !ref_qualifier.is_empty() {
                self.buf.write(" ")?;
                self.buf.write_role(Role::Qualifier, ref_qualifier)?;
            }
        }
        match node.child(2) {
            Some(spec) => {
                self.buf.write(" ")?;
                self.print(spec)
            }
            None => Ok(()),
        }
    }

    /// Follow a chain of references, collapsing it to a single reference kind.
    /// Returns the referenced type with the scope to print it in, or `None` for a
    /// reference to itself, which prints as nothing.
    fn collapse_reference(
        &mut self,
        node: NodeRef<'a>,
    ) -> Result<Option<(bool, NodeRef<'a>, Option<usize>)>, fmt::Error> {
        let mut rvalue = node.kind() == Kind::RvalueReferenceType;
        let (mut current, mut scope) = self.syntax_node(Self::required(node, 0)?, self.scope)?;
        while matches!(
            current.kind(),
            Kind::RvalueReferenceType | Kind::ReferenceType
        ) {
            if current.kind() == Kind::ReferenceType {
                rvalue = false;
            }
            (current, scope) = self.syntax_node(Self::required(current, 0)?, scope)?;
        }
        if current.kind() == Kind::TemplateParam
            && matches!(self.parameter_in(current, scope)?, Parameter::Itself)
        {
            return Ok(None);
        }
        Ok(Some((rvalue, current, scope)))
    }

    /// Resolve the node that actually carries the syntax: template parameters
    /// are replaced by the argument they refer to in `scope`.
    fn syntax_node(
        &mut self,
        node: NodeRef<'a>,
        scope: Option<usize>,
    ) -> Result<(NodeRef<'a>, Option<usize>), fmt::Error> {
        let (mut current, mut scope) = (node, scope);
        while current.kind() == Kind::TemplateParam {
            let Parameter::Argument(argument, outer) = self.parameter_in(current, scope)? else {
                break;
            };
            scope = outer;
            current = argument;
            if Self::is_pack_table_entry(argument)? {
                self.start_pack_expansion(argument);
                match argument.child(self.pack_index) {
                    Some(element) => current = element,
                    None => break,
                }
            }
        }
        Ok((current, scope))
    }

    // -- names -------------------------------------------------------------

    fn print_special_name(&mut self, prefix: &str, node: NodeRef<'a>) -> fmt::Result {
        self.buf.write(prefix)?;
        self.print(Self::required(node, 0)?)
    }

    fn print_thunk(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let offset = node.text().ok_or(fmt::Error)?;
        if offset.matches("offset(").count() > 1 {
            self.buf.write("covariant return thunk to ")?;
        } else if offset.starts_with("virtual offset") {
            self.buf.write("virtual thunk to ")?;
        } else {
            self.buf.write("non-virtual thunk to ")?;
        }
        self.print(Self::required(node, 0)?)
    }

    fn print_identifier(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let text = node.text().ok_or(fmt::Error)?;
        if node.kind() == Kind::Substitution {
            return self.buf.write(short_substitution(text));
        }
        if text.starts_with("_GLOBAL__N") {
            self.buf.write("(anonymous namespace)")
        } else {
            self.buf.write(text)
        }
    }

    fn print_operator_name(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let text = node.text().ok_or(fmt::Error)?;
        self.buf.write(text)?;
        // A conversion operator stores only `operator`; its target type is the
        // single child.
        if text == "operator" {
            let target = Self::required(node, 0)?;
            self.buf.write(" ")?;
            self.print(target)?;
        }
        Ok(())
    }

    fn print_ctor_dtor(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let code = node.text().ok_or(fmt::Error)?;
        let is_dtor = code.starts_with('D');
        let base = self.base.take().ok_or(fmt::Error)?;
        let result = (|| {
            if is_dtor {
                self.buf.write("~")?;
            }
            match &base {
                BaseName::Text(text) => self.buf.write(text),
                BaseName::Name(node) => self.print_identifier(*node),
            }
        })();
        self.base = Some(base);
        result
    }

    /// Print a requirement of a requires-expression.
    fn print_requirement(&mut self, node: NodeRef<'a>) -> fmt::Result {
        match node.text().ok_or(fmt::Error)? {
            "typename" => {
                self.buf.write("typename ")?;
                self.print(Self::required(node, 0)?)
            }
            "requires" => {
                self.buf.write("requires ")?;
                self.print(Self::required(node, 0)?)
            }
            "simple" => self.print(Self::required(node, 0)?),
            modifiers => {
                self.buf.write_char('{')?;
                self.print(Self::required(node, 0)?)?;
                self.buf.write_char('}')?;
                if modifiers.contains("noexcept") {
                    self.buf.write(" noexcept")?;
                }
                if let Some(ty) = node.child(1) {
                    self.buf.write(" -> ")?;
                    self.print(ty)?;
                }
                Ok(())
            }
        }
    }

    /// Print `requires [(params)] { requirement; ... }`.
    fn print_requires_expression(&mut self, node: NodeRef<'a>) -> fmt::Result {
        self.buf.write("requires ")?;
        let mut requirements = node.children();
        if let Some(first) = requirements.first()
            && first.kind() == Kind::ParameterList
        {
            self.print_open('(')?;
            self.print_parameters(first)?;
            self.print_close(')')?;
            self.buf.write(" ")?;
            requirements = requirements.skip(1);
        }
        self.buf.write_char('{')?;
        for requirement in requirements {
            self.buf.write(" ")?;
            self.print(requirement)?;
            self.buf.write_char(';')?;
        }
        self.buf.write(" }")
    }

    /// Print the pack operand of a pack subscript.
    ///
    /// A template parameter that resolves to an argument pack prints all of its
    /// elements. `ellipsis` appends the `...` the reference demangler emits for
    /// the expression form of the subscript.
    fn print_pack_subscript_operand(&mut self, node: NodeRef<'a>, ellipsis: bool) -> fmt::Result {
        if node.kind() == Kind::TemplateParam
            && let Parameter::Argument(argument, scope) = self.parameter(node)?
            && argument.kind() == Kind::Pack
            && Self::is_argument_pack(argument)?
        {
            self.within(scope, |printer| {
                printer.print_with_comma(argument.children())
            })?;
            if ellipsis {
                self.buf.write("...")?;
            }
            return Ok(());
        }
        self.print(node)
    }

    fn print_lambda(&mut self, node: NodeRef<'a>) -> fmt::Result {
        if node.text() == Some("block-literal") {
            // `Ub`: a block literal, which has no closure index or signature.
            return self.buf.write("'block-literal'");
        }
        self.buf.write("'lambda")?;
        // The AST stores the one-based closure index; the ABI number is two
        // less, and is omitted for the first closure.
        if let Some(index) = node.text().and_then(parse_usize)
            && index > 1
        {
            self.write_decimal(index - 2)?;
        }
        self.buf.write("'")?;
        self.print_lambda_declarator(node)
    }

    /// Print `<template-params> [requires <expr>] (params)` of a lambda.
    fn print_lambda_declarator(&mut self, node: NodeRef<'a>) -> fmt::Result {
        self.with_scope(ScopeKind::Lambda(node), |printer| {
            printer.print_lambda_signature(node)
        })
    }

    fn print_lambda_signature(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let (decls, params) = split_lambda_children(node);
        if !decls.is_empty() {
            let saved = core::mem::replace(&mut self.inside_template, true);
            self.buf.write_char('<')?;
            for (index, decl) in decls.iter().enumerate() {
                if index > 0 {
                    self.buf.write(", ")?;
                }
                self.print_template_param_decl(*decl)?;
            }
            self.buf.write_char('>')?;
            self.inside_template = saved;
        }
        if let Some(clause) = requires_clause(node) {
            self.buf.write(" requires ")?;
            self.print(Self::required(clause, 0)?)?;
            self.buf.write(" ")?;
        }
        self.print_open('(')?;
        self.print_with_comma(params)?;
        self.print_close(')')
    }

    fn print_template_param_decl(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let keyword = node.text().ok_or(fmt::Error)?;
        match keyword {
            // `Ty`: an unnamed type parameter.
            "Ty" => {
                self.buf.write("typename ")?;
                self.print_decl_name(node)
            }
            // `Tn <type>`: an unnamed non-type parameter.
            "Tn" => {
                let ty = Self::required(node, 0)?;
                self.print_left(ty)?;
                if !self.has_rhs(ty)? {
                    self.buf.write(" ")?;
                }
                self.print_decl_name(node)?;
                if self.has_rhs(ty)? {
                    self.print_right(ty)?;
                }
                Ok(())
            }
            // `Tk <name> [<template-args>]`: a constrained type parameter.
            "Tk" => {
                self.print(Self::required(node, 0)?)?;
                self.buf.write(" ")?;
                self.print_decl_name(node)
            }
            // `Tt <decl>* [Q <expr>] E`: a template template parameter.
            "Tt" => {
                let saved = core::mem::replace(&mut self.inside_template, true);
                self.buf.write("template<")?;
                self.template_template_decls.push(node);
                let mut first = true;
                for decl in node.children() {
                    if decl.kind() == Kind::RequiresClause {
                        continue;
                    }
                    if !first {
                        self.buf.write(", ")?;
                    }
                    first = false;
                    self.print_template_param_decl(decl)?;
                }
                let _ = self.template_template_decls.pop();
                self.buf.write(">")?;
                if let Some(clause) = requires_clause(node) {
                    self.buf.write(" requires ")?;
                    self.print(Self::required(clause, 0)?)?;
                }
                self.buf.write(" typename ")?;
                self.inside_template = saved;
                self.print_decl_name(node)
            }
            // `Tp <decl>`: a parameter pack declaration. The ellipsis sits in
            // the declarator, between the type's left part and the name.
            "Tp" => {
                let inner = Self::required(node, 0)?;
                match inner.text() {
                    Some("Tn") => {
                        let ty = Self::required(inner, 0)?;
                        self.print_left(ty)?;
                        if !self.has_rhs(ty)? {
                            self.buf.write(" ")?;
                        }
                        self.buf.write("...")?;
                        self.print_decl_name(inner)?;
                        if self.has_rhs(ty)? {
                            self.print_right(ty)?;
                        }
                        Ok(())
                    }
                    Some("Ty") => {
                        self.buf.write("typename ...")?;
                        self.print_decl_name(inner)
                    }
                    Some("Tk") => {
                        self.print(Self::required(inner, 0)?)?;
                        self.buf.write(" ...")?;
                        self.print_decl_name(inner)
                    }
                    _ => Err(fmt::Error),
                }
            }
            _ => Err(fmt::Error),
        }
    }

    /// Print the `$T`-style name of a template parameter declaration.
    ///
    /// The invented index is global to the symbol and counts declarations of
    /// the same kind in print order, matching the reference demangler.
    fn print_decl_name(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let keyword = node.text().ok_or(fmt::Error)?;
        let kind = match keyword {
            "Ty" | "Tk" | "Tp" => 0,
            "Tn" => 1,
            "Tt" => 2,
            _ => return Err(fmt::Error),
        };
        let prefix = match kind {
            0 => "$T",
            1 => "$N",
            _ => "$TT",
        };
        self.buf.write(prefix)?;
        let address = node.index();
        let index = if let Some(index) = self.synthetic_indices.get(&address) {
            *index
        } else {
            let index = self.synthetic_next[kind];
            self.synthetic_next[kind] = index.checked_add(1).ok_or(fmt::Error)?;
            let _ = self.synthetic_indices.insert(address, index);
            index
        };
        if index > 0 {
            self.write_decimal(index - 1)?;
        }
        Ok(())
    }

    fn print_template_args(&mut self, node: NodeRef<'a>) -> fmt::Result {
        // A `<template-param-decl>` inside an argument list declares a
        // parameter for the enclosing lambda; only its argument prints.
        // A template-head requires-clause belongs to the template parameter
        // list, not to the name the arguments spell.
        let saved = core::mem::replace(&mut self.inside_template, true);
        self.buf.write_char('<')?;
        let mut pending_vendors: Vec<NodeRef<'a>> = Vec::new();
        let mut first = true;
        for argument in node.children() {
            if matches!(
                argument.kind(),
                Kind::TemplateParamDecl | Kind::RequiresClause
            ) {
                continue;
            }
            if argument.kind() == Kind::VendorQualifier {
                pending_vendors.push(argument);
                continue;
            }
            let before = self.buf.position();
            if !first {
                self.buf.write(", ")?;
            }
            let after = self.buf.position();
            self.print_as_operand(argument, Precedence::Comma, false)?;
            for vendor in core::mem::take(&mut pending_vendors) {
                self.buf.write_char('@')?;
                self.print(vendor)?;
            }
            if after == self.buf.position() {
                self.buf.truncate(before);
                continue;
            }
            first = false;
        }
        self.buf.write_char('>')?;
        self.inside_template = saved;
        Ok(())
    }

    /// Print a flattened name.
    fn print_name(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let saved_base = self.base.take();
        let mut components = Vec::new();
        flatten_name(node, &mut components);
        let count = components.len();
        let mut pending_vendors: Vec<NodeRef<'a>> = Vec::new();
        let mut vendor_transform = false;
        let mut printed = false;
        for index in 0..count {
            let component = components[index].clone();
            let node = match component {
                Component::AbiTag(tag) => {
                    self.buf.write("[abi:")?;
                    self.buf.write(tag.text().ok_or(fmt::Error)?)?;
                    self.buf.write_char(']')?;
                    continue;
                }
                Component::Node(node) => node,
            };
            match node.kind() {
                Kind::VendorQualifier => {
                    pending_vendors.push(node);
                    continue;
                }
                Kind::TemplateArgs => {
                    if vendor_transform {
                        // `u <source-name> I <type> E` transforms the type:
                        // `__remove_const(int const)`.
                        self.print_open('(')?;
                        self.print_with_comma(node.children())?;
                        self.print_close(')')?;
                    } else {
                        self.print_template_args(node)?;
                    }
                    continue;
                }
                _ => {}
            }
            if printed {
                self.buf.write("::")?;
            }
            if node.kind() == Kind::Substitution && is_ctor_prefix(&components, index) {
                // A well-known substitution used as a constructor's prefix
                // expands to the class template it abbreviates.
                let text = node.text().ok_or(fmt::Error)?;
                self.buf
                    .write_role(Role::Type, expanded_substitution(text))?;
                self.base = Some(BaseName::Text(substitution_leaf(text)));
            } else {
                self.print(node)?;
                if let Some(base) = base_name(node) {
                    self.base = Some(base);
                }
            }
            printed = true;
            vendor_transform = node.kind() == Kind::VendorType;
            for (position, vendor) in core::mem::take(&mut pending_vendors)
                .into_iter()
                .enumerate()
            {
                self.buf.write(if position == 0 { "@" } else { "." })?;
                self.print(vendor)?;
            }
        }
        self.base = saved_base;
        Ok(())
    }

    // -- functions and parameters -----------------------------------------

    fn print_function_left(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let name = Self::required(node, 0)?;
        self.with_arguments_of(name, |printer| {
            if let Some(return_type) = function_return_type(node)? {
                printer.print_left(return_type)?;
                if !printer.has_rhs(return_type)? {
                    printer.buf.write(" ")?;
                }
            }
            printer.print(name)
        })
    }

    fn print_function_right(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let name = Self::required(node, 0)?;
        self.with_arguments_of(name, |printer| {
            printer.print_open('(')?;
            printer.print_parameters(Self::required(node, function_parameter_index(node)?)?)?;
            printer.print_close(')')?;
            if let Some(return_type) = function_return_type(node)? {
                printer.print_right(return_type)?;
            }
            if let Some(qualifier) = name_qualifier_node(name) {
                printer.buf.write(" ")?;
                printer
                    .buf
                    .write_role(Role::Qualifier, qualifier.text().ok_or(fmt::Error)?)?;
            }
            if let Some(attribute) = function_attribute(node) {
                printer.buf.write(" ")?;
                printer.print(attribute)?;
            }
            if let Some(clause) = requires_clause(node) {
                printer.buf.write(" requires ")?;
                printer.print(Self::required(clause, 0)?)?;
            }
            Ok(())
        })
    }

    fn print_parameters(&mut self, node: NodeRef<'a>) -> fmt::Result {
        // `Kind::Parameter` wrappers are unwrapped by `print_left`, so the
        // child slice can be used directly.
        self.print_with_comma(node.children())
    }

    // -- template parameters and packs ------------------------------------

    /// Run `print` with `scope` as the innermost visible scope.
    fn within<R>(&mut self, scope: Option<usize>, print: impl FnOnce(&mut Self) -> R) -> R {
        let saved = core::mem::replace(&mut self.scope, scope);
        let result = print(self);
        self.scope = saved;
        result
    }

    /// Run `print` inside a new scope.
    fn with_scope<R>(&mut self, kind: ScopeKind<'a>, print: impl FnOnce(&mut Self) -> R) -> R {
        let outer = self.scope;
        self.scopes.push(Scope { kind, outer });
        let result = self.within(Some(self.scopes.len() - 1), print);
        let _ = self.scopes.pop();
        result
    }

    /// Run `print` with the template arguments of `name`, if it has any, in scope.
    fn with_arguments_of(
        &mut self,
        name: NodeRef<'a>,
        print: impl FnOnce(&mut Self) -> fmt::Result,
    ) -> fmt::Result {
        match name_template_args(name) {
            Some(arguments) => self.with_scope(ScopeKind::Arguments(arguments), print),
            None => print(self),
        }
    }

    /// The scopes from `scope` outwards, each with the scope around it.
    fn scopes_from(&self, scope: Option<usize>) -> impl Iterator<Item = Scope<'a>> {
        let mut next = scope;
        core::iter::from_fn(move || {
            let scope = *self.scopes.get(next?)?;
            next = scope.outer;
            Some(scope)
        })
    }

    /// What a template parameter stands for where it is printed.
    fn parameter(&self, node: NodeRef<'a>) -> Result<Parameter<'a>, fmt::Error> {
        self.parameter_in(node, self.scope)
    }

    fn parameter_in(
        &self,
        node: NodeRef<'a>,
        scope: Option<usize>,
    ) -> Result<Parameter<'a>, fmt::Error> {
        if let Some(Scope {
            kind: ScopeKind::Lambda(lambda),
            ..
        }) = self.scopes_from(scope).next()
        {
            return Ok(Parameter::Lambda(lambda));
        }
        let text = node.text().ok_or(fmt::Error)?;
        let index = template_param_index(text).ok_or(fmt::Error)?;
        for scope in self.scopes_from(scope) {
            if let ScopeKind::Arguments(arguments) = scope.kind
                && let Some(argument) = nth_argument(arguments, index)
            {
                return Ok(Parameter::Argument(argument, scope.outer));
            }
        }
        // An argument prints in the scope around its list, so a parameter that only a
        // hidden list has is part of its own argument.
        let itself = self.scopes.iter().any(|scope| {
            matches!(scope.kind, ScopeKind::Arguments(arguments)
                if nth_argument(arguments, index).is_some())
        });
        Ok(if itself {
            Parameter::Itself
        } else {
            Parameter::Missing
        })
    }

    /// Print a resolved template parameter: an unexpanded pack prints its
    /// current element.
    fn print_template_param_argument(&mut self, argument: NodeRef<'a>) -> fmt::Result {
        if Self::is_pack_table_entry(argument)? {
            self.start_pack_expansion(argument);
            let index = self.pack_index;
            if index < argument.child_count() {
                let element = Self::required(argument, index)?;
                self.print_left(element)?;
            }
            return Ok(());
        }
        self.print_left(argument)
    }

    fn print_template_param_right(&mut self, argument: NodeRef<'a>) -> fmt::Result {
        if Self::is_pack_table_entry(argument)? {
            if self.pack_index < argument.child_count() {
                let element = Self::required(argument, self.pack_index)?;
                self.print_right(element)?;
            }
            return Ok(());
        }
        self.print_right(argument)
    }

    /// True for a `J...E` argument pack used as a template parameter table
    /// entry, which prints one element at a time.
    fn is_pack_table_entry(node: NodeRef<'a>) -> Result<bool, fmt::Error> {
        Ok(node.kind() == Kind::Pack && Self::is_argument_pack(node)?)
    }

    /// Start a pack expansion unless one is already running.
    fn start_pack_expansion(&mut self, pack: NodeRef<'a>) {
        if self.pack_max == NO_PACK {
            self.pack_max = pack.child_count();
            self.pack_index = 0;
        }
    }

    /// Print a template parameter reference inside a lambda signature.
    ///
    /// Uses of `auto` in a generic lambda are mangled as artificial template
    /// parameters: they print as the declared parameter name, or as `auto`
    /// when the declaration is not in the signature.
    fn print_lambda_template_param(
        &mut self,
        node: NodeRef<'a>,
        lambda: NodeRef<'a>,
    ) -> fmt::Result {
        let text = node.text().ok_or(fmt::Error)?;
        let (level, index) = template_param_level_index(text).ok_or(fmt::Error)?;
        // The lambda's declarations sit one level above every template argument
        // list that was already in scope where the lambda appears.
        let base = self.scopes_before(lambda).count();
        if level < base {
            // A reference to an enclosing template argument list.
            let argument = self
                .scopes_before(lambda)
                .nth(base - 1 - level)
                .and_then(|(arguments, outer)| Some((nth_argument(arguments, index)?, outer)));
            return match argument {
                Some((argument, outer)) => self.within(outer, |printer| {
                    printer.print_template_param_argument(argument)
                }),
                None => self.buf.write("auto"),
            };
        }
        if level == base {
            // A reference to one of the lambda's own declarations.
            let (decls, _) = split_lambda_children(lambda);
            return match decls.get(index) {
                Some(decl) => self.print_decl_name(*decl),
                None => self.buf.write("auto"),
            };
        }
        // A reference to the declarations of an enclosing `Tt` parameter.
        let depth = level - base - 1;
        if let Some(tt) = self.template_template_decls.get(depth).copied()
            && let Some(decl) = tt.child(index)
        {
            return self.print_decl_name(decl);
        }
        Err(fmt::Error)
    }

    /// The template argument lists that end before `lambda` starts, innermost first,
    /// each with the scope around it.
    ///
    /// A list that holds the lambda, or starts after it (a conversion operator's
    /// own arguments), was not in scope while the lambda was parsed. The `T_` of
    /// `_Z1fIZ4mainEUlT_E_Evv` is an `auto`, not the lambda itself.
    fn scopes_before(
        &self,
        lambda: NodeRef<'a>,
    ) -> impl Iterator<Item = (NodeRef<'a>, Option<usize>)> {
        let start = lambda.span().map_or(0, |span| span.start);
        self.scopes_from(self.scope).filter_map(move |scope| {
            let ScopeKind::Arguments(arguments) = scope.kind else {
                return None;
            };
            let before = arguments.span().is_some_and(|span| span.end <= start);
            before.then_some((arguments, scope.outer))
        })
    }

    /// True for a `J...E` argument pack, false for a `Dp <type>` expansion.
    ///
    /// Both share [`Kind::Pack`]; the parser records the encoded form in the
    /// node text. ASTs built before that marker fall back to the offset of the
    /// last child's span, which is one byte short of the closing `E` for a
    /// `J...E` pack and ends together with a `Dp` pattern.
    fn is_argument_pack(node: NodeRef<'a>) -> Result<bool, fmt::Error> {
        if let Some(text) = node.text() {
            return Ok(text == "J");
        }
        let Some(span) = node.span() else {
            return Err(fmt::Error);
        };
        let Some(last) = node.child(node.child_count().saturating_sub(1)) else {
            // An empty pack can only be the `J...E` form.
            return Ok(true);
        };
        let child_span = last.span().ok_or(fmt::Error)?;
        // `Dp <type>` ends with its pattern, so the spans end together.
        // `J <template-arg>* E` ends with the closing `E`; an `X <expr> E`
        // argument already ends with its own delimiter, so the gap can be two
        // bytes.
        match span.end.checked_sub(child_span.end) {
            Some(0) => Ok(false),
            Some(1 | 2) => Ok(true),
            _ => Err(fmt::Error),
        }
    }

    fn print_pack(&mut self, node: NodeRef<'a>) -> fmt::Result {
        if Self::is_argument_pack(node)? {
            // A `J...E` argument pack prints its elements.
            return self.print_with_comma(node.children());
        }
        self.print_pack_expansion(node)
    }

    fn print_pack_right(&mut self, node: NodeRef<'a>) -> fmt::Result {
        if Self::is_argument_pack(node)? {
            return Ok(());
        }
        let pattern = Self::required(node, 0)?;
        self.print_right(pattern)
    }

    /// Print a `Dp <type>` pack expansion: the pattern once per pack element.
    fn print_pack_expansion(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let pattern = Self::required(node, 0)?;
        self.print_pack_expansion_pattern(pattern)
    }

    /// Print `pattern` once per element of the pack it references.
    fn print_pack_expansion_pattern(&mut self, pattern: NodeRef<'a>) -> fmt::Result {
        let saved_index = self.pack_index;
        let saved_max = self.pack_max;
        self.pack_index = NO_PACK;
        self.pack_max = NO_PACK;
        let start = self.buf.position();
        self.print(pattern)?;
        match self.pack_max {
            // No pack below the pattern: a non-dependent expansion.
            NO_PACK => self.buf.write("...")?,
            // An empty pack prints nothing at all.
            0 => self.buf.truncate(start),
            max => {
                for index in 1..max {
                    self.buf.write(", ")?;
                    self.pack_index = index;
                    self.print(pattern)?;
                }
            }
        }
        self.pack_index = saved_index;
        self.pack_max = saved_max;
        Ok(())
    }

    // -- literals and expressions -----------------------------------------

    fn print_literal(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let ty = Self::required(node, 0)?;
        if !is_type(ty.kind()) {
            // `L <mangled-name> E` names an entity.
            return self.print(ty);
        }
        // A lambda in expression position prints as a closure expression.
        if ty.kind() == Kind::Lambda {
            self.buf.write("[]")?;
            self.print_lambda_declarator(ty)?;
            return self.buf.write("{...}");
        }
        let Some(value) = node.text() else {
            // `L <nullptr type> E` is the `nullptr` literal; a string literal
            // has no encoded value at all.
            if ty.kind() == Kind::BuiltinType && ty.text() == Some("std::nullptr_t") {
                return self.buf.write("nullptr");
            }
            self.buf.write("\"<")?;
            self.print(ty)?;
            return self.buf.write(">\"");
        };
        if ty.kind() == Kind::BuiltinType {
        } else {
            self.print_open('(')?;
            self.print(ty)?;
            self.print_close(')')?;
            return self.print_integer_value(value, "");
        }
        let name = ty.text().ok_or(fmt::Error)?;
        match name {
            "bool" => match value {
                "0" => self.buf.write("false"),
                "1" => self.buf.write("true"),
                _ => {
                    self.buf.write("(bool)")?;
                    self.buf.write(value)
                }
            },
            "std::nullptr_t" => self.buf.write("nullptr"),
            _ => {
                let suffix = match name {
                    "int" => "",
                    "unsigned int" => "u",
                    "long" => "l",
                    "unsigned long" => "ul",
                    "long long" => "ll",
                    "unsigned long long" => "ull",
                    _ => {
                        // Every other type is spelled out in parentheses.
                        self.print_open('(')?;
                        self.print(ty)?;
                        self.print_close(')')?;
                        ""
                    }
                };
                self.print_integer_value(value, suffix)
            }
        }
    }

    /// Print an encoded integer value, with a leading `n` meaning negative.
    fn print_integer_value(&mut self, value: &str, suffix: &str) -> fmt::Result {
        let digits = if let Some(digits) = value.strip_prefix('n') {
            self.buf.write_char('-')?;
            digits
        } else {
            value
        };
        self.buf.write(digits)?;
        self.buf.write(suffix)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per node kind the printer renders"
    )]
    fn print_expression(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let form = node.text().ok_or(fmt::Error)?;
        match form {
            "call" => {
                let callee = Self::required(node, 0)?;
                self.print(callee)?;
                self.print_open('(')?;
                self.print_with_comma(node.children().skip(1))?;
                self.print_close(')')
            }
            "conversion" => {
                let ty = Self::required(node, 0)?;
                self.print_open('(')?;
                self.print(ty)?;
                self.print_close(')')?;
                self.print_open('(')?;
                self.print_with_comma(node.children().skip(1))?;
                self.print_close(')')
            }
            "type-list" => self.print_init_list(node),
            "initializer-list" => {
                self.buf.write_char('{')?;
                self.print_with_comma(node.children())?;
                self.buf.write_char('}')
            }
            "static_cast" | "dynamic_cast" | "const_cast" | "reinterpret_cast" => {
                let ty = Self::required(node, 0)?;
                let operand = Self::required(node, 1)?;
                self.buf.write(form)?;
                let saved = core::mem::replace(&mut self.inside_template, true);
                self.buf.write_char('<')?;
                self.print(ty)?;
                self.buf.write_char('>')?;
                self.inside_template = saved;
                self.print_open('(')?;
                self.print_as_operand(operand, Precedence::Default, false)?;
                self.print_close(')')
            }
            "typeid" | "sizeof" | "alignof" | "noexcept" => {
                self.buf.write(form)?;
                self.buf.write(" ")?;
                self.print_open('(')?;
                self.print(Self::required(node, 0)?)?;
                self.print_close(')')
            }
            "throw" => {
                self.buf.write("throw")?;
                if let Some(operand) = node.child(0) {
                    self.buf.write(" ")?;
                    self.print(operand)?;
                }
                Ok(())
            }
            "member" | "pointer-member" | "member-pointer" | "pointer-to-member" => {
                let symbol = match form {
                    "member" => ".",
                    "pointer-member" => "->",
                    "member-pointer" => ".*",
                    _ => "->*",
                };
                let precedence = expression_precedence(node)?;
                let object = Self::required(node, 0)?;
                let member = Self::required(node, 1)?;
                self.print_as_operand(object, precedence, true)?;
                self.buf.write(symbol)?;
                self.print_as_operand(member, precedence, false)
            }
            "call-parenthesized" => {
                self.print_open('(')?;
                self.print_as_operand(Self::required(node, 0)?, Precedence::Default, false)?;
                self.print_close(')')?;
                self.print_open('(')?;
                self.print_with_comma(node.children().skip(1))?;
                self.print_close(')')
            }
            "braced-field" | "braced-index" | "braced-range" => self.print_braced_expression(node),
            "new" | "new[]" | "::new" | "::new[]" => self.print_new_expression(node, form),
            "delete" | "delete[]" | "::delete" | "::delete[]" => {
                if form.starts_with("::") {
                    self.buf.write("::")?;
                }
                self.buf.write(if form.ends_with("[]") {
                    "delete[] "
                } else {
                    "delete "
                })?;
                self.print(Self::required(node, 0)?)
            }
            "sizeof-pack-list" => {
                self.buf.write("sizeof... ")?;
                self.print_open('(')?;
                self.print_with_comma(node.children())?;
                self.print_close(')')
            }
            "fold-left" | "fold-right" => self.print_fold_expression(node, form),
            "pack" => self.print_pack_expansion(node),
            "sizeof-pack" => {
                self.buf.write("sizeof...")?;
                self.print_open('(')?;
                self.print_pack_expansion_pattern(Self::required(node, 0)?)?;
                self.print_close(')')
            }
            "template-param" => self.print(Self::required(node, 0)?),
            "pack-index" => {
                let pack = Self::required(node, 0)?;
                let index = Self::required(node, 1)?;
                self.print_open('(')?;
                self.print_pack_subscript_operand(pack, true)?;
                self.print_close(')')?;
                self.buf.write_char('[')?;
                self.print(index)?;
                self.buf.write_char(']')
            }
            "member-cast" => {
                let ty = Self::required(node, 0)?;
                let operand = Self::required(node, 1)?;
                self.print_open('(')?;
                self.print(ty)?;
                self.print_close(')')?;
                self.print_open('(')?;
                self.print_as_operand(operand, Precedence::Default, false)?;
                self.print_close(')')
            }
            _ => self.print_operator_expression(node, form),
        }
    }

    /// Print a designated initializer element of a braced initializer list.
    fn print_braced_expression(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let form = node.text().ok_or(fmt::Error)?;
        let init = Self::required(node, node.child_count() - 1)?;
        match form {
            "braced-field" => {
                self.buf.write_char('.')?;
                self.print(Self::required(node, 0)?)?;
            }
            "braced-index" => {
                self.buf.write_char('[')?;
                self.print(Self::required(node, 0)?)?;
                self.buf.write_char(']')?;
            }
            _ => {
                self.buf.write_char('[')?;
                self.print(Self::required(node, 0)?)?;
                self.buf.write(" ... ")?;
                self.print(Self::required(node, 1)?)?;
                self.buf.write_char(']')?;
            }
        }
        if !matches!(
            init.text(),
            Some("braced-field" | "braced-index" | "braced-range")
        ) {
            self.buf.write(" = ")?;
        }
        self.print(init)
    }

    /// Print a new expression: `[::]new[(placement)] <type>[(init)]`.
    fn print_new_expression(&mut self, node: NodeRef<'a>, form: &str) -> fmt::Result {
        if form.starts_with("::") {
            self.buf.write("::")?;
        }
        self.buf
            .write(if form.ends_with("[]") { "new[]" } else { "new" })?;
        let placement = Self::required(node, 0)?;
        if !placement.is_leaf() {
            self.print_open('(')?;
            self.print_with_comma(placement.children())?;
            self.print_close(')')?;
        }
        self.buf.write(" ")?;
        self.print(Self::required(node, 1)?)?;
        let inits = Self::required(node, 2)?;
        if !inits.is_leaf() {
            self.print_open('(')?;
            self.print_with_comma(inits.children())?;
            self.print_close(')')?;
        }
        Ok(())
    }

    /// Print a fold expression.
    ///
    /// The operands print as `[(init|pack) op ]...[ op (pack|init)]`, with the
    /// pack expanded in parentheses.
    fn print_fold_expression(&mut self, node: NodeRef<'a>, form: &str) -> fmt::Result {
        let operator = Self::required(node, 0)?;
        let pack = Self::required(node, 1)?;
        let init = node.child(2);
        let left = form == "fold-left";
        let symbol = operator
            .text()
            .ok_or(fmt::Error)?
            .strip_prefix("operator")
            .map_or("", str::trim_start);
        self.print_open('(')?;
        if !left || init.is_some() {
            if let (Some(init), true) = (&init, left) {
                self.print_as_operand(*init, Precedence::Cast, true)?;
            } else {
                self.print_open('(')?;
                self.print_pack_expansion_pattern(pack)?;
                self.print_close(')')?;
            }
            self.buf.write(" ")?;
            self.buf.write(symbol)?;
            self.buf.write(" ")?;
        }
        self.buf.write("...")?;
        if left || init.is_some() {
            self.buf.write(" ")?;
            self.buf.write(symbol)?;
            self.buf.write(" ")?;
            if let (Some(init), false) = (&init, left) {
                self.print_as_operand(*init, Precedence::Cast, true)?;
            } else {
                self.print_open('(')?;
                self.print_pack_expansion_pattern(pack)?;
                self.print_close(')')?;
            }
        }
        self.print_close(')')
    }

    fn print_operator_expression(&mut self, node: NodeRef<'a>, spelling: &str) -> fmt::Result {
        let symbol = spelling
            .strip_prefix("operator")
            .or_else(|| spelling.strip_prefix("prefix"))
            .map_or(spelling, str::trim_start);
        let operands = node.children();
        let mut each = operands.iter();
        let precedence = expression_precedence(node)?;
        match (each.next(), each.next(), each.next()) {
            (Some(operand), None, _) => {
                // `pp`/`mm` are postfix in expression context.
                if matches!(spelling, "operator++" | "operator--") {
                    self.print_as_operand(operand, precedence, true)?;
                    return self.buf.write(symbol);
                }
                self.buf.write(symbol)?;
                self.print_as_operand(operand, precedence, false)
            }
            (Some(base), Some(index), None) if symbol == "[]" => {
                // `ix`: an array subscript, `base[index]`.
                self.print_as_operand(base, precedence, false)?;
                self.print_open('[')?;
                self.print_as_operand(index, Precedence::Default, false)?;
                self.print_close(']')
            }
            (Some(left), Some(right), None) if matches!(symbol, "->" | "->*") => {
                // Member access operators print without spaces.
                self.print_as_operand(left, precedence, true)?;
                self.buf.write(symbol)?;
                self.print_as_operand(right, precedence, false)
            }
            (Some(left), Some(right), None) => {
                let paren_all = !self.in_parens_in_template_args() && matches!(symbol, ">" | ">>");
                if paren_all {
                    self.print_open('(')?;
                }
                let assign = precedence == Precedence::Assign;
                self.print_as_operand(
                    left,
                    if assign { Precedence::OrIf } else { precedence },
                    !assign,
                )?;
                if symbol != "," {
                    self.buf.write(" ")?;
                }
                self.buf.write(symbol)?;
                self.buf.write(" ")?;
                self.print_as_operand(right, precedence, assign)?;
                if paren_all {
                    self.print_close(')')?;
                }
                Ok(())
            }
            (Some(condition), Some(consequent), Some(alternative)) => {
                self.print_as_operand(condition, Precedence::Conditional, false)?;
                self.buf.write(" ? ")?;
                self.print_as_operand(consequent, Precedence::Default, false)?;
                self.buf.write(" : ")?;
                self.print_as_operand(alternative, Precedence::Assign, true)
            }
            _ => Err(fmt::Error),
        }
    }

    /// Print a braced initializer list, spelling out character arrays as
    /// string literals.
    fn print_init_list(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let ty = Self::required(node, 0)?;
        let inits = node.children().skip(1);
        if is_char_array(ty)? && self.print_string_literal(inits)?.is_some() {
            return Ok(());
        }
        self.print(ty)?;
        self.buf.write_char('{')?;
        self.print_with_comma(inits)?;
        self.buf.write_char('}')
    }

    /// Print initializer elements as a C string literal, if they all are byte
    /// values.
    fn print_string_literal(&mut self, elements: Children<'a>) -> Result<Option<()>, fmt::Error> {
        let mut bytes = Vec::with_capacity(elements.len());
        for element in elements {
            let Some(value) = integer_literal_value(element) else {
                return Ok(None);
            };
            let Ok(byte) = u8::try_from(value) else {
                return Ok(None);
            };
            bytes.push(byte);
        }
        let Ok(text) = String::from_utf8(bytes) else {
            return Ok(None);
        };
        self.buf.write_char('"')?;
        let mut last_numeric_escape = false;
        for value in text.chars() {
            // A numeric escape would swallow a following hex digit, so close
            // and reopen the literal.
            if last_numeric_escape && value.is_ascii_hexdigit() {
                self.buf.write("\"\"")?;
            }
            last_numeric_escape = false;
            match value {
                '\u{7}' => self.buf.write("\\a")?,
                '\u{8}' => self.buf.write("\\b")?,
                '\u{c}' => self.buf.write("\\f")?,
                '\n' => self.buf.write("\\n")?,
                '\r' => self.buf.write("\\r")?,
                '\t' => self.buf.write("\\t")?,
                '\u{b}' => self.buf.write("\\v")?,
                '"' => self.buf.write("\\\"")?,
                '\\' => self.buf.write("\\\\")?,
                value if (value as u32) < 32 || value == '\u{7f}' => {
                    const HEX: &[u8; 16] = b"0123456789ABCDEF";
                    let value = value as usize;
                    self.buf.write_char('\\')?;
                    if value > 7 {
                        self.buf.write_char('x')?;
                    }
                    if value >= 16 {
                        self.buf.write_char(char::from(HEX[value >> 4]))?;
                    }
                    self.buf.write_char(char::from(HEX[value & 0xf]))?;
                    last_numeric_escape = true;
                }
                value => self.buf.write_char(value)?,
            }
        }
        self.buf.write_char('"')?;
        Ok(Some(()))
    }
}

/// One component of a flattened name.
#[derive(Clone)]
enum Component<'a> {
    /// A name component, printed with `::` separators.
    Node(NodeRef<'a>),
    /// An ABI tag, printed directly after the name it tags.
    AbiTag(NodeRef<'a>),
}

/// Flatten a name into printable components.
fn flatten_name<'a>(node: NodeRef<'a>, out: &mut Vec<Component<'a>>) {
    match node.kind() {
        Kind::NestedName => {
            for child in node.children() {
                flatten_name(child, out);
            }
        }
        Kind::Name => {
            if let Some(base) = node.child(0) {
                flatten_name(base, out);
            }
            if let Some(args) = node.child(1) {
                out.push(Component::Node(args));
            }
        }
        Kind::LocalName => {
            if let Some(encoding) = node.child(0) {
                out.push(Component::Node(encoding));
            }
            if let Some(entity) = node.child(1) {
                flatten_name(entity, out);
            }
        }
        Kind::UnqualifiedName => match node.child(0) {
            Some(child) => flatten_name(child, out),
            None => out.push(Component::Node(node)),
        },
        Kind::AbiTag => {
            if let Some(inner) = node.child(0) {
                flatten_name(inner, out);
            }
            out.push(Component::AbiTag(node));
        }
        _ => out.push(Component::Node(node)),
    }
}

/// True when the component at `index` is followed by a constructor or
/// destructor name, which expands well-known substitutions.
fn is_ctor_prefix(components: &[Component<'_>], index: usize) -> bool {
    components[index + 1..]
        .iter()
        .any(|later| matches!(later, Component::Node(node) if node.kind() == Kind::CtorDtorName))
}

/// The base name of a name component, used by constructors and destructors.
fn base_name(node: NodeRef<'_>) -> Option<BaseName<'_>> {
    match node.kind() {
        Kind::Identifier => Some(BaseName::Name(node)),
        Kind::Substitution => node
            .text()
            .map(|text| BaseName::Text(substitution_leaf(text))),
        // The class has no name: `'lambda'()::~()`.
        Kind::Lambda | Kind::UnnamedType => Some(BaseName::Text("")),
        _ => None,
    }
}

/// The return type of a function encoding, when the mangling encodes one.
fn function_return_type(node: NodeRef<'_>) -> Result<Option<NodeRef<'_>>, fmt::Error> {
    match node.child_count() {
        0 | 1 => Ok(None),
        _ => {
            let child = node.child(1).ok_or(fmt::Error)?;
            Ok((child.kind() != Kind::ParameterList).then_some(child))
        }
    }
}

/// The index of a function encoding's parameter list.
fn function_parameter_index(node: NodeRef<'_>) -> Result<usize, fmt::Error> {
    let mut index = node.child_count().checked_sub(1).ok_or(fmt::Error)?;
    while index > 0 {
        let kind = node.child(index).ok_or(fmt::Error)?.kind();
        if kind != Kind::RequiresClause && kind != Kind::FunctionAttribute {
            break;
        }
        index = index.checked_sub(1).ok_or(fmt::Error)?;
    }
    Ok(index)
}

/// The attribute of a function encoding, if it has one.
fn function_attribute(node: NodeRef<'_>) -> Option<NodeRef<'_>> {
    node.children()
        .iter()
        .rev()
        .find(|child| child.kind() == Kind::FunctionAttribute)
}

/// The requires-clause of a function encoding or a lambda, if it has one.
fn requires_clause(node: NodeRef<'_>) -> Option<NodeRef<'_>> {
    node.children()
        .iter()
        .find(|child| child.kind() == Kind::RequiresClause)
}

/// The cv/ref qualifier of the name a function encoding prints.
fn name_qualifier_node(node: NodeRef<'_>) -> Option<NodeRef<'_>> {
    match node.kind() {
        Kind::NestedName if node.text().is_some() => Some(node),
        Kind::LocalName => node.child(1).and_then(|entity| name_qualifier_node(entity)),
        Kind::Name => node.child(0).and_then(|base| name_qualifier_node(base)),
        _ => None,
    }
}

/// The template argument list in scope for a function's parameters.
fn name_template_args(node: NodeRef<'_>) -> Option<NodeRef<'_>> {
    match node.kind() {
        Kind::Name => node.child(1),
        // An inherited constructor's template parameter table is the argument
        // list of the class it inherits from.
        Kind::NestedName
        | Kind::LocalName
        | Kind::OperatorName
        | Kind::UnqualifiedName
        | Kind::CtorDtorName => node.children().iter().rev().find_map(name_template_args),
        Kind::TemplateArgs => Some(node),
        _ => None,
    }
}

/// Split a lambda's children into parameter declarations and parameter types.
///
/// A requires-clause is neither; it is looked up separately.
fn split_lambda_children(node: NodeRef<'_>) -> (Vec<NodeRef<'_>>, Vec<NodeRef<'_>>) {
    let mut decls = Vec::new();
    let mut params = Vec::new();
    for child in node.children() {
        match child.kind() {
            Kind::TemplateParamDecl => decls.push(child),
            Kind::RequiresClause => {}
            _ => params.push(child),
        }
    }
    (decls, params)
}

/// The precedence of an expression node.
#[expect(
    clippy::match_same_arms,
    reason = "one arm per precedence level of the expression table"
)]
fn expression_precedence(node: NodeRef<'_>) -> Result<Precedence, fmt::Error> {
    let form = node.text().ok_or(fmt::Error)?;
    let precedence = match form {
        "call" | "call-parenthesized" | "static_cast" | "dynamic_cast" | "const_cast"
        | "reinterpret_cast" | "typeid" => Precedence::Postfix,
        "conversion" => Precedence::Cast,
        "sizeof" | "alignof" | "noexcept" => Precedence::Unary,
        "member" | "pointer-member" => Precedence::Postfix,
        "member-pointer" | "pointer-to-member" => Precedence::PtrMem,
        "member-cast" => Precedence::Cast,
        "new" | "new[]" | "::new" | "::new[]" | "delete" | "delete[]" | "::delete"
        | "::delete[]" | "sizeof-pack-list" => Precedence::Unary,
        "type-list" | "initializer-list" | "pack" | "sizeof-pack" | "template-param" | "throw"
        | "braced-field" | "braced-index" | "braced-range" | "fold-left" | "fold-right" => {
            Precedence::Primary
        }
        "pack-index" => Precedence::Postfix,
        "prefix++" | "prefix--" => Precedence::Unary,
        _ => operator_precedence(form, node.child_count())?,
    };
    Ok(precedence)
}

/// The precedence of an operator expression.
fn operator_precedence(spelling: &str, arity: usize) -> Result<Precedence, fmt::Error> {
    let precedence = match spelling {
        "operator?" => Precedence::Conditional,
        "operator," => Precedence::Comma,
        "operator->*" => Precedence::PtrMem,
        "operator->" | "operator[]" => Precedence::Postfix,
        "operator++" | "operator--" if arity == 1 => Precedence::Postfix,
        "operator=" | "operator+=" | "operator-=" | "operator*=" | "operator/=" | "operator%="
        | "operator<<=" | "operator>>=" | "operator&=" | "operator|=" | "operator^=" => {
            Precedence::Assign
        }
        "operator&&" => Precedence::AndIf,
        "operator||" => Precedence::OrIf,
        "operator|" => Precedence::Ior,
        "operator^" => Precedence::Xor,
        "operator==" | "operator!=" => Precedence::Equality,
        "operator<=>" => Precedence::Spaceship,
        "operator<<" | "operator>>" => Precedence::Shift,
        _ if arity == 1 => Precedence::Unary,
        "operator+" | "operator-" => Precedence::Additive,
        "operator*" | "operator/" | "operator%" => Precedence::Multiplicative,
        "operator<" | "operator>" | "operator<=" | "operator>=" => Precedence::Relational,
        "operator&" => Precedence::And,
        _ => return Err(fmt::Error),
    };
    Ok(precedence)
}

/// True for an Objective-C protocol-qualified `objc_object`, which prints as
/// `id<proto>` and is already a pointer type.
fn is_objc_id(node: NodeRef<'_>) -> bool {
    node.kind() == Kind::ObjCProtocolType
        && node
            .child(0)
            .is_some_and(|inner| is_objc_object(inner).unwrap_or(false))
}

/// True for the Objective-C `objc_object` class type, which prints as `id`.
fn is_objc_object(node: NodeRef<'_>) -> Result<bool, fmt::Error> {
    let mut current = node;
    loop {
        match current.kind() {
            Kind::UnqualifiedName => current = current.child(0).ok_or(fmt::Error)?,
            Kind::Identifier => return Ok(current.text() == Some("objc_object")),
            _ => return Ok(false),
        }
    }
}

/// True for a `char` array type, whose initializer can print as a string.
fn is_char_array(node: NodeRef<'_>) -> Result<bool, fmt::Error> {
    let mut current = node;
    loop {
        match current.kind() {
            Kind::ArrayType => {
                current = current.child(current.child_count() - 1).ok_or(fmt::Error)?;
            }
            Kind::BuiltinType => return Ok(current.text() == Some("char")),
            _ => return Ok(false),
        }
    }
}

/// The value of an integer literal node, if it is a byte value.
fn integer_literal_value(node: NodeRef<'_>) -> Option<char> {
    if node.kind() != Kind::Literal {
        return None;
    }
    let text = node.text()?;
    if text.is_empty() {
        return None;
    }
    let mut value = 0_u32;
    for byte in text.bytes() {
        let digit = byte.checked_sub(b'0').filter(|digit| *digit < 10)?;
        value = value.checked_mul(10)?.checked_add(u32::from(digit))?;
        if value > 255 {
            return None;
        }
    }
    char::from_u32(value)
}

/// True for the kinds that can appear in a type position.
const fn is_type(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::BuiltinType
            | Kind::PointerType
            | Kind::ReferenceType
            | Kind::RvalueReferenceType
            | Kind::QualifiedType
            | Kind::ComplexType
            | Kind::ArrayType
            | Kind::FunctionType
            | Kind::MemberPointerType
            | Kind::VendorType
            | Kind::Decltype
            | Kind::TemplateParam
            | Kind::Pack
            | Kind::PackIndexType
            | Kind::Name
            | Kind::NestedName
            | Kind::UnqualifiedName
            | Kind::Identifier
            | Kind::Substitution
            | Kind::AbiTag
            | Kind::Lambda
            | Kind::UnnamedType
    )
}

/// The abbreviated spelling of a well-known substitution.
///
/// The AST stores the standard stream types expanded; the demangled text uses
/// the `std::` typedef names.
fn short_substitution(text: &str) -> &str {
    match text {
        "std::basic_istream<char, std::char_traits<char> >" => "std::istream",
        "std::basic_iostream<char, std::char_traits<char> >" => "std::iostream",
        other => other,
    }
}

/// The expanded spelling of a well-known substitution used as a prefix.
///
/// `Ss` abbreviates `std::basic_string<char, std::char_traits<char>,
/// std::allocator<char>>`; a nested name such as `SsC1` names a constructor of
/// that class template, so the abbreviation is spelled out.
fn expanded_substitution(text: &str) -> &str {
    match text {
        "std::string" => "std::basic_string<char, std::char_traits<char>, std::allocator<char>>",
        "std::basic_istream<char, std::char_traits<char> >" => {
            "std::basic_istream<char, std::char_traits<char>>"
        }
        "std::ostream" => "std::basic_ostream<char, std::char_traits<char>>",
        "std::basic_iostream<char, std::char_traits<char> >" => {
            "std::basic_iostream<char, std::char_traits<char>>"
        }
        other => other,
    }
}

/// The leaf name of a well-known substitution, used by constructors.
fn substitution_leaf(text: &str) -> &'static str {
    match text {
        "std::string" | "std::basic_string" => "basic_string",
        "std::basic_istream<char, std::char_traits<char> >" => "basic_istream",
        "std::ostream" => "basic_ostream",
        "std::basic_iostream<char, std::char_traits<char> >" => "basic_iostream",
        "std::allocator" => "allocator",
        "std" => "std",
        _ => "",
    }
}

/// Decode a `<template-param>` reference into a zero-based index.
///
/// The text is the encoded form: `T_` or `T<n>_`. Multi-level references
/// (`TL<level>_..._`) are handled by [`template_param_level_index`] in lambda
/// signatures and rejected elsewhere.
fn template_param_index(text: &str) -> Option<usize> {
    let rest = text.strip_prefix('T')?;
    if rest.starts_with('L') {
        return None;
    }
    let digits = rest.strip_suffix('_')?;
    if digits.is_empty() {
        return Some(0);
    }
    parse_usize(digits)?.checked_add(1)
}

/// The template argument at `index` of an argument list.
///
/// Parameter declarations take a slot in the argument list but are not arguments
/// themselves.
fn nth_argument(arguments: NodeRef<'_>, index: usize) -> Option<NodeRef<'_>> {
    arguments
        .children()
        .iter()
        .filter(|argument| {
            !matches!(
                argument.kind(),
                Kind::TemplateParamDecl | Kind::RequiresClause
            )
        })
        .nth(index)
}

/// Decode a `<template-param>` reference into a level and a zero-based index.
///
/// The ABI counts levels and indices from one, so `TL0__` is level 1, index 0.
fn template_param_level_index(text: &str) -> Option<(usize, usize)> {
    let mut rest = text.strip_prefix('T')?;
    let mut level = 0;
    if let Some(after_level) = rest.strip_prefix('L') {
        let (digits, index) = after_level.split_once('_')?;
        if digits.is_empty() {
            return None;
        }
        level = parse_usize(digits)?.checked_add(1)?;
        rest = index;
    }
    let index = if rest == "_" {
        0
    } else {
        parse_usize(rest.strip_suffix('_')?)?.checked_add(1)?
    };
    Some((level, index))
}

/// Parse a decimal number.
fn parse_usize(text: &str) -> Option<usize> {
    let mut value = 0_usize;
    let mut any = false;
    for byte in text.bytes() {
        let digit = byte.checked_sub(b'0').filter(|digit| *digit < 10)?;
        value = value.checked_mul(10)?.checked_add(usize::from(digit))?;
        any = true;
    }
    any.then_some(value)
}

#[cfg(test)]
mod tests;
