//! What printing a tree costs at most, known before it is printed.

/// Conservative printer envelope of a node.
///
/// Visits count a shared child once per reference and depth is the structural
/// nesting. Bytes are an upper bound that each backend works out for its own
/// printer. Every sum saturates.
#[derive(Debug, Clone, Copy, Default)]
pub struct Envelope {
    /// Expanded printer visits.
    pub(crate) visits: usize,
    /// Structural printer depth.
    pub(crate) depth: u32,
    /// Upper bound on the rendered bytes.
    pub(crate) bytes: usize,
}

impl Envelope {
    /// The envelope of a node without children that prints at most `bytes`.
    pub(crate) const fn leaf(bytes: usize) -> Self {
        Self {
            visits: 1,
            depth: 1,
            bytes,
        }
    }

    /// Add a child, which the printer reaches `frames` calls deeper.
    #[must_use]
    pub(crate) fn with_child(self, child: Self, frames: u32) -> Self {
        Self {
            visits: self.visits.saturating_add(child.visits),
            depth: self.depth.max(child.depth.saturating_add(frames)),
            bytes: self.bytes.saturating_add(child.bytes),
        }
    }

    /// The gate that a tree of this envelope does not pass, if any.
    #[cfg(any(feature = "rust", feature = "swift"))]
    pub(crate) const fn excess(
        self,
        limits: &crate::budget::ParseLimits,
        max_depth: usize,
    ) -> Option<crate::BudgetKind> {
        if self.visits > limits.expansion_visits {
            Some(crate::BudgetKind::ExpansionVisits)
        } else if self.bytes > limits.expansion_bytes {
            Some(crate::BudgetKind::ExpansionBytes)
        } else if self.depth as usize > max_depth {
            Some(crate::BudgetKind::ParseDepth)
        } else {
            None
        }
    }
}
