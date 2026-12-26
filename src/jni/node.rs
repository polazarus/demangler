//! Java JNI native-method name model and budgets.
//!
//! A JNI symbol name is `Java_` followed by the mangled binary name of the
//! class, `_`, the mangled method name and, for an overloaded method, `__` and
//! the mangled method descriptor. The mangling escapes every character that is
//! not an ASCII alphanumeric (`_1` for `_`, `_2` for `;`, `_3` for `[` and
//! `_0xxxx` for a UTF-16 code unit) and writes `/` and `.` as a bare `_`.
//!
//! The model therefore stores the class, the method name and, for the long form,
//! the type of each argument. They are parts of the symbol, which the parser has
//! checked: it and the printer decode them with the same function, [`token`], so
//! printing is total.

use crate::budget::{EffectiveBudget, clamp};
use crate::flat::{Long, flat_nodes};
use crate::parse::Limits;

/// Maximum accepted input length.
///
/// A JNI name is at most a few hundred bytes; the cap bounds every parser and
/// printer allocation. This is the default a [`crate::Budget`] starts from; a
/// [`crate::Demangler`] may raise it up to `HARD_INPUT_LEN`.
pub const MAX_INPUT_LEN: usize = 64 * 1024;

/// Maximum number of `[` array dimensions in one descriptor type.
///
/// This is the default a [`crate::Budget`] starts from; a [`crate::Demangler`]
/// may raise it up to `HARD_DEPTH`, the widest array a node can store.
pub const MAX_DEPTH: usize = 32;

/// Maximum number of parser work units (bytes scanned).
///
/// A well-formed name is scanned a small constant number of times per byte; the
/// budget rejects inputs that force repeated rescans. This is the default a
/// [`crate::Budget`] starts from; a [`crate::Demangler`] may raise it up to
/// `HARD_WORK`.
pub const MAX_WORK: usize = 8 * MAX_INPUT_LEN;

/// Hard input ceiling.
///
/// The list of arguments and the printed form grow with it, so a raise stays bounded whatever the caller asks for.
pub const HARD_INPUT_LEN: usize = 16 * 1024 * 1024;

/// Hard depth ceiling.
///
/// [`NodeData`] stores the array-dimension count in a `u16`, so the
/// generic 1024 parser ceiling fits comfortably; deeper input remains bounded
/// by the cursor and the AST representation.
pub const HARD_DEPTH: usize = 1024;

/// Hard work ceiling.
pub const HARD_WORK: usize = 64 * 1024 * 1024;

/// The input, depth and work limits one parse enforces.
///
/// Resolved from a [`crate::Budget`]: an absent dimension keeps its compiled-in
/// default and every value is clamped to this module's hard ceiling. One name
/// holds one argument list bounded by the input length, so there is no node
/// dimension to resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseLimits {
    /// Maximum accepted input length in bytes.
    pub(crate) input: usize,
    /// Maximum array-dimension depth.
    pub(crate) depth: usize,
    /// Maximum parser work units.
    pub(crate) work: usize,
}

impl ParseLimits {
    /// Resolve one scheme's budget for a parse of a JNI native-method name.
    pub(crate) fn from_effective(budget: EffectiveBudget) -> Self {
        Self {
            input: clamp(budget.input_bytes, MAX_INPUT_LEN, HARD_INPUT_LEN),
            depth: clamp(budget.parse_depth, MAX_DEPTH, HARD_DEPTH),
            work: clamp(budget.work, MAX_WORK, HARD_WORK),
        }
    }

    /// Limits handed to the shared byte cursor.
    ///
    /// The input and work values are clamped to the hard ceilings, so both fit
    /// the cursor's `u32` fields, and the depth fits its `u16` field.
    pub(crate) fn cursor(&self) -> Limits {
        Limits::saturating(self.input, self.depth, self.work)
    }
}

flat_nodes!();

/// The nodes of one symbol. Most methods have at most four arguments.
pub(super) type Tree<'a> = Long<'a, Kind, NodeData, 5>;

/// What a JNI node is.
///
/// Text is as the symbol spells it, with its `_1` and `_0xxxx` escapes and `_`
/// for the `.` or `/` of a class. [`Ast::class`](super::Ast::class) and
/// [`Ast::method`](super::Ast::method) decode it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// The root: a native method. Children: its [`Self::Class`], its
    /// [`Self::Name`] and, with [`NodeData::Signature`], a [`Self::Primitive`] or
    /// an [`Self::Object`] for each argument.
    Method,
    /// The class of the method, with its package.
    Class,
    /// The name of the method.
    Name,
    /// An argument of a primitive type, or an array of them. The text is the
    /// type's letter.
    Primitive,
    /// An argument of a class type, or an array of them. The text is the class.
    Object,
}

/// What a JNI node carries besides text and children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeData {
    /// Nothing.
    None,
    /// The [`Kind::Method`] is overloaded, so its name has the types of its
    /// arguments, of which there may be none.
    Signature,
    /// The type of a [`Kind::Primitive`].
    Primitive {
        /// The type of the elements.
        element: Primitive,
        /// The number of leading `[`; zero when the argument is no array.
        dimensions: u16,
    },
    /// The arrays of a [`Kind::Object`].
    Object {
        /// The number of leading `[`; zero when the argument is no array.
        dimensions: u16,
    },
}

