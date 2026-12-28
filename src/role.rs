//! What each part of a demangled text is, for tools that colour it.

use core::fmt;

/// What a part of the demangled text is.
///
/// [`Demangled::write_parts`](crate::Demangled::write_parts) reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Role {
    /// Punctuation, values, and words that explain, such as `vtable for `.
    Text,
    /// The symbol's own name, such as `push_back`.
    Name,
    /// Another name: a namespace, module, class, or enclosing function.
    Scope,
    /// A type that the language has built in, such as `int`, or one with a mangling
    /// of its own, such as `std::string`.
    Type,
    /// What changes a type or a function, such as `const`, `*` or `__cdecl`.
    Qualifier,
    /// What a compiler or linker added to the name, such as ` (.cold)`.
    Suffix,
}

/// A sink for the text of a printer, which also tells the role of the text.
///
/// Every sink but [`Parts`] ignores the roles.
pub trait Sink: fmt::Write {
    /// Give `role` to the text that follows, and return the role before.
    fn set_role(&mut self, role: Role) -> Role {
        role
    }

    /// True when the roles are used.
    #[allow(
        dead_code,
        reason = "only the printers that look for the name first ask"
    )]
    fn has_roles(&self) -> bool {
        false
    }

    /// True when a function is written without its parameters, result and qualifiers.
    ///
    /// It is about the function that the symbol is, and not about others in its text.
    #[allow(
        dead_code,
        reason = "some feature sets have no language with signatures"
    )]
    fn omits_signature(&self) -> bool {
        false
    }

    /// Give `role` to what `write` writes.
    fn with_role(
        &mut self,
        role: Role,
        write: impl FnOnce(&mut Self) -> fmt::Result,
    ) -> fmt::Result {
        let before = self.set_role(role);
        let result = write(self);
        let _ = self.set_role(before);
        result
    }

    /// Write `text` with `role`.
    fn write_role(&mut self, role: Role, text: &str) -> fmt::Result {
        self.with_role(role, |out| out.write_str(text))
    }
}

impl Sink for fmt::Formatter<'_> {}

#[cfg(test)]
impl Sink for std::string::String {}

#[cfg(all(not(test), feature = "swift"))]
impl Sink for alloc::string::String {}

/// A sink that gives each piece of text to a function, with its role.
pub struct Parts<'w> {
    role: Role,
    write: &'w mut dyn FnMut(Role, &str) -> fmt::Result,
}

impl<'w> Parts<'w> {
    pub(crate) fn new(write: &'w mut dyn FnMut(Role, &str) -> fmt::Result) -> Self {
        Self {
            role: Role::Text,
            write,
        }
    }
}

impl fmt::Write for Parts<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if text.is_empty() {
            return Ok(());
        }
        (self.write)(self.role, text)
    }
}

impl Sink for Parts<'_> {
    fn set_role(&mut self, role: Role) -> Role {
        core::mem::replace(&mut self.role, role)
    }

    fn has_roles(&self) -> bool {
        true
    }
}

/// A sink that wants a function without its signature, and drops the suffixes.
pub struct NameOnly<'w, W: ?Sized> {
    role: Role,
    out: &'w mut W,
}

impl<'w, W: Sink + ?Sized> NameOnly<'w, W> {
    pub(crate) const fn new(out: &'w mut W) -> Self {
        Self {
            role: Role::Text,
            out,
        }
    }
}

impl<W: Sink + ?Sized> fmt::Write for NameOnly<'_, W> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if self.role == Role::Suffix {
            return Ok(());
        }
        self.out.write_str(text)
    }
}

impl<W: Sink + ?Sized> Sink for NameOnly<'_, W> {
    fn set_role(&mut self, role: Role) -> Role {
        let _ = self.out.set_role(role);
        core::mem::replace(&mut self.role, role)
    }

    // To know the suffixes.
    fn has_roles(&self) -> bool {
        true
    }

    fn omits_signature(&self) -> bool {
        true
    }
}
