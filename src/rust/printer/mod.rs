//! Printer: renders an [`Ast`] into any [`core::fmt::Write`] sink.
//!
//! The output is byte-compatible with `rustc-demangle`, which — not RFC 2603 —
//! defines the demangled text: `{:#}` omits the crate-root hash, the legacy
//! trailing hash and integer const type suffixes, and nothing else.
//!
//! The printer has no depth, visit or output limit: `Display` fails only when
//! the sink fails. Shared nodes are re-visited on every reference, so the parser
//! charges the expanded visits and the rendered-byte estimate while it builds
//! the graph and rejects a tree that exceeds the resolved expansion gates.

use crate::role::{Role, Sink};
use core::fmt;

use crate::parse::{Escape, write_escaped};

use super::Ast;
use super::arena::Children;
use super::node::{
    AdtConstKind, ConstValueKind, ImplKind, Kind, Namespace, NodeData, NodeRef, PatternKind,
};

/// How much of a name to print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Everything, as `{}`.
    Full,
    /// Without the hash of a crate or legacy path.
    NoHash,
    /// Without hashes and the types of constants, as `{:#}`.
    Compact,
}

/// Render `ast` into `out`.
///
/// The only failure is a `fmt::Error` from the sink: every parser-built tree
/// prints completely.
pub(super) fn print<W: Sink + ?Sized>(
    ast: &Ast<'_>,
    out: &mut W,
    form: Form,
) -> Result<(), fmt::Error> {
    let mut printer = Printer::new(out, form);
    if printer.out.has_roles() {
        printer.name = super::names::own(ast.root());
    }
    printer.path(ast.root(), true)?;
    let _ = printer.out.set_role(Role::Suffix);
    let result = printer.write_text(ast.suffix().as_bytes(), Escape::Verbatim);
    let _ = printer.out.set_role(Role::Text);
    result
}

/// Render one type in the compact form, outside any `for<...>` binder.
pub(super) fn print_type<W: Sink + ?Sized>(node: NodeRef<'_>, out: &mut W) -> fmt::Result {
    Printer::new(out, Form::Compact).ty(node)
}

/// Render `ast` and return the printer's visit, depth and byte counts.
///
/// Test-only: the corpus differential test compares the counts with the
/// parse-time envelope to prove the envelope is an upper bound.
#[cfg(test)]
pub(super) fn stats<W: Sink + ?Sized>(
    ast: &Ast<'_>,
    out: &mut W,
) -> Result<(usize, u32, usize), fmt::Error> {
    let mut counted = crate::parse::LimitedWriter::new(out, usize::MAX);
    let counts = {
        let mut printer = Printer::new(&mut counted, Form::Full);
        printer.path(ast.root(), true)?;
        printer.write_text(ast.suffix().as_bytes(), Escape::Verbatim)?;
        printer.counts
    };
    Ok((counts.visits, counts.max_depth, counted.written()))
}

/// Printer counters, kept only for the test-only [`stats`] helper.
#[cfg(test)]
#[derive(Debug, Default, Clone, Copy)]
struct Counts {
    visits: usize,
    depth: u32,
    max_depth: u32,
}

#[cfg(test)]
impl Counts {
    /// No visits and no depth yet.
    const ZERO: Self = Self {
        visits: 0,
        depth: 0,
        max_depth: 0,
    };
}

/// A decimal or lowercase-hex rendering of a `u64`, without allocation.
struct NumBuf {
    buf: [u8; 20],
    start: usize,
}

impl NumBuf {
    /// Render `value` in base 10.
    fn decimal(mut value: u64) -> Self {
        let mut buf = [0_u8; 20];
        let mut index = buf.len();
        loop {
            index -= 1;
            // `value % 10` is always a valid ASCII digit.
            buf[index] = b'0' + u8::try_from(value % 10).unwrap_or(0);
            value /= 10;
            if value == 0 {
                break;
            }
        }
        Self { buf, start: index }
    }

    /// Render `value` in lowercase hexadecimal.
    fn hex(mut value: u64) -> Self {
        let mut buf = [0_u8; 20];
        let mut index = buf.len();
        loop {
            index -= 1;
            let nibble = u8::try_from(value & 0xf).unwrap_or(0);
            buf[index] = if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            };
            value >>= 4;
            if value == 0 {
                break;
            }
        }
        Self { buf, start: index }
    }

    /// The rendered digits.
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[self.start..]).unwrap_or("")
    }
}

