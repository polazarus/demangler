//! Canonical printer for D symbols.
//!
//! The spelling follows `c++filt -s dlang`: primitive and aggregate types,
//! function and delegate signatures, template arguments and compiler
//! specials. It writes straight into the formatter and allocates nothing.

use crate::role::{Role, Sink};
use core::fmt;

use super::node::{
    Attribute, CharWidth, Children, Convention, IntegerSuffix, Kind, Modifier, NodeData, NodeRef,
    ParameterKind, ParameterPrefix, Primitive, StringWidth, Variadic,
};
use crate::parse::{Escape, write_escaped};

/// Write a parsed symbol.
pub fn print<W: Sink + ?Sized>(root: NodeRef<'_>, out: &mut W) -> fmt::Result {
    match root.kind() {
        Kind::Main => out.write_role(Role::Name, "D main"),
        Kind::Internal => print_symbol(required(root.child(0))?, out, true),
        Kind::DotSuffix => {
            // The parser never puts one in another.
            let symbol = required(root.child(0))?;
            let symbol = if symbol.kind() == Kind::Internal {
                required(symbol.child(0))?
            } else {
                symbol
            };
            print_symbol(symbol, out, true)?;
            out.with_role(Role::Suffix, |out| {
                out.write_str(" (")?;
                print_text(required(root.child(1))?, out)?;
                out.write_char(')')
            })
        }
        _ => print_symbol(root, out, true),
    }
}

/// A child the parser always builds.
fn required(child: Option<NodeRef<'_>>) -> Result<NodeRef<'_>, fmt::Error> {
    child.ok_or(fmt::Error)
}

/// Write a qualified name. `is_own` is true for the one of the symbol itself, which
/// prints the modifiers of its functions.
fn print_symbol<W: Sink + ?Sized>(symbol: NodeRef<'_>, out: &mut W, is_own: bool) -> fmt::Result {
    let mut components = symbol.children().iter();
    if let Some(prefix) = components
        .clone()
        .next_back()
        .and_then(|last| prepend_prefix(last.kind()))
    {
        let _ = components.next_back();
        if components.len() == 0 {
            // `c++filt` removes the trailing separator; with no parent that
            // separator is the space in `... for `.
            return out.write_str(prefix.trim_end());
        }
        out.write_str(prefix)?;
    }
    let last = components.clone().next_back();
    print_separated(components, ".", out, |component, out| {
        let role = if is_own && last == Some(component) {
            Role::Name
        } else {
            Role::Scope
        };
        print_component(component, role, out, is_own)
    })
}

/// The prefix a compiler special prepends to the whole qualified name.
const fn prepend_prefix(name: Kind) -> Option<&'static str> {
    match name {
        Kind::Initializer => Some("initializer for "),
        Kind::Vtable => Some("vtable for "),
        Kind::ClassInfo => Some("ClassInfo for "),
        Kind::Interface => Some("Interface for "),
        Kind::ModuleInfo => Some("ModuleInfo for "),
        _ => None,
    }
}

/// Write `nodes` with `separator` between them.
fn print_separated<'t, W: Sink + ?Sized>(
    nodes: impl Iterator<Item = NodeRef<'t>>,
    separator: &str,
    out: &mut W,
    print: impl Fn(NodeRef<'t>, &mut W) -> fmt::Result,
) -> fmt::Result {
    for (index, node) in nodes.enumerate() {
        if index > 0 {
            out.write_str(separator)?;
        }
        print(node, out)?;
    }
    Ok(())
}

fn print_component<W: Sink + ?Sized>(
    component: NodeRef<'_>,
    role: Role,
    out: &mut W,
    is_own: bool,
) -> fmt::Result {
    if component.kind() != Kind::Function {
        return print_name(component, role, out);
    }
    print_name(required(component.child(0))?, role, out)?;
    if role == Role::Name && out.omits_signature() {
        return Ok(());
    }
    print_signature(component, out)?;
    if is_own {
        print_modifiers(component.children(), out)?;
    }
    Ok(())
}

fn print_name<W: Sink + ?Sized>(name: NodeRef<'_>, role: Role, out: &mut W) -> fmt::Result {
    match name.kind() {
        Kind::Identifier => out.with_role(role, |out| print_text(name, out)),
        Kind::Constructor => out.write_role(role, "this"),
        Kind::Destructor => out.write_role(role, "~this"),
        Kind::Postblit => out.write_role(role, "this(this)"),
        Kind::Template => {
            let mut parts = name.children().iter();
            print_name(required(parts.next())?, role, out)?;
            out.write_str("!(")?;
            print_separated(parts, ", ", out, print_template_arg)?;
            out.write_char(')')
        }
        // The other specials are handled at symbol level; a nested occurrence
        // has no canonical spelling.
        _ => Ok(()),
    }
}

