//! Output buffer shared by the C++ printers.
//!
//! The Itanium printer ([`super::printer`]) and the legacy printer
//! ([`super::legacy`]) write their text through the same buffer. Printing is
//! not a budget: the buffer enforces no depth, visit or output cap, because a
//! retained AST already fits the parse-time print envelope
//! ([`super::Ast::printable`]) resolved from the caller's
//! [`crate::Budget`]. The buffer only counts visits and depth so tests can
//! check the envelope is an upper bound.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::BudgetKind;
#[cfg(feature = "cpp-itanium")]
use crate::ParseErrorKind;
use crate::role::{Role, Sink};

/// Output text with the depth and visit accounting of one print run.
pub struct PrintBuffer {
    text: String,
    depth: u32,
    max_depth: u32,
    visits: usize,
    limits: PrintLimits,
    /// The limit a trial print ran into.
    exhausted: Option<BudgetKind>,
    /// The role of what is written now.
    role: Role,
    /// Where each role starts in the text, when they are recorded.
    roles: Option<Vec<(usize, Role)>>,
}

/// What a trial print may use before the tree is rejected.
#[derive(Clone, Copy)]
pub struct PrintLimits {
    pub(crate) visits: usize,
    pub(crate) bytes: usize,
    pub(crate) depth: usize,
}

impl PrintLimits {
    /// The limits of a real print: none.
    const NONE: Self = Self {
        visits: usize::MAX,
        bytes: usize::MAX,
        depth: usize::MAX,
    };
}

impl PrintBuffer {
    /// Create an empty buffer, with room for most names.
    pub(crate) fn new() -> Self {
        Self {
            text: String::with_capacity(256),
            depth: 0,
            max_depth: 0,
            visits: 0,
            limits: PrintLimits::NONE,
            exhausted: None,
            role: Role::Text,
            roles: None,
        }
    }

    /// Record the roles from here on.
    pub(crate) fn record_roles(&mut self) {
        self.roles = Some(Vec::new());
    }

    /// Give `role` to the text that follows, and return the role before.
    pub(crate) fn set_role(&mut self, role: Role) -> Role {
        if let Some(roles) = &mut self.roles {
            roles.push((self.text.len(), role));
        }
        core::mem::replace(&mut self.role, role)
    }

    /// Write `text` with `role`.
    pub(crate) fn write_role(&mut self, role: Role, text: &str) -> fmt::Result {
        let before = self.set_role(role);
        let result = self.write(text);
        let _ = self.set_role(before);
        result
    }

    /// Write the text to `out`, with the roles if they were recorded.
    pub(crate) fn write_to<W: Sink + ?Sized>(&self, out: &mut W) -> fmt::Result {
        let roles = self.roles.as_deref().unwrap_or_default();
        let first = roles.first().map_or(self.text.len(), |&(start, _)| start);
        out.write_str(self.text.get(..first).ok_or(fmt::Error)?)?;
        for (index, &(start, role)) in roles.iter().enumerate() {
            let end = roles
                .get(index + 1)
                .map_or(self.text.len(), |&(next, _)| next);
            out.write_role(role, self.text.get(start..end).ok_or(fmt::Error)?)?;
        }
        Ok(())
    }

    /// Fail once the print goes past `limits`.
    #[cfg(feature = "cpp-itanium")]
    pub(crate) const fn limit(&mut self, limits: PrintLimits) {
        self.limits = limits;
    }

    /// The parse error for the limit the print ran into, if it did.
    #[cfg(feature = "cpp-itanium")]
    pub(crate) fn exhausted(&self) -> Option<ParseErrorKind> {
        self.exhausted.map(ParseErrorKind::Budget)
    }

    /// Fail with `kind` when `used` is past `limit`.
    const fn check(&mut self, kind: BudgetKind, used: usize, limit: usize) -> fmt::Result {
        if used > limit {
            self.exhausted = Some(kind);
            return Err(fmt::Error);
        }
        Ok(())
    }

    /// The text written so far.
    #[cfg(test)]
    pub(crate) fn as_str(&self) -> &str {
        &self.text
    }

    /// Enter one recursion level, counting one node visit.
    pub(crate) fn enter(&mut self) -> fmt::Result {
        self.visits = self.visits.saturating_add(1);
        self.depth = self.depth.saturating_add(1);
        self.max_depth = self.max_depth.max(self.depth);
        self.check(BudgetKind::ExpansionVisits, self.visits, self.limits.visits)?;
        let depth = usize::try_from(self.depth).unwrap_or(usize::MAX);
        self.check(BudgetKind::ParseDepth, depth, self.limits.depth)
    }

    /// Leave one recursion level opened by [`Self::enter`].
    pub(crate) const fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Node visits charged by this print run.
    #[cfg(test)]
    pub(crate) const fn visits(&self) -> usize {
        self.visits
    }

    /// Maximum recursion depth reached.
    #[cfg(test)]
    pub(crate) const fn max_depth(&self) -> u32 {
        self.max_depth
    }

    /// Bytes collected in the buffer.
    #[cfg(test)]
    pub(crate) const fn bytes(&self) -> usize {
        self.text.len()
    }

    /// Collected output text.
    #[cfg(all(test, feature = "cpp-itanium"))]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Append `text`.
    pub(crate) fn write(&mut self, text: &str) -> fmt::Result {
        self.text.push_str(text);
        self.check(
            BudgetKind::ExpansionBytes,
            self.text.len(),
            self.limits.bytes,
        )
    }

    /// Append one character.
    pub(crate) fn write_char(&mut self, ch: char) -> fmt::Result {
        self.text.push(ch);
        self.check(
            BudgetKind::ExpansionBytes,
            self.text.len(),
            self.limits.bytes,
        )
    }

    /// Number of bytes written so far.
    ///
    /// The Itanium printer rewinds speculative output, so it is the only
    /// caller of this pair.
    #[cfg(feature = "cpp-itanium")]
    pub(crate) const fn position(&self) -> usize {
        self.text.len()
    }

    /// Drop everything after the first `position` bytes.
    #[cfg(feature = "cpp-itanium")]
    pub(crate) fn truncate(&mut self, position: usize) {
        self.text.truncate(position);
        if let Some(roles) = &mut self.roles {
            while roles.last().is_some_and(|&(start, _)| start >= position) {
                let _ = roles.pop();
            }
            roles.push((position, self.role));
        }
    }

    /// The last character written.
    pub(crate) fn last_char(&self) -> Option<char> {
        self.text.chars().next_back()
    }
}

#[cfg(test)]
mod tests;