/// The characters of an encoded name, with `_` as `separator`.
///
/// The parser has checked the name, so none is left out.
pub(super) fn decoded(name: &[u8], separator: char) -> impl Iterator<Item = char> {
    let mut rest = name;
    core::iter::from_fn(move || {
        let (token, length) = token(rest);
        rest = rest.get(length..)?;
        match token {
            Token::Literal(byte) => Some(char::from(byte)),
            Token::Separator => Some(separator),
            Token::Escaped(scalar) => Some(scalar),
            Token::Semicolon | Token::Bracket | Token::Invalid => None,
        }
    })
}

/// A primitive JNI descriptor base type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Primitive {
    /// `B`: `byte`.
    Byte,
    /// `C`: `char`.
    Char,
    /// `D`: `double`.
    Double,
    /// `F`: `float`.
    Float,
    /// `I`: `int`.
    Int,
    /// `J`: `long`.
    Long,
    /// `S`: `short`.
    Short,
    /// `Z`: `boolean`.
    Boolean,
}

impl Primitive {
    /// The Java source spelling of the type.
    #[must_use]
    pub const fn java_name(self) -> &'static str {
        match self {
            Self::Byte => "byte",
            Self::Char => "char",
            Self::Double => "double",
            Self::Float => "float",
            Self::Int => "int",
            Self::Long => "long",
            Self::Short => "short",
            Self::Boolean => "boolean",
        }
    }

    /// Classify a descriptor base-type byte.
    pub(crate) const fn from_descriptor(byte: u8) -> Option<Self> {
        match byte {
            b'B' => Some(Self::Byte),
            b'C' => Some(Self::Char),
            b'D' => Some(Self::Double),
            b'F' => Some(Self::Float),
            b'I' => Some(Self::Int),
            b'J' => Some(Self::Long),
            b'S' => Some(Self::Short),
            b'Z' => Some(Self::Boolean),
            _ => None,
        }
    }
}

/// One element of an encoded name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Token {
    /// A byte the mangling leaves unescaped.
    Literal(u8),
    /// A bare `_`: a binary-name separator, or `/` inside a descriptor name.
    Separator,
    /// `_1` or `_0xxxx`: an escaped character.
    Escaped(char),
    /// `_2`: `;`, the end of an object type.
    Semicolon,
    /// `_3`: `[`, one array dimension.
    Bracket,
    /// A truncated, malformed or unpaired-surrogate escape.
    Invalid,
}

/// Classify the element at the start of `bytes`, returning it with the number
/// of bytes it occupies.
pub(super) fn token(bytes: &[u8]) -> (Token, usize) {
    let Some(&first) = bytes.first() else {
        return (Token::Invalid, 0);
    };
    if first != b'_' {
        return (Token::Literal(first), 1);
    }
    match bytes.get(1) {
        Some(b'1') => (Token::Escaped('_'), 2),
        Some(b'2') => (Token::Semicolon, 2),
        Some(b'3') => (Token::Bracket, 2),
        Some(b'0') => escaped_scalar(bytes).map_or((Token::Invalid, 1), |(scalar, length)| {
            (Token::Escaped(scalar), length)
        }),
        // A separator is never followed by a digit: the escape set covers `_0`
        // to `_3`, and no Java identifier starts with a digit, so `_4` to `_9`
        // are malformed escapes rather than separator-plus-name.
        Some(byte) if byte.is_ascii_digit() => (Token::Invalid, 1),
        // A trailing `_` is a separator too: `Java_foo_bar__` ends with an
        // empty signature, so the second `_` of the delimiter is the last byte.
        None | Some(_) => (Token::Separator, 1),
    }
}

/// Decode the `_0xxxx` escape at the start of `bytes`, pairing surrogates.
///
/// A high surrogate must be followed by a low-surrogate escape; a lone low
/// surrogate is rejected. The returned length covers both halves of a pair.
fn escaped_scalar(bytes: &[u8]) -> Option<(char, usize)> {
    let high = hex4(bytes.get(2..6))?;
    if (0xD800..=0xDBFF).contains(&high) {
        let low = hex4(bytes.get(8..12))?;
        if bytes.get(6) != Some(&b'_') || bytes.get(7) != Some(&b'0') {
            return None;
        }
        if !(0xDC00..=0xDFFF).contains(&low) {
            return None;
        }
        let scalar = 0x1_0000 + ((high - 0xD800) << 10) + (low - 0xDC00);
        return char::from_u32(scalar).map(|scalar| (scalar, 12));
    }
    char::from_u32(high).map(|scalar| (scalar, 6))
}

/// Read exactly four hexadecimal digits, in either case.
fn hex4(bytes: Option<&[u8]>) -> Option<u32> {
    let bytes = bytes?;
    let mut value = 0;
    for &byte in bytes {
        value = value * 16 + char::from(byte).to_digit(16)?;
    }
    Some(value)
}
