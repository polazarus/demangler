//! Bounded parser for Java JNI native-method names.
//!
//! The grammar is the JNI escaping rule from the Java Native Interface
//! specification, documented in `refs/jni.md`:
//!
//! ```text
//! name        ::= "Java_" class "_" method ( "__" descriptor )?
//! class       ::= encoded ( "_" encoded )*        (package and class parts)
//! encoded     ::= literal | "_1" | "_2" | "_3" | "_0" hex4
//! descriptor  ::= "(" field* ")" return
//! field       ::= "_3"* ( base | "L" class "_2" )
//! return      ::= field | "V"
//! ```
//!
//! A bare `_` is the only separator, so the class/method boundary is the last
//! one before the descriptor delimiter, and a `__` pair is the delimiter
//! itself. Escape sequences are consumed as units, so an escape that follows a
//! separator (`p_0d835_0dd38`) never looks like a delimiter.
//!
//! The grammar is matched on bytes through the shared [`Cursor`]: a symbol name
//! is a byte string, so the parser never requires the input to be UTF-8. Every
//! escape is checked while parsing, so printing decodes all of them.

use super::Ast;
use super::node::{
    HARD_DEPTH, Kind, NodeData, ParseLimits, Primitive, Stored, Token, Tree, decoded, token,
};
use crate::parse::{Cursor, State, split_clone_suffix};
use crate::{BudgetKind, ParseError, ParseErrorKind};

/// The prefix every JNI native-method name starts with.
const PREFIX: &[u8] = b"Java_";

/// Parse a JNI native-method name from raw bytes within `limits`.
pub fn parse_bytes(symbol: &[u8], limits: ParseLimits) -> Result<Ast<'_>, ParseError> {
    let body = symbol
        .strip_prefix(PREFIX)
        .ok_or(ParseError::new(ParseErrorKind::NotThisScheme))?;

    let mut state = State::new(limits.cursor());
    let mut cursor = Cursor::new(symbol, 0, &mut state)?;
    charge(&mut cursor, body.len())?;

    let (body, suffix) = split_clone_suffix(body);
    let body = split_body(body, PREFIX.len())?;
    let mut tree = Tree::new(Stored::new(Kind::Method, NodeData::None, None));
    tree.push(Stored::new(Kind::Class, NodeData::None, Some(body.class)));
    tree.push(Stored::new(Kind::Name, NodeData::None, Some(body.method)));
    if let Some(signature) = body.signature {
        charge(&mut cursor, signature.len())?;
        tree.root.data = NodeData::Signature;
        parse_descriptor(signature, body.signature_at, limits.depth, &mut tree)?;
    }
    Ok(Ast { tree, suffix })
}

/// Charge `units` of work against the shared budget without moving the cursor.
///
/// The shared cursor is the only work meter the combinator layer exposes, so a
/// scan that works on a slice charges by advancing over it and rewinding.
fn charge(cursor: &mut Cursor<'_, '_>, units: usize) -> Result<(), ParseError> {
    let checkpoint = cursor.checkpoint();
    let _ = cursor.advance(units)?;
    cursor.reset(checkpoint);
    Ok(())
}

/// The three parts of an encoded body.
struct Body<'a> {
    /// The encoded class/package part, before the method separator.
    class: &'a [u8],
    /// The encoded method name.
    method: &'a [u8],
    /// The encoded argument list of a long-form name.
    signature: Option<&'a [u8]>,
    /// The symbol offset of `signature`.
    signature_at: usize,
}

/// Split the encoded body into the class part, the method and the signature.
///
/// The delimiter is the first pair of adjacent bare separators; escapes are
/// consumed as units, so `p_0d835_0dd38bc__` splits after the method rather
/// than inside it. `base` is the symbol offset of `body`, for error offsets.
fn split_body(body: &[u8], base: usize) -> Result<Body<'_>, ParseError> {
    let mut position = 0;
    let mut previous_separator = None;
    let mut last_separator = None;
    let mut delimiter = None;
    let mut separator = false;
    while position < body.len() {
        let (token, length) = token(&body[position..]);
        match token {
            Token::Separator => {
                if separator {
                    delimiter = Some(position - 1);
                    break;
                }
                separator = true;
                previous_separator = last_separator;
                last_separator = Some(position);
            }
            Token::Literal(byte) if byte.is_ascii_alphanumeric() => separator = false,
            Token::Escaped(_) => separator = false,
            _ => return Err(ParseError::invalid_at(base + position)),
        }
        position += length;
    }

    let end = delimiter.unwrap_or(body.len());
    // The delimiter's first `_` is the last separator seen, so the method
    // separator is the one before it.
    let separator = match delimiter {
        Some(_) => previous_separator,
        None => last_separator,
    }
    .ok_or_else(|| ParseError::invalid_at(base + body.len()))?;
    let class = &body[..separator];
    let method = &body[separator + 1..end];
    if class.is_empty() || method.is_empty() {
        return Err(ParseError::invalid_at(base + separator));
    }
    Ok(Body {
        class,
        method,
        signature: delimiter.map(|at| &body[at + 2..]),
        signature_at: delimiter.map_or(base + body.len(), |at| base + at + 2),
    })
}

