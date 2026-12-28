use core::fmt;

use super::{Fail, PResult, Span};

/// A checkpoint restores position and depth; consumed work is never refunded.
#[derive(Clone, Copy)]
pub struct Checkpoint {
    pos: usize,
    depth: u16,
}

/// Parser budgets shared by the byte cursor.
///
/// Node allocation is owned by the AST-building backend (D, Rust, Swift and
/// the C++ parsers keep their own counters); the shared cursor bounds the
/// input, nesting and work axes.
pub struct Limits {
    pub(crate) input: u32,
    pub(crate) depth: u16,
    pub(crate) work: u32,
}

impl Limits {
    /// Limits for a parser that counts its own depth and work.
    pub(crate) fn input_only(input: usize) -> Self {
        Self::saturating(input, usize::MAX, usize::MAX)
    }

    /// Limits from resolved `usize` budgets, saturating each at its field.
    ///
    /// Backends clamp to hard ceilings that fit these fields, so saturation
    /// never changes a resolved value; it only keeps the narrowing total.
    pub(crate) fn saturating(input: usize, depth: usize, work: usize) -> Self {
        Self {
            input: u32::try_from(input).unwrap_or(u32::MAX),
            depth: u16::try_from(depth).unwrap_or(u16::MAX),
            work: u32::try_from(work).unwrap_or(u32::MAX),
        }
    }
}

/// Mutable work/depth accounting for one parse.
pub struct State {
    pub(crate) limits: Limits,
    work: u32,
    depth: u16,
    /// The budget that stopped the parse, when a budget rather than the
    /// grammar did.
    exhausted: Option<crate::BudgetKind>,
}

impl State {
    pub(crate) const fn new(limits: Limits) -> Self {
        Self {
            limits,
            work: 0,
            depth: 0,
            exhausted: None,
        }
    }

    const fn charge(&mut self, units: u32, offset: u32) -> PResult<()> {
        self.work = self.work.saturating_add(units);
        if self.work > self.limits.work {
            self.record(crate::BudgetKind::Work);
            return Err(Fail::work_budget(offset));
        }
        Ok(())
    }

    /// Work units charged so far.
    #[cfg(feature = "swift")]
    pub(crate) const fn work(&self) -> u32 {
        self.work
    }

    /// The budget that stopped the parse, if one did, rather than the grammar.
    ///
    /// The cursor records work and depth exhaustion itself; a backend with
    /// other budgets (nodes, iterative layers) records them with
    /// [`Cursor::exhaust`]. A nested parse uses this to tell a payload that is
    /// not a symbol from one that ran out of budget.
    #[cfg(feature = "swift")]
    pub(crate) const fn exhausted_by(&self) -> Option<crate::BudgetKind> {
        self.exhausted
    }

    /// Record that `kind` stopped the parse, keeping the first budget hit.
    const fn record(&mut self, kind: crate::BudgetKind) {
        if self.exhausted.is_none() {
            self.exhausted = Some(kind);
        }
    }
}

/// A bounded byte cursor over one input slice.
pub struct Cursor<'a, 's> {
    bytes: &'a [u8],
    pos: usize,
    base: u32,
    state: &'s mut State,
}

impl<'a, 's> Cursor<'a, 's> {
    pub(crate) fn new(bytes: &'a [u8], base: u32, state: &'s mut State) -> PResult<Self> {
        if bytes.len() > state.limits.input as usize {
            return Err(Fail::input_budget(0));
        }
        state.charge(0, 0)?;
        Ok(Self {
            bytes,
            pos: 0,
            base,
            state,
        })
    }

    pub(crate) const fn pos(&self) -> usize {
        self.pos
    }

    /// Total input length, independent of the cursor position.
    pub(crate) const fn input_len(&self) -> usize {
        self.bytes.len()
    }