/// Write a node's text.
fn print_text<W: fmt::Write + ?Sized>(node: NodeRef<'_>, out: &mut W) -> fmt::Result {
    write_escaped(out, node.text().unwrap_or_default(), Escape::Identifier)
}

fn print_template_arg<W: Sink + ?Sized>(arg: NodeRef<'_>, out: &mut W) -> fmt::Result {
    match arg.kind() {
        Kind::TemplateValue => {
            let value = required(arg.child(0))?;
            // Only a direct struct literal spells its type.
            if value.kind() == Kind::Struct {
                print_type(required(arg.child(1))?, out)?;
            }
            print_value(value, out)
        }
        Kind::QualifiedName => print_symbol(arg, out, false),
        Kind::ExternalName => print_text(arg, out),
        _ => print_type(arg, out),
    }
}

fn print_type<W: Sink + ?Sized>(ty: NodeRef<'_>, out: &mut W) -> fmt::Result {
    let inner = || required(ty.child(0));
    match ty.kind() {
        Kind::Primitive => {
            let NodeData::Primitive(primitive) = ty.data() else {
                return Err(fmt::Error);
            };
            out.write_role(Role::Type, primitive_name(primitive))
        }
        Kind::Shared => print_wrapped("shared", inner()?, out),
        Kind::Const => print_wrapped("const", inner()?, out),
        Kind::Immutable => print_wrapped("immutable", inner()?, out),
        Kind::Inout => print_wrapped("inout", inner()?, out),
        Kind::Vector => print_wrapped("__vector", inner()?, out),
        Kind::TypeofNull => out.write_role(Role::Type, "typeof(null)"),
        Kind::TypeofStarNull => out.write_role(Role::Type, "typeof(*null)"),
        Kind::DynamicArray => {
            print_type(inner()?, out)?;
            out.write_str("[]")
        }
        Kind::StaticArray => {
            print_type(inner()?, out)?;
            out.write_char('[')?;
            print_text(ty, out)?;
            out.write_char(']')
        }
        Kind::AssocArray => {
            print_type(required(ty.child(1))?, out)?;
            out.write_char('[')?;
            print_type(inner()?, out)?;
            out.write_char(']')
        }
        Kind::Pointer => {
            print_type(inner()?, out)?;
            out.write_role(Role::Qualifier, "*")
        }
        Kind::FunctionType => {
            print_function_type(ty, out)?;
            out.write_role(Role::Qualifier, "function")
        }
        Kind::Delegate => {
            print_function_type(ty, out)?;
            out.write_role(Role::Qualifier, "delegate")?;
            print_modifiers(ty.children(), out)
        }
        Kind::NamedType => print_symbol(ty, out, false),
        Kind::Tuple => {
            out.write_str("Tuple!(")?;
            print_separated(ty.children().iter(), ", ", out, print_type)?;
            out.write_char(')')
        }
        _ => Err(fmt::Error),
    }
}

fn print_wrapped<W: Sink + ?Sized>(name: &str, inner: NodeRef<'_>, out: &mut W) -> fmt::Result {
    out.write_role(Role::Qualifier, name)?;
    out.write_char('(')?;
    print_type(inner, out)?;
    out.write_char(')')
}

fn print_function_type<W: Sink + ?Sized>(function: NodeRef<'_>, out: &mut W) -> fmt::Result {
    if let NodeData::Function { convention, .. } = function.data()
        && let Some(prefix) = convention_prefix(convention)
    {
        out.write_role(Role::Qualifier, prefix)?;
    }
    print_type(required(function.child(0))?, out)?;
    print_signature(function, out)?;
    out.write_char(' ')?;
    for child in function.children() {
        if let NodeData::Attribute(attribute) = child.data() {
            out.write_role(Role::Qualifier, attribute_name(attribute))?;
            out.write_char(' ')?;
        }
    }
    Ok(())
}

const fn convention_prefix(convention: Convention) -> Option<&'static str> {
    match convention {
        Convention::D => None,
        Convention::C => Some("extern(C) "),
        Convention::Windows => Some("extern(Windows) "),
        Convention::Pascal => Some("extern(Pascal) "),
        Convention::Cpp => Some("extern(C++) "),
        Convention::ObjectiveC => Some("extern(Objective-C) "),
    }
}

/// Write the parameters of a function name or type.
fn print_signature<W: Sink + ?Sized>(function: NodeRef<'_>, out: &mut W) -> fmt::Result {
    let NodeData::Function { variadic, .. } = function.data() else {
        return Err(fmt::Error);
    };
    out.write_char('(')?;
    let params = function
        .children()
        .iter()
        .filter(|child| child.kind() == Kind::Parameter);
    let has_params = params.clone().next().is_some();
    print_separated(params, ", ", out, print_parameter)?;
    print_variadic(variadic, has_params, out)?;
    out.write_char(')')
}