/// Parse the mangled argument list of a long-form name.
///
/// The mangled form is the argument types with the descriptor's parentheses
/// dropped, so `([Ljava/lang/String;I)` becomes `_3Ljava_lang_String_2I`. An
/// empty signature is the no-argument overload.
///
/// `depth_limit` is the resolved array-dimension budget. A node stores its
/// dimension count in a `u16`, so the budget is also clamped to that
/// representation ceiling. `base` is the symbol offset of `signature`.
fn parse_descriptor<'a>(
    signature: &'a [u8],
    base: usize,
    depth_limit: usize,
    tree: &mut Tree<'a>,
) -> Result<(), ParseError> {
    let mut cursor = Signature {
        bytes: signature,
        base,
        position: 0,
        depth_limit: depth_limit.min(HARD_DEPTH),
    };
    while cursor.position < signature.len() {
        tree.push(cursor.field_type()?);
    }
    Ok(())
}

/// A position in a mangled descriptor.
struct Signature<'a> {
    bytes: &'a [u8],
    /// The symbol offset of `bytes`, for error offsets.
    base: usize,
    position: usize,
    /// Maximum array dimensions one type may carry.
    depth_limit: usize,
}

impl<'a> Signature<'a> {
    /// A malformed-descriptor error at the current position.
    const fn invalid(&self) -> ParseError {
        ParseError::invalid_at(self.base + self.position)
    }

    /// A budget error of `kind` at the current position.
    const fn budget(&self, kind: BudgetKind) -> ParseError {
        ParseError::at(ParseErrorKind::Budget(kind), self.base + self.position)
    }

    /// The token at the current position, without consuming it.
    fn peek(&self) -> Option<(Token, usize)> {
        if self.position >= self.bytes.len() {
            return None;
        }
        Some(token(&self.bytes[self.position..]))
    }

    /// Parse one field type: `_3`* followed by a base or object type.
    fn field_type(&mut self) -> Result<Stored<'a>, ParseError> {
        let mut dimensions = 0_usize;
        while self.peek() == Some((Token::Bracket, 2)) {
            dimensions += 1;
            if dimensions > self.depth_limit {
                return Err(self.budget(BudgetKind::ParseDepth));
            }
            self.position += 2;
        }
        let start = self.position;
        let (kind, text, element) = match self.peek() {
            Some((Token::Literal(b'L'), 1)) => {
                self.position += 1;
                (Kind::Object, self.object_name()?, None)
            }
            Some((Token::Literal(byte), 1)) => {
                let primitive = Primitive::from_descriptor(byte).ok_or_else(|| self.invalid())?;
                self.position += 1;
                let text = &self.bytes[start..self.position];
                (Kind::Primitive, text, Some(primitive))
            }
            _ => return Err(self.invalid()),
        };
        let dimensions =
            u16::try_from(dimensions).map_err(|_| self.budget(BudgetKind::ParseDepth))?;
        let data = element.map_or(NodeData::Object { dimensions }, |element| {
            NodeData::Primitive {
                element,
                dimensions,
            }
        });
        Ok(Stored::new(kind, data, Some(text)))
    }

    /// Parse an object type's binary name up to and including its `_2`.
    fn object_name(&mut self) -> Result<&'a [u8], ParseError> {
        let start = self.position;
        let end = loop {
            match self.peek() {
                Some((Token::Semicolon, 2)) => break self.position,
                Some((Token::Literal(byte), 1)) if byte.is_ascii_alphanumeric() => {
                    self.position += 1;
                }
                Some((Token::Separator, 1)) => self.position += 1,
                Some((Token::Escaped(_), length)) => self.position += length,
                _ => return Err(self.invalid()),
            }
        };
        let name = &self.bytes[start..end];
        // A binary name has no empty component: `L_2` or `La__b_2` are
        // malformed rather than an empty package or class.
        let mut last = '.';
        let doubled = decoded(name, '.')
            .any(|next| core::mem::replace(&mut last, next) == '.' && next == '.');
        if doubled || last == '.' {
            self.position = start;
            return Err(self.invalid());
        }
        self.position = end + 2;
        Ok(name)
    }
}
