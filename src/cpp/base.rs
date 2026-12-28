//! What the three C++ parsers have in common: the position, the budget and the nodes.
//!
//! Each parser derefs to its [`Base`], so that its productions use the methods here as
//! their own.

use super::Kind;
use super::graph::{ChildIds, Graph, Pool, Text};
use crate::arena::NodeId;
use crate::budget::{CPP_MIN_WORK, CPP_WORK_PER_BYTE, ParseLimits};
use crate::{BudgetKind, ParseError, ParseErrorKind};

/// The state of one parse of `bytes`.
pub struct Base<'a> {
    pub bytes: &'a [u8],
    /// The next byte to read, never past the end.
    pub pos: usize,
    /// The tree under construction.
    pub graph: Graph<'a>,
    pub limits: ParseLimits,
    pub depth: usize,
    pub nodes: usize,
    pub work: usize,
    pub work_limit: usize,
}

impl<'a> Base<'a> {
    /// Start at the first byte, unless there are more than the limits allow.
    pub fn new(
        bytes: &'a [u8],
        limits: ParseLimits,
        pool: Option<&Pool>,
    ) -> Result<Self, ParseError> {
        if bytes.len() > limits.input {
            return Err(ParseError::budget(BudgetKind::Input));
        }
        // The allowance is derived from the symbol length and capped by the
        // resolved work budget, so raising the input budget alone does not
        // raise the work allowance.
        let work_limit = bytes
            .len()
            .saturating_mul(CPP_WORK_PER_BYTE)
            .saturating_add(CPP_MIN_WORK)
            .min(limits.work);
        Ok(Self {
            bytes,
            pos: 0,
            graph: Graph::new(bytes, pool),
            limits,
            depth: 0,
            nodes: 0,
            work: 0,
            work_limit,
        })
    }

    pub const fn error(&self, kind: ParseErrorKind) -> ParseError {
        ParseError::at(kind, self.pos)
    }

    pub fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    /// The bytes that are left.
    #[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc"))]
    pub fn remaining(&self) -> &'a [u8] {
        self.bytes.get(self.pos..).unwrap_or_default()
    }

    /// Read `byte` if it is the next one.
    pub fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        if found {
            self.pos += 1;
        }
        found
    }

    pub fn expect(&mut self, byte: u8) -> Result<(), ParseError> {
        if self.eat(byte) {
            Ok(())
        } else if self.peek().is_none() {
            Err(self.error(ParseErrorKind::UnexpectedEnd))
        } else {
            Err(self.error(ParseErrorKind::Invalid))
        }
    }

    /// Charge one unit of work.
    pub const fn tick(&mut self) -> Result<(), ParseError> {
        self.work += 1;
        if self.work > self.work_limit {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::Work)));
        }
        Ok(())
    }

    /// Go one level down, until [`Self::leave`].
    pub fn enter(&mut self) -> Result<(), ParseError> {
        self.tick()?;
        if self.depth >= self.limits.depth {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::ParseDepth)));
        }
        self.depth += 1;
        Ok(())
    }

    pub const fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Add a node for the bytes from `start` to here.
    #[cfg(any(feature = "cpp-itanium", feature = "cpp-gnu-v2"))]
    pub fn make(
        &mut self,
        kind: Kind,
        text: Option<Text<'_>>,
        start: usize,
        children: impl ChildIds,
    ) -> Result<NodeId, ParseError> {
        self.make_prefixed(kind, text, start, children, false)
    }

    /// Add a node as [`Self::make`] does. With `flat_prefix`, the printer walks the
    /// first children in a loop, so only the last one is a level deeper.
    pub fn make_prefixed(
        &mut self,
        kind: Kind,
        text: Option<Text<'_>>,
        start: usize,
        children: impl ChildIds,
        flat_prefix: bool,
    ) -> Result<NodeId, ParseError> {
        self.nodes += 1;
        if self.nodes > self.limits.nodes {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::Nodes)));
        }
        let span = if start <= self.pos {
            u32::try_from(start)
                .ok()
                .zip(u32::try_from(self.pos).ok())
                .map(|(start, end)| start..end)
        } else {
            None
        };
        Ok(self.graph.push(kind, text, span, children, flat_prefix))
    }
}

/// The reads of the grammars that look ahead from the position.
#[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc"))]
impl<'a> Base<'a> {
    pub fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos.saturating_add(offset)).copied()
    }

    pub fn starts_with(&self, tag: &[u8]) -> bool {
        self.remaining().starts_with(tag)
    }

    /// Go `count` bytes further.
    pub fn bump(&mut self, count: usize) -> Result<(), ParseError> {
        if count > self.remaining().len() {
            return Err(self.error(ParseErrorKind::UnexpectedEnd));
        }
        self.pos += count;
        Ok(())
    }

    /// The bytes from `start` to `end`, two positions of the parse.
    ///
    /// A range that is not in the input yields an empty slice, not a panic.
    pub fn consumed(&self, start: usize, end: usize) -> &'a [u8] {
        self.bytes.get(start..end).unwrap_or_default()
    }
}

/// Make a parser with a field `base` use the [`Base`] in it as its own.
macro_rules! deref_to_base {
    ($parser:ident) => {
        impl<'a> core::ops::Deref for $parser<'a> {
            type Target = $crate::cpp::base::Base<'a>;

            fn deref(&self) -> &Self::Target {
                &self.base
            }
        }

        impl core::ops::DerefMut for $parser<'_> {
            fn deref_mut(&mut self) -> &mut Self::Target {
                &mut self.base
            }
        }
    };
}
pub(super) use deref_to_base;