fn print_parameter<W: Sink + ?Sized>(param: NodeRef<'_>, out: &mut W) -> fmt::Result {
    let NodeData::Parameter { prefix, kind } = param.data() else {
        return Err(fmt::Error);
    };
    let prefix = match prefix {
        ParameterPrefix::Plain => "",
        ParameterPrefix::Scope => "scope ",
        ParameterPrefix::Return => "return ",
        ParameterPrefix::ScopeReturn => "scope return ",
        ParameterPrefix::ReturnScope => "return scope ",
    };
    out.write_role(Role::Qualifier, prefix)?;
    let kind = match kind {
        ParameterKind::Plain => "",
        ParameterKind::In => "in ",
        ParameterKind::InRef => "in ref ",
        ParameterKind::Out => "out ",
        ParameterKind::Ref => "ref ",
        ParameterKind::Lazy => "lazy ",
    };
    out.write_role(Role::Qualifier, kind)?;
    print_type(required(param.child(0))?, out)
}

fn print_variadic<W: Sink + ?Sized>(
    variadic: Variadic,
    has_params: bool,
    out: &mut W,
) -> fmt::Result {
    match variadic {
        Variadic::None => Ok(()),
        Variadic::Typesafe => out.write_str("..."),
        Variadic::DStyle => {
            if has_params {
                out.write_str(", ")?;
            }
            out.write_str("...")
        }
    }
}

/// Write the modifiers among `children`.
fn print_modifiers<W: Sink + ?Sized>(children: Children<'_>, out: &mut W) -> fmt::Result {
    for child in children {
        if let NodeData::Modifier(modifier) = child.data() {
            let text = match modifier {
                Modifier::Const => " const",
                Modifier::Immutable => " immutable",
                Modifier::Shared => " shared",
                Modifier::Inout => " inout",
            };
            out.write_role(Role::Qualifier, text)?;
        }
    }
    Ok(())
}

fn print_value<W: Sink + ?Sized>(value: NodeRef<'_>, out: &mut W) -> fmt::Result {
    let children = value.children();
    match value.kind() {
        Kind::Null => out.write_str("null"),
        Kind::Integer | Kind::Character | Kind::Boolean => print_integer(value, out),
        Kind::Real => print_real(value.text().unwrap_or_default(), out),
        Kind::Complex => {
            print_value(required(children.first())?, out)?;
            out.write_char('+')?;
            print_value(required(children.last())?, out)?;
            out.write_char('i')
        }
        Kind::StringValue => {
            let NodeData::StringWidth(width) = value.data() else {
                return Err(fmt::Error);
            };
            print_string(width, value.text().unwrap_or_default(), out)
        }
        Kind::Array => {
            out.write_char('[')?;
            print_separated(children.iter(), ", ", out, print_value)?;
            out.write_char(']')
        }
        Kind::AssocArrayValue => {
            out.write_char('[')?;
            for (index, child) in children.iter().enumerate() {
                if index % 2 == 1 {
                    out.write_char(':')?;
                } else if index > 0 {
                    out.write_str(", ")?;
                }
                print_value(child, out)?;
            }
            out.write_char(']')
        }
        Kind::Struct => {
            out.write_char('(')?;
            print_separated(children.iter(), ", ", out, print_value)?;
            out.write_char(')')
        }
        Kind::FunctionValue => print_symbol(value, out, true),
        _ => Err(fmt::Error),
    }
}

fn print_integer<W: Sink + ?Sized>(integer: NodeRef<'_>, out: &mut W) -> fmt::Result {
    let data = integer.data();
    if let NodeData::Integer { negative: true, .. }
    | NodeData::Character { negative: true, .. }
    | NodeData::Boolean { negative: true, .. } = data
    {
        out.write_char('-')?;
    }
    match data {
        NodeData::Character { width, value, .. } => {
            out.write_char('\'')?;
            if width == CharWidth::Utf8 && (0x20..0x7f).contains(&value) {
                let byte = u8::try_from(value).unwrap_or(b'?');
                out.write_char(char::from(byte))?;
            } else {
                let (prefix, digits) = match width {
                    CharWidth::Utf8 => ("\\x", 2),
                    CharWidth::Utf16 => ("\\u", 4),
                    CharWidth::Utf32 => ("\\U", 8),
                };
                out.write_str(prefix)?;
                write_hex_padded(value, digits, out)?;
            }
            out.write_char('\'')
        }
        NodeData::Boolean { value, .. } => out.write_str(if value { "true" } else { "false" }),
        NodeData::Integer { suffix, .. } => {
            print_text(integer, out)?;
            out.write_str(match suffix {
                IntegerSuffix::None => "",
                IntegerSuffix::U => "u",
                IntegerSuffix::L => "L",
                IntegerSuffix::UL => "uL",
            })
        }
        _ => Err(fmt::Error),
    }
}