/// One pass over an [`Ast`], writing text into the sink.
struct Printer<'a, 'w, W: Sink + ?Sized> {
    out: &'w mut W,
    /// The part of the path that names the symbol, when the sink wants to know.
    name: Option<NodeRef<'a>>,
    form: Form,
    /// Late-bound lifetimes introduced by the `for<...>` binders around the
    /// node being printed; lifetime indices resolve against it.
    bound_lifetime_depth: u32,
    /// Test-only visit/depth counters; the printer enforces neither.
    #[cfg(test)]
    counts: Counts,
}

impl<'a, 'w, W: Sink + ?Sized> Printer<'a, 'w, W> {
    /// A printer writing `form` into `out`.
    const fn new(out: &'w mut W, form: Form) -> Self {
        Self {
            out,
            name: None,
            form,
            bound_lifetime_depth: 0,
            #[cfg(test)]
            counts: Counts::ZERO,
        }
    }

    /// Write `text`.
    fn write(&mut self, text: &str) -> fmt::Result {
        self.out.write_str(text)
    }

    /// Write a number.
    fn write_num(&mut self, number: &NumBuf) -> fmt::Result {
        self.write(number.as_str())
    }

    /// Write node text bytes.
    ///
    /// The bytes are rendered by the shared escaper: identifier text escapes
    /// `\` and non-UTF-8 bytes as `\xNN`, compiler payloads escape only
    /// non-UTF-8 bytes.
    fn write_text(&mut self, bytes: &[u8], policy: Escape) -> fmt::Result {
        write_escaped(self.out, bytes, policy)
    }

    /// Write `text` with `role`.
    fn write_role(&mut self, role: Role, text: &str) -> fmt::Result {
        self.out.write_role(role, text)
    }

    /// Write the bytes of a name.
    fn write_name(&mut self, role: Role, bytes: &[u8]) -> fmt::Result {
        self.out
            .with_role(role, |out| write_escaped(out, bytes, Escape::Identifier))
    }

    /// The role of the name of `node`, which is the symbol's or a scope.
    fn name_role(&self, node: NodeRef<'a>) -> Role {
        if self.name == Some(node) {
            Role::Name
        } else {
            Role::Scope
        }
    }

    /// Enter a nesting level.
    #[cfg(test)]
    fn enter(&mut self) {
        self.counts.visits = self.counts.visits.saturating_add(1);
        self.counts.depth = self.counts.depth.saturating_add(1);
        self.counts.max_depth = self.counts.max_depth.max(self.counts.depth);
    }

