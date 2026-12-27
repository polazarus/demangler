//! The names of the tables and functions that Microsoft's compiler makes for
//! exceptions: a prefix, then the name of what they are for.
//!
//! This is only their prefix, so that every module agrees on which names these are.
//! The parser of Microsoft names reads the rest.

/// A name of a table or function made for exceptions, up to what it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsvcTable<'a> {
    /// What it is, in words.
    pub words: &'static str,
    /// Its number, if there is one before the name it is for.
    pub number: &'a [u8],
    /// What comes after the prefix.
    pub subject: MsvcSubject,
    /// The length of the prefix.
    pub len: usize,
}

/// What a name of a table has after its prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsvcSubject {
    /// A symbol.
    Symbol,
    /// A symbol, then a `$` and a number.
    NumberedSymbol,
    /// The type of an exception.
    Type,
    /// The type descriptor of an exception, then its copy constructor, if any, and
    /// numbers.
    Descriptor,
}

/// The prefixes that may have a `<number>$` after them.
const NUMBERED: [(&[u8], &str); 8] = [
    (b"$unwind$", "unwind info"),
    (b"$pdata$", "function table entry"),
    (b"$chain$", "chained unwind info"),
    (b"$cppxdata$", "exception data"),
    (b"$ip2state$", "IP-to-state map"),
    (b"$stateUnwindMap$", "unwind map"),
    (b"$tryMap$", "try block map"),
    (b"$handlerMap$", "handler map"),
];

/// The prefixes of 32-bit code. The last three have a number at the end.
const X86: [(&[u8], &str, MsvcSubject); 8] = [
    (b"__ehhandler$", "exception handler", MsvcSubject::Symbol),
    (b"__ehfuncinfo$", "exception data", MsvcSubject::Symbol),
    (b"__unwindtable$", "unwind map", MsvcSubject::Symbol),
    (b"__tryblocktable$", "try block map", MsvcSubject::Symbol),
    (b"__sehtable$", "SEH scope table", MsvcSubject::Symbol),
    (b"__catchsym$", "handler map", MsvcSubject::NumberedSymbol),
    (b"__catch$", "catch block", MsvcSubject::NumberedSymbol),
    (
        b"__unwindfunclet$",
        "unwind funclet",
        MsvcSubject::NumberedSymbol,
    ),
];

/// Split `symbol` after its prefix, if it has one and a Microsoft name follows.
///
/// The `?` that starts this name is needed: what the compiler makes for a C
/// function (`$unwind$main`) has no mangled name in it, and `_TI1H` is also a C name.
pub fn split(symbol: &[u8]) -> Option<MsvcTable<'_>> {
    // No name of another kind pays for more than its first bytes.
    if !matches!(symbol, [b'$' | b'_', ..]) {
        return None;
    }
    for (prefix, words) in NUMBERED {
        let Some(rest) = symbol.strip_prefix(prefix) else {
            continue;
        };
        let digits = digits(rest);
        let (number, rest) = match rest.get(digits..) {
            Some([b'$', after @ ..]) if digits > 0 => (&rest[..digits], after),
            _ => (&[][..], rest),
        };
        return rest.starts_with(b"?").then_some(MsvcTable {
            words,
            number,
            subject: MsvcSubject::Symbol,
            len: symbol.len() - rest.len(),
        });
    }
    for (prefix, words, subject) in X86 {
        if let Some(rest) = symbol.strip_prefix(prefix) {
            return rest.starts_with(b"?").then_some(MsvcTable {
                words,
                number: &[],
                subject,
                len: prefix.len(),
            });
        }
    }
    split_throw(symbol)
}

/// Split `_TI<qualifiers><count>`, `_CTA<count>` or `_CT`, which have one more `_` in
/// 32-bit code.
fn split_throw(symbol: &[u8]) -> Option<MsvcTable<'_>> {
    let name = symbol.strip_prefix(b"_")?;
    let name = if name.starts_with(b"_") { name } else { symbol };
    let table = |words, subject, rest: &[u8]| MsvcTable {
        words,
        number: &[],
        subject,
        len: symbol.len() - rest.len(),
    };
    if let Some(rest) = name.strip_prefix(b"_CT")
        && rest.starts_with(b"??_R0")
    {
        return Some(table("catchable type", MsvcSubject::Descriptor, rest));
    }
    let (words, rest) = if let Some(rest) = name.strip_prefix(b"_CTA") {
        ("catchable type array", rest)
    } else {
        let rest = name.strip_prefix(b"_TI")?;
        // The qualifiers of what a thrown pointer points to, which its type lacks.
        match rest {
            [b'C', b'V', rest @ ..] => ("const volatile throw info", rest),
            [b'C', rest @ ..] => ("const throw info", rest),
            [b'V', rest @ ..] => ("volatile throw info", rest),
            _ => ("throw info", rest),
        }
    };
    let digits = digits(rest);
    let rest = rest.get(digits..)?;
    (digits > 0 && rest.starts_with(b"?A")).then(|| table(words, MsvcSubject::Type, rest))
}

/// The number of digits that `bytes` starts with.
fn digits(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .position(|byte| !byte.is_ascii_digit())
        .unwrap_or(bytes.len())
}

/// True when `symbol` starts like a name of Microsoft's compiler: `?`, `.?` for the
/// name in a type descriptor, or a prefix of a table made for exceptions.
pub fn is_msvc_name(symbol: &[u8]) -> bool {
    symbol.starts_with(b"?") || symbol.starts_with(b".?") || split(symbol).is_some()
}