    pub(crate) fn remaining(&self) -> &'a [u8] {
        self.bytes.get(self.pos..).unwrap_or(&[])
    }

    pub(crate) fn bytes_between(&self, start: usize, end: usize) -> Option<&'a [u8]> {
        self.bytes.get(start..end)
    }

    /// The byte at the absolute position `pos`.
    ///
    /// A back-reference re-scan resolves a target behind the cursor, so it
    /// reads at an absolute position rather than through [`Self::peek`].
    pub(crate) fn byte_at(&self, pos: usize) -> Option<u8> {
        self.bytes.get(pos).copied()
    }

    pub(crate) fn peek(&self) -> Option<u8> {
        self.byte_at(self.pos)
    }

    pub(crate) fn peek_at(&self, offset: usize) -> Option<u8> {
        self.byte_at(self.pos.saturating_add(offset))
    }

    pub(crate) fn starts_with(&self, tag: &[u8]) -> bool {
        self.starts_with_at(self.pos, tag)
    }

    /// True when the input at the absolute position `pos` starts with `tag`.
    ///
    /// A back-reference re-scan inspects bytes behind the cursor, so it reads at
    /// an absolute position rather than through [`Self::starts_with`].
    pub(crate) fn starts_with_at(&self, pos: usize, tag: &[u8]) -> bool {
        self.bytes
            .get(pos..)
            .is_some_and(|rest| rest.starts_with(tag))
    }

    /// Charge `units` of work without moving the cursor.
    ///
    /// A lookahead scan that reads a slice without consuming it meters its
    /// bytes here instead of by advancing over them.
    pub(crate) fn charge(&mut self, units: usize) -> PResult<()> {
        let units = u32::try_from(units).unwrap_or(u32::MAX);
        self.state.charge(units, self.offset())
    }

    /// Move to the absolute position `pos` without charging work.
    ///
    /// Back references re-scan an earlier part of the input, so a parser has to
    /// jump backwards; the scan that follows is what the work budget meters.
    /// A forward jump only skips a length the caller has already read and
    /// metered itself.
    pub(crate) fn seek(&mut self, pos: usize) -> PResult<()> {
        if pos > self.bytes.len() {
            return Err(Fail::backtrack(self.offset()));
        }
        self.pos = pos;
        Ok(())
    }

    /// The nesting depth this parse may enter.
    ///
    /// A backend whose grammar counts nesting in its own scan (Go's balanced
    /// groups, Objective-C's brackets, JNI's array dimensions) reads the
    /// resolved budget here instead of a compiled-in constant.
    pub(crate) const fn depth_limit(&self) -> u16 {
        self.state.limits.depth
    }

    pub(crate) const fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            pos: self.pos,
            depth: self.state.depth,
        }
    }

    pub(crate) const fn reset(&mut self, checkpoint: Checkpoint) {
        self.pos = checkpoint.pos;
        self.state.depth = checkpoint.depth;
    }

    pub(crate) fn advance(&mut self, len: usize) -> PResult<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| Fail::length_overflow(self.offset()))?;
        let bytes = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| Fail::end_of_input(self.offset()))?;
        self.state
            .charge(u32::try_from(len).unwrap_or(u32::MAX), self.offset())?;
        self.pos = end;
        Ok(bytes)
    }

    /// Match a literal and return its span; a failure consumes nothing.
    pub(crate) fn tag(&mut self, literal: &[u8]) -> PResult<Span> {
        let checkpoint = self.checkpoint();
        if !self.starts_with(literal) {
            // Input that ends inside the literal ran out rather than mismatched.
            if literal.starts_with(self.remaining()) {
                return Err(Fail::end_of_input(self.offset()));
            }
            return Err(Fail::backtrack(self.offset()));
        }
        let _ = self.advance(literal.len())?;
        Ok(self.span(checkpoint))
    }

    /// Read a decimal number: none is a mismatch, and one that does not fit commits.
    pub(crate) fn decimal(&mut self) -> PResult<usize> {
        let mut value = 0_usize;
        let mut any = false;
        while let Some(byte @ b'0'..=b'9') = self.peek() {
            value = value
                .checked_mul(10)
                .and_then(|v| v.checked_add(usize::from(byte - b'0')))
                .ok_or_else(|| Fail::cut(self.offset()))?;
            let _ = self.advance(1)?;
            any = true;
        }
        if !any {
            return Err(Fail::backtrack(self.offset()));
        }
        Ok(value)
    }

    pub(crate) fn enter(&mut self) -> PResult<()> {
        self.state.charge(1, self.offset())?;
        self.state.depth = self.state.depth.saturating_add(1);
        if self.state.depth > self.state.limits.depth {
            self.state.record(crate::BudgetKind::ParseDepth);
            return Err(Fail::depth_budget(self.offset()));
        }
        Ok(())
    }

    /// Record that a budget the backend keeps itself stopped the parse.
    #[cfg(feature = "swift")]
    pub(crate) const fn exhaust(&mut self, kind: crate::BudgetKind) {
        self.state.record(kind);
    }

    /// Work units this parse has charged so far.
    #[cfg(feature = "swift")]
    pub(crate) const fn work_used(&self) -> u32 {
        self.state.work
    }

    pub(crate) const fn leave(&mut self) {
        self.state.depth = self.state.depth.saturating_sub(1);
    }

    pub(crate) fn span(&self, from: Checkpoint) -> Span {
        Span::new(
            self.base
                .saturating_add(u32::try_from(from.pos).unwrap_or(u32::MAX)),
            self.base
                .saturating_add(u32::try_from(self.pos).unwrap_or(u32::MAX)),
        )
    }

    pub(crate) fn offset(&self) -> u32 {
        self.base
            .saturating_add(u32::try_from(self.pos).unwrap_or(u32::MAX))
    }

    /// A parse error of `kind` at the current position.
    pub(crate) fn error(&self, kind: crate::ParseErrorKind) -> crate::ParseError {
        crate::ParseError::at(kind, self.offset() as usize)
    }

    /// A malformed-input error at the current position: an
    /// [`UnexpectedEnd`](crate::ParseErrorKind::UnexpectedEnd) once the input
    /// is exhausted, since the production needed another byte.
    pub(crate) fn invalid(&self) -> crate::ParseError {
        self.error(Self::invalid_kind(self.pos, self.bytes.len()))
    }

    /// `Invalid`, or `UnexpectedEnd` when `pos` is past the last byte.
    pub(crate) const fn invalid_kind(pos: usize, len: usize) -> crate::ParseErrorKind {
        if pos >= len {
            crate::ParseErrorKind::UnexpectedEnd
        } else {
            crate::ParseErrorKind::Invalid
        }
    }

    /// A parse error of `kind` at byte `at` of `part`, a sub-slice of this
    /// cursor's input.
    ///
    /// A backend that classifies sub-slices and keeps the cursor only as a
    /// budget meter names the offending byte this way.
    pub(crate) fn error_in(
        &self,
        kind: crate::ParseErrorKind,
        part: &[u8],
        at: usize,
    ) -> crate::ParseError {
        let pos = self.pos_in(part, at);
        crate::ParseError::at(kind, (self.base as usize).saturating_add(pos))
    }

    /// A malformed-input error at byte `at` of `part`; see [`Self::error_in`]
    /// and [`Self::invalid`].
    pub(crate) fn invalid_in(&self, part: &[u8], at: usize) -> crate::ParseError {
        let kind = Self::invalid_kind(self.pos_in(part, at), self.bytes.len());
        self.error_in(kind, part, at)
    }

    /// The input position of byte `at` of `part`. A `part` outside the input
    /// falls back to the cursor position.
    fn pos_in(&self, part: &[u8], at: usize) -> usize {
        let start = part
            .as_ptr()
            .addr()
            .wrapping_sub(self.bytes.as_ptr().addr());
        if start <= self.bytes.len() {
            start.saturating_add(at)
        } else {
            self.pos
        }
    }

    /// A budget error of `kind` at the current position.
    pub(crate) fn budget(&self, kind: crate::BudgetKind) -> crate::ParseError {
        self.error(crate::ParseErrorKind::Budget(kind))
    }
}

impl fmt::Debug for Cursor<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cursor")
            .field("pos", &self.pos)
            .field("remaining", &self.remaining().len())
            .finish()
    }
}