    /// Enter a nesting level; the printer keeps no counters in release builds.
    #[cfg(not(test))]
    #[expect(
        clippy::unused_self,
        reason = "mirrors the counting `enter` of test builds, which needs `self`"
    )]
    const fn enter(&self) {}

    /// Leave a nesting level.
    #[cfg(test)]
    const fn exit(&mut self) {
        self.counts.depth = self.counts.depth.saturating_sub(1);
    }

    /// Leave a nesting level; nothing to unwind without counters.
    #[cfg(not(test))]
    #[expect(
        clippy::unused_self,
        reason = "mirrors the counting `exit` of test builds, which needs `self`"
    )]
    const fn exit(&self) {}

    /// Print a `path`. `in_value` adds the extra `::` of an `I` path in value
    /// position, exactly as the reference does.
    fn path(&mut self, node: NodeRef<'a>, in_value: bool) -> fmt::Result {
        self.enter();
        let result = self.path_body(node, in_value);
        self.exit();
        result
    }

    /// The body of [`Printer::path`].
    fn path_body(&mut self, node: NodeRef<'a>, in_value: bool) -> fmt::Result {
        match node.kind() {
            Kind::CrateRoot => {
                if let Some(text) = node.text() {
                    self.write_name(self.name_role(node), text)?;
                }
                if self.form == Form::Full
                    && let Some(disambiguator) = node.disambiguator()
                    && disambiguator != 0
                {
                    self.write("[")?;
                    self.write_num(&NumBuf::hex(disambiguator))?;
                    self.write("]")?;
                }
                Ok(())
            }
            Kind::Nested => {
                let children = node.children();
                let (parent, ident) = children.first().zip(children.get(1)).ok_or(fmt::Error)?;
                self.path(parent, in_value)?;
                let namespace = node.namespace().ok_or(fmt::Error)?;
                let name = ident.text().filter(|text| !text.is_empty());
                if namespace == Namespace::Internal {
                    if let Some(name) = name {
                        self.write("::")?;
                        self.write_name(self.name_role(node), name)?;
                    }
                    return Ok(());
                }
                self.write("::")?;
                let before = self.out.set_role(self.name_role(node));
                self.write("{")?;
                match namespace {
                    Namespace::Closure => self.write("closure")?,
                    Namespace::Shim => self.write("shim")?,
                    Namespace::Other(tag) => {
                        let mut buf = [0_u8; 4];
                        self.write(tag.encode_utf8(&mut buf))?;
                    }
                    Namespace::Internal => return Err(fmt::Error),
                }
                if let Some(name) = name {
                    self.write(":")?;
                    self.write_text(name, Escape::Identifier)?;
                }
                self.write("#")?;
                let disambiguator = ident.disambiguator().unwrap_or(0);
                self.write_num(&NumBuf::decimal(disambiguator))?;
                self.write("}")?;
                let _ = self.out.set_role(before);
                Ok(())
            }
            Kind::Impl => self.impl_(node),
            Kind::GenericArgs => {
                let (base, args) = node.children().split_first().ok_or(fmt::Error)?;
                self.path(base, in_value)?;
                if in_value {
                    self.write("::")?;
                }
                self.write("<")?;
                self.sep_list(args, ", ", Self::generic_arg)?;
                self.write(">")
            }
            // Parsed for validation only; never printed.
            Kind::InstantiatingCrate => Ok(()),
            Kind::LegacyPath => {
                let children = node.children();
                let count = children.len();
                for (index, element) in children.iter().enumerate() {
                    if self.form != Form::Full
                        && index + 1 == count
                        && matches!(element.data(), NodeData::Hash(true))
                    {
                        break;
                    }
                    if index != 0 {
                        self.write("::")?;
                    }
                    let role = match element.data() {
                        NodeData::Hash(true) => Role::Text,
                        _ => self.name_role(element),
                    };
                    self.write_name(role, element.text().unwrap_or_default())?;
                }
                Ok(())
            }
            _ => Err(fmt::Error),
        }
    }

    /// Print an `M`/`X`/`Y` impl, dropping the impl's own path.
    fn impl_(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let children = node.children();
        let NodeData::Impl(kind) = node.data() else {
            return Err(fmt::Error);
        };
        let (ty, trait_path) = match kind {
            ImplKind::Inherent => (children.get(1), None),
            ImplKind::TraitImpl => (children.get(1), children.get(2)),
            ImplKind::TraitDef => (children.first(), children.get(1)),
        };
        let ty = ty.ok_or(fmt::Error)?;
        self.write("<")?;
        self.ty(ty)?;
        if kind != ImplKind::Inherent {
            let trait_path = trait_path.ok_or(fmt::Error)?;
            self.write(" as ")?;
            self.path(trait_path, false)?;
        }
        self.write(">")
    }

    /// Print a `generic-arg`.
    fn generic_arg(&mut self, node: NodeRef<'a>) -> fmt::Result {
        match node.kind() {
            Kind::Lifetime => self.lifetime(node),
            Kind::Const => self.const_(node, false),
            _ => self.ty(node),
        }
    }

    /// Print a `type`.
    fn ty(&mut self, node: NodeRef<'a>) -> fmt::Result {
        self.enter();
        let result = self.ty_body(node);
        self.exit();
        result
    }

    /// The body of [`Printer::ty`].
    fn ty_body(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let children = node.children();
        match node.kind() {
            Kind::BasicType => self.write_name(Role::Type, node.text().unwrap_or_default()),
            Kind::Ref => {
                self.write_role(Role::Qualifier, "&")?;
                let pointee = match children.split_first() {
                    Some((first, rest)) if first.kind() == Kind::Lifetime => {
                        // Index 0 is `'_`, which the reference omits entirely.
                        if first.lifetime_index().unwrap_or(0) != 0 {
                            self.lifetime(first)?;
                            self.write(" ")?;
                        }
                        rest
                    }
                    _ => children,
                };
                if matches!(node.data(), NodeData::Mutability(true)) {
                    self.write_role(Role::Qualifier, "mut ")?;
                }
                let pointee = pointee.first().ok_or(fmt::Error)?;
                self.ty(pointee)
            }
            Kind::RawPtr => {
                let pointee = children.first().ok_or(fmt::Error)?;
                self.write_role(Role::Qualifier, "*")?;
                if matches!(node.data(), NodeData::Mutability(true)) {
                    self.write_role(Role::Qualifier, "mut ")?;
                } else {
                    self.write_role(Role::Qualifier, "const ")?;
                }
                self.ty(pointee)
            }
            Kind::Array => {
                let (element, len) = children.first().zip(children.get(1)).ok_or(fmt::Error)?;
                self.write("[")?;
                self.ty(element)?;
                self.write("; ")?;
                self.const_(len, true)?;
                self.write("]")
            }
            Kind::Slice => {
                let element = children.first().ok_or(fmt::Error)?;
                self.write("[")?;
                self.ty(element)?;
                self.write("]")
            }
            Kind::Tuple => {
                self.write("(")?;
                self.sep_list(children, ", ", Self::ty)?;
                if children.len() == 1 {
                    self.write(",")?;
                }
                self.write(")")
            }
            Kind::Fn => self.fn_(node),
            Kind::Dyn => self.dyn_(node),
            Kind::PatternType => {
                let (ty, pattern) = children.first().zip(children.get(1)).ok_or(fmt::Error)?;
                self.ty(ty)?;
                self.write(" is ")?;
                self.pattern(pattern)
            }
            Kind::Splat => {
                let ty = children.first().ok_or(fmt::Error)?;
                self.write("#[rustc_splat] ")?;
                self.ty(ty)
            }
            // A path in type position is never in value position.
            Kind::CrateRoot | Kind::Nested | Kind::Impl | Kind::GenericArgs => {
                self.path(node, false)
            }
            _ => Err(fmt::Error),
        }
    }

    /// Print a `const`.
    ///
    /// `in_value` marks a const nested inside another const expression, where
    /// compound values print without the braces they need in generic argument
    /// position.
    fn const_(&mut self, node: NodeRef<'a>, in_value: bool) -> fmt::Result {
        self.enter();
        let result = self.const_body(node, in_value);
        self.exit();
        result
    }

    /// The body of [`Printer::const_`].
    fn const_body(&mut self, node: NodeRef<'a>, in_value: bool) -> fmt::Result {
        let children = node.children();
        let value = children.last().ok_or(fmt::Error)?;
        let NodeData::Const(kind) = value.data() else {
            return Err(fmt::Error);
        };
        let braced = !in_value
            && matches!(
                kind,
                ConstValueKind::Str
                    | ConstValueKind::Ref { .. }
                    | ConstValueKind::Array
                    | ConstValueKind::Tuple
                    | ConstValueKind::Adt(_)
            );
        if braced {
            self.write("{")?;
        }
        match kind {
            ConstValueKind::Placeholder => self.write("_")?,
            ConstValueKind::Integer { negative } => {
                let ty = children
                    .first()
                    .filter(|_| children.len() == 2)
                    .ok_or(fmt::Error)?;
                if negative {
                    self.write("-")?;
                }
                let nibbles = value.text().unwrap_or_default();
                let trimmed = match nibbles.iter().position(|&byte| byte != b'0') {
                    Some(index) => &nibbles[index..],
                    None => &[],
                };
                // Values above `u64` are printed verbatim in hex.
                if trimmed.len() > 16 {
                    self.write("0x")?;
                    self.write_text(nibbles, Escape::Identifier)?;
                } else {
                    let number = trimmed.iter().fold(0_u64, |acc, &byte| {
                        let digit = hex_digit(byte).unwrap_or(0);
                        (acc << 4) | u64::from(digit)
                    });
                    self.write_num(&NumBuf::decimal(number))?;
                }
                if self.form != Form::Compact {
                    self.write_text(ty.text().unwrap_or_default(), Escape::Identifier)?;
                }
            }
            ConstValueKind::Bool(flag) => self.write(if flag { "true" } else { "false" })?,
            ConstValueKind::Char => self.quoted('\'', value.text().unwrap_or_default())?,
            ConstValueKind::Str => {
                self.write_role(Role::Qualifier, "*")?;
                self.quoted('"', value.text().unwrap_or_default())?;
            }
            ConstValueKind::StrRef => self.quoted('"', value.text().unwrap_or_default())?,
            ConstValueKind::Ref { mutability } => {
                self.write_role(Role::Qualifier, "&")?;
                if mutability {
                    self.write_role(Role::Qualifier, "mut ")?;
                }
                let inner = value.children().first().ok_or(fmt::Error)?;
                self.const_(inner, true)?;
            }
            ConstValueKind::Array => {
                self.write("[")?;
                self.sep_list(value.children(), ", ", |this, node| this.const_(node, true))?;
                self.write("]")?;
            }
            ConstValueKind::Tuple => {
                self.write("(")?;
                self.sep_list(value.children(), ", ", |this, node| this.const_(node, true))?;
                if value.children().len() == 1 {
                    self.write(",")?;
                }
                self.write(")")?;
            }
            ConstValueKind::Adt(kind) => self.adt(value, kind)?,
        }
        if braced {
            self.write("}")?;
        }
        Ok(())
    }

    /// Print a `V` ADT const: its path, then the fields of a tuple or struct.
    fn adt(&mut self, value: NodeRef<'a>, kind: AdtConstKind) -> fmt::Result {
        let Some((path, fields)) = value.children().split_first() else {
            return Err(fmt::Error);
        };
        // The ADT's path is a value, so an `I` path prints `::<...>`.
        self.path(path, true)?;
        match kind {
            AdtConstKind::Unit => Ok(()),
            AdtConstKind::Tuple => {
                self.write("(")?;
                self.sep_list(fields, ", ", |this, node| this.const_(node, true))?;
                self.write(")")
            }
            AdtConstKind::Struct => {
                self.write(" { ")?;
                self.sep_list(fields, ", ", Self::adt_field)?;
                self.write(" }")
            }
        }
    }

    /// Print one struct field of an ADT const, `name: value`.
    fn adt_field(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let children = node.children();
        let (name, value) = children.first().zip(children.get(1)).ok_or(fmt::Error)?;
        self.write_text(name.text().unwrap_or_default(), Escape::Identifier)?;
        self.write(": ")?;
        self.const_(value, true)
    }

    /// Print `bytes` inside `quote`, escaped like the reference does.
    ///
    /// Valid UTF-8 is escaped character by character exactly as the reference
    /// does; bytes that are not UTF-8 are written as `\xNN`.
    fn quoted(&mut self, quote: char, bytes: &[u8]) -> fmt::Result {
        let mut buf = [0_u8; 4];
        self.write(quote.encode_utf8(&mut buf))?;
        for chunk in bytes.utf8_chunks() {
            for c in chunk.valid().chars() {
                // A quote is not escaped inside the other kind of quote.
                if matches!((quote, c), ('\'', '"') | ('"', '\'')) {
                    self.write(c.encode_utf8(&mut buf))?;
                    continue;
                }
                for escaped in c.escape_debug() {
                    self.write(escaped.encode_utf8(&mut buf))?;
                }
            }
            self.write_text(chunk.invalid(), Escape::Verbatim)?;
        }
        self.write(quote.encode_utf8(&mut buf))
    }

    /// Print a `fn` pointer, eliding the ` -> ()` of a unit return type.
    fn fn_(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let NodeData::Function {
            binder,
            is_unsafe,
            abi,
            ret_elided,
        } = node.data()
        else {
            return Err(fmt::Error);
        };
        let Some((ret, params)) = node.children().split_last() else {
            return Err(fmt::Error);
        };
        self.with_binder(binder, |this| {
            if is_unsafe {
                this.write_role(Role::Qualifier, "unsafe ")?;
            }
            if let Some(abi) = abi {
                this.write("extern \"")?;
                // The encoding replaced `-` with `_`, so re-join the parts.
                let mut parts = abi.split(|&byte| byte == b'_');
                this.write_text(parts.next().unwrap_or_default(), Escape::Identifier)?;
                for part in parts {
                    this.write("-")?;
                    this.write_text(part, Escape::Identifier)?;
                }
                this.write("\" ")?;
            }
            this.write("fn(")?;
            this.sep_list(params, ", ", Self::ty)?;
            this.write(")")?;
            if !ret_elided {
                this.write(" -> ")?;
                this.ty(ret)?;
            }
            Ok(())
        })
    }

    /// Print a `dyn` trait object, `dyn <trait> + ... + 'lt`.
    fn dyn_(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let NodeData::Binder(binder) = node.data() else {
            return Err(fmt::Error);
        };
        let Some((trailing, traits)) = node.children().split_last() else {
            return Err(fmt::Error);
        };
        self.write_role(Role::Qualifier, "dyn ")?;
        self.with_binder(binder, |this| this.sep_list(traits, " + ", Self::dyn_trait))?;
        // The trailing lifetime is outside the binder, and `'_` is omitted.
        if trailing.lifetime_index().unwrap_or(0) != 0 {
            self.write(" + ")?;
            self.lifetime(trailing)?;
        }
        Ok(())
    }

    /// Print one trait of a `dyn` trait object, with its associated bindings
    /// inside the trait's `<...>`.
    fn dyn_trait(&mut self, node: NodeRef<'a>) -> fmt::Result {
        self.enter();
        let result = self.dyn_trait_body(node);
        self.exit();
        result
    }

    /// The body of [`Printer::dyn_trait`].
    fn dyn_trait_body(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let Some((path, bindings)) = node.children().split_first() else {
            return Err(fmt::Error);
        };
        // An `I` path keeps its argument list open for the bindings.
        let mut open = path.kind() == Kind::GenericArgs;
        if open {
            let Some((base, args)) = path.children().split_first() else {
                return Err(fmt::Error);
            };
            self.path(base, false)?;
            self.write("<")?;
            self.sep_list(args, ", ", Self::generic_arg)?;
        } else {
            self.path(path, false)?;
        }
        for binding in bindings {
            if open {
                self.write(", ")?;
            } else {
                self.write("<")?;
                open = true;
            }
            self.binding(binding)?;
        }
        if open {
            self.write(">")?;
        }
        Ok(())
    }

    /// Print one `dyn` associated binding, `name = value`.
    fn binding(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let children = node.children();
        let (name, value) = children.first().zip(children.get(1)).ok_or(fmt::Error)?;
        self.write_name(Role::Scope, name.text().unwrap_or_default())?;
        self.write(" = ")?;
        if value.kind() == Kind::Const {
            self.const_(value, false)
        } else {
            self.ty(value)
        }
    }

    /// Print a `pattern`.
    fn pattern(&mut self, node: NodeRef<'a>) -> fmt::Result {
        self.enter();
        let result = self.pattern_body(node);
        self.exit();
        result
    }

    /// The body of [`Printer::pattern`].
    fn pattern_body(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let NodeData::Pattern(kind) = node.data() else {
            return Err(fmt::Error);
        };
        match kind {
            PatternKind::Range => {
                let children = node.children();
                let (low, high) = children.first().zip(children.get(1)).ok_or(fmt::Error)?;
                self.const_(low, false)?;
                self.write("..=")?;
                self.const_(high, false)
            }
            PatternKind::Or => self.sep_list(node.children(), " | ", Self::pattern),
            PatternKind::NeverNull => self.write("!null"),
        }
    }

    /// Print a `lifetime`, resolving its index against the binder depth.
    fn lifetime(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let index = node.lifetime_index().ok_or(fmt::Error)?;
        self.print_lifetime_from_index(index)
    }

    /// Print the lifetime an index refers to: `'_` for zero, then `'a`..`'z`
    /// and `'_123` counting back through the enclosing binders.
    fn print_lifetime_from_index(&mut self, index: u64) -> fmt::Result {
        self.write("'")?;
        if index == 0 {
            return self.write("_");
        }
        let depth = u64::from(self.bound_lifetime_depth)
            .checked_sub(index)
            .ok_or(fmt::Error)?;
        if depth < 26 {
            let letter = char::from(b'a' + u8::try_from(depth).unwrap_or(0));
            let mut buf = [0_u8; 4];
            self.write(letter.encode_utf8(&mut buf))
        } else {
            self.write("_")?;
            self.write_num(&NumBuf::decimal(depth))
        }
    }

    /// Print an optional `for<'a, 'b> ` binder, then `body` with the bound
    /// lifetimes in scope.
    fn with_binder(
        &mut self,
        bound: u64,
        body: impl FnOnce(&mut Self) -> fmt::Result,
    ) -> fmt::Result {
        let outer = self.bound_lifetime_depth;
        if bound > 0 {
            self.write("for<")?;
            for index in 0..bound {
                if index > 0 {
                    self.write(", ")?;
                }
                self.bound_lifetime_depth = self.bound_lifetime_depth.saturating_add(1);
                self.print_lifetime_from_index(1)?;
            }
            self.write("> ")?;
        }
        let result = body(self);
        self.bound_lifetime_depth = outer;
        result
    }

    /// Print `nodes` separated by `sep`.
    fn sep_list(
        &mut self,
        nodes: Children<'a>,
        sep: &str,
        mut print: impl FnMut(&mut Self, NodeRef<'a>) -> fmt::Result,
    ) -> fmt::Result {
        for (index, node) in nodes.iter().enumerate() {
            if index > 0 {
                self.write(sep)?;
            }
            print(self, node)?;
        }
        Ok(())
    }
}

/// The value of one lowercase hex nibble.
const fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