fn write_hex_padded<W: Sink + ?Sized>(value: u32, width: usize, out: &mut W) -> fmt::Result {
    let mut buffer = [0_u8; 8];
    let mut index = buffer.len();
    let mut remaining = value;
    loop {
        let digit = u8::try_from(remaining % 16).unwrap_or(0);
        index -= 1;
        buffer[index] = if digit < 10 {
            b'0' + digit
        } else {
            b'a' + (digit - 10)
        };
        remaining /= 16;
        if remaining == 0 {
            break;
        }
    }
    while buffer.len() - index < width {
        index -= 1;
        buffer[index] = b'0';
    }
    let text = core::str::from_utf8(&buffer[index..]).map_err(|_| fmt::Error)?;
    out.write_str(text)
}

/// Write a floating-point number from its mangled spelling.
fn print_real<W: Sink + ?Sized>(text: &[u8], out: &mut W) -> fmt::Result {
    match text {
        b"NAN" => return out.write_str("NaN"),
        b"INF" => return out.write_str("Inf"),
        b"NINF" => return out.write_str("-Inf"),
        _ => {}
    }
    let digits = print_sign(text, out)?;
    let mut parts = digits.splitn(2, |&byte| byte == b'P');
    let (first, rest) = parts
        .next()
        .unwrap_or_default()
        .split_at_checked(1)
        .unwrap_or_default();
    out.write_str("0x")?;
    write_escaped(out, first, Escape::Identifier)?;
    out.write_char('.')?;
    write_escaped(out, rest, Escape::Identifier)?;
    out.write_char('p')?;
    let exponent = print_sign(parts.next().unwrap_or_default(), out)?;
    write_escaped(out, exponent, Escape::Identifier)
}

/// Write the sign `N` stands for, and return what follows it.
fn print_sign<'t, W: Sink + ?Sized>(text: &'t [u8], out: &mut W) -> Result<&'t [u8], fmt::Error> {
    let Some(rest) = text.strip_prefix(b"N") else {
        return Ok(text);
    };
    out.write_char('-')?;
    Ok(rest)
}

fn print_string<W: Sink + ?Sized>(width: StringWidth, hex: &[u8], out: &mut W) -> fmt::Result {
    out.write_char('"')?;
    for pair in hex.chunks(2) {
        let value = hex_pair(pair);
        match value {
            0x09 => out.write_str("\\t")?,
            0x0a => out.write_str("\\n")?,
            0x0d => out.write_str("\\r")?,
            0x0c => out.write_str("\\f")?,
            0x0b => out.write_str("\\v")?,
            0x20..=0x7e => out.write_char(char::from(value))?,
            _ => {
                out.write_str("\\x")?;
                write_escaped(out, pair, Escape::Verbatim)?;
            }
        }
    }
    out.write_char('"')?;
    match width {
        StringWidth::Utf8 => Ok(()),
        StringWidth::Utf16 => out.write_char('w'),
        StringWidth::Utf32 => out.write_char('d'),
    }
}

fn hex_pair(pair: &[u8]) -> u8 {
    let mut value = 0_u8;
    for &byte in pair {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => 0,
        };
        value = (value << 4) | digit;
    }
    value
}

const fn primitive_name(primitive: Primitive) -> &'static str {
    match primitive {
        Primitive::Void => "void",
        Primitive::Byte => "byte",
        Primitive::Ubyte => "ubyte",
        Primitive::Short => "short",
        Primitive::Ushort => "ushort",
        Primitive::Int => "int",
        Primitive::Uint => "uint",
        Primitive::Long => "long",
        Primitive::Ulong => "ulong",
        Primitive::Cent => "cent",
        Primitive::Ucent => "ucent",
        Primitive::Float => "float",
        Primitive::Double => "double",
        Primitive::Real => "real",
        Primitive::Ifloat => "ifloat",
        Primitive::Idouble => "idouble",
        Primitive::Ireal => "ireal",
        Primitive::Cfloat => "cfloat",
        Primitive::Cdouble => "cdouble",
        Primitive::Creal => "creal",
        Primitive::Bool => "bool",
        Primitive::Char => "char",
        Primitive::Wchar => "wchar",
        Primitive::Dchar => "dchar",
    }
}

const fn attribute_name(attribute: Attribute) -> &'static str {
    match attribute {
        Attribute::Pure => "pure",
        Attribute::Nothrow => "nothrow",
        Attribute::Ref => "ref",
        Attribute::Property => "@property",
        Attribute::Trusted => "@trusted",
        Attribute::Safe => "@safe",
        Attribute::Nogc => "@nogc",
        Attribute::Return => "return",
        Attribute::Scope => "scope",
        Attribute::Live => "@live",
    }
}
