//! Legacy C++ demangling: GNU v2 (old GNU, cfront-era), ARM C++, EDG C++ and
//! HP aCC C++.
//!
//! GNU v2 is the mangling GCC used before the Itanium C++ ABI. A legacy name
//! carries no version prefix: the name is spelled out and the signature
//! follows a `__` separator, as in `foo__Fiv` (`foo(int, void)`) or
//! `bar__3foo` (`foo::bar(void)`). The separator is not unique — `a__b__c`
//! demangles as `a__b(char)`, not `b::a(...)` — so the parser tries every
//! `__` split point and accepts the first one that consumes the whole symbol.
//! A prefix match alone never selects the dialect.
//!
//! ARM C++ and EDG C++ are cfront-derived dialects with the same declarator
//! grammar. They differ from GNU v2 in four documented ways:
//!
//! - special names are spelled `__ct__<class>` (constructor),
//!   `__dt__<class>` (destructor), `__vtbl__<class>[__<class>...]` (virtual
//!   table), `__sti__<name>`/`__std__<name>` (static initialiser and
//!   destructor wrappers) and `<name>__pt__<count>_<args>` (ARM parameterized
//!   type; EDG also spells it `__tm__` and `__ps__`);
//! - `F` marks the argument list. A template component implies one for both
//!   dialects and EDG also implies one after a length-prefixed class name;
//!   without an argument list and without an implied one the symbol names a
//!   data object, so `bar__3foo` is `foo::bar` for both dialects while GNU v2
//!   reads it as `foo::bar(void)`;
//! - argument back-references (`T<n>`, `N<count><n>`) are numbered from one
//!   and only see types encoded after the `F` marker; back-references in type
//!   position stay zero-based as in GNU v2, which is what the reference
//!   demangler does;
//! - EDG may append the return type after the argument list (`foo__Fi_v`);
//!   the legacy printers drop it, as the reference demangler does.
//!
//! Those spellings are dialect markers: user code cannot legitimately define
//! an identifier such as `__ct`, so a symbol carrying one is parsed as ARM or
//! EDG first and falls back to GNU v2 when that parse is not complete. Every
//! other name keeps GNU v2 precedence, and a name is never claimed by a
//! dialect whose parser does not consume the whole symbol.
//!
//! HP aCC C++ is the third cfront-derived dialect. It shares the ARM
//! declarator grammar and the ARM special names (`__ct__`, `__dt__`,
//! `__vtbl__`, `__sti__`, `__std__`) and differs in three ways:
//!
//! - a template spec follows a name as `X<argument>*`, as in `foo__XSP5_Fv`
//!   (`foo<5>(void)`). An argument is `T<type>`, an `S`/`U` integral value
//!   (`S`/`U`, then `P`, `N` or `M`, then digits; `U` prints a trailing `U`
//!   and `M` is `-2147483648`) or an `A<count><name>` named literal
//!   (`&<name>`). The spec may follow any length-prefixed class name, so
//!   `foo__F3barXSP6` is `foo(bar<6>)`;
//! - an alternate entry point suffix `_<digits>` after a name or signature
//!   is dropped, as the reference demangler drops it (`foo__Fi_1` is
//!   `foo(int)`, `bar__3foo_1` is `foo::bar`);
//! - the parameterized-type form is not HP: the reference demangler rejects
//!   `__pt__` in HP mode, so it is rejected here too.
//!
//! HP is tried after the other legacy dialects, because every HP name that the
//! other dialects read the same way keeps their precedence; only a name whose
//! other readings fail is claimed as HP. A name is never claimed from a
//! prefix.
//!
//! # Supported grammar
//!
//! - `__`-separated function names, the empty-name constructor form
//!   (`__3foo`) and the `_$_` destructor form (GNU v2 only);
//! - unqualified names, `Q<n>`-qualified names, template-ids and the encoded
//!   `static`/`const`/`volatile`/`__restrict` function qualifiers;
//! - operator names (`__pl`, `op$pl`, `op$assign_pl`), method operators
//!   (`__as__<class>`, `__apl__<class>`) and conversion operators
//!   (`__op<type>`, `type$<type>`);
//! - `F`-suffixed parameter lists, back-references (`T<n>`, `N<count><n>`)
//!   and the trailing `e` ellipsis;
//! - builtin types with `const`/`volatile`/`__restrict`, `unsigned`,
//!   `signed` and `__complex`; pointers, references, rvalue references,
//!   arrays, function types and member-function pointers, including the
//!   optional `_<return type>` suffix of a function type;
//! - template argument lists with type arguments (`Z<type>`) and integral
//!   value arguments, including the `true`/`false` spelling of a `bool`;
//! - the `G` class marker;
//! - the `__vt_`/`_vt$` virtual table, `__ti`/`__tf` type information and
//!   `__thunk_` thunk special names, `_GLOBAL_$I$`/`_GLOBAL_$D$` (or
//!   `_GLOBAL_.I.`/`_GLOBAL_.D.`) constructor and destructor wrappers, and
//!   `_<name><marker><variable>` static data members (GNU v2 only);
//! - the ARM/EDG special names listed above;
//! - the HP aCC `X` template spec, its `S`/`U`/`A` arguments and the
//!   alternate entry point suffix listed above.
//!
//! Unsupported productions are rejected rather than approximated: squangling
//! (`K`, `B`, `n`), member templates (`H`), template template parameters,
//! `X`/`Y` template parameter references, the HP local-class `L` type and the
//! remaining HP cfront template extensions, EDG's recursive qualified-name
//! components, and the ARM/EDG local-variable and thunk forms.
//!
//! The vendor dialects outside the cfront family — Sun/Oracle Studio, IBM XL,
//! SGI MIPSpro, Metrowerks CodeWarrior, Watcom, Borland/Embarcadero and Digital
//! Mars — are not parsed at all. No permissively licensed corpus or trustworthy
//! oracle for them is available, and their spellings collide with schemes this
//! crate already claims (GNU v2, MSVC, PE/COFF and Delphi), so a guessed reading
//! would risk wrong output; `refs/cpp.md` records the evidence. Lucid needs no
//! dialect of its own: it is a subset of the ARM grammar.
//!
//! # Spelling
//!
//! The text follows the legacy `c++filt` conventions: an empty parameter list
//! prints as `void`, cv-qualifiers follow the type they qualify
//! (`int const *`), virtual tables print as `<type> virtual table`, type
//! information as `<type> type_info node`, thunks as
//! `virtual function thunk (delta:<n>) for <symbol>`, a `bool` template
//! value as `true`/`false`, and the static wrappers as
//! `global constructors keyed to <symbol>` and
//! `global destructors keyed to <symbol>`. Two historical spellings are
//! defects rather than conventions and are not reproduced: an unnamed
//! function-pointer parameter prints as `void (*)(void)` instead of
//! ` (*)(void)`, and a member-function pointer prints as
//! `void (foo::*)(void)` instead of ` (foo::)(void)`. Three further
//! normalisations apply: the `e` ellipsis is separated by `, `, the ARM/EDG
//! parameterized-type arguments are separated by `, ` instead of `,`, and a
//! constructor of a qualified class names the last component
//! (`bar::baz::baz`), where the EDG reference prints an empty name. Array
//! `new`/`delete` print as `operator new[]`/`operator delete[]` without the
//! historical space.
//!
//! The HP aCC template spec follows the same conventions: arguments are
//! separated by `, `, the base name is decoded where the reference appends the
//! raw encoding (`3baz__XSP5` is `baz<5>`, not `3baz<5>`), and no trailing
//! comma is printed where the reference emits one for a type argument that
//! carries its own template spec (`foo<bar<6>>`, not `foo<bar<6>,>`). An `A`
//! literal argument prints `&` followed by its payload demangled as a legacy
//! symbol, or by the payload verbatim when it is not one (`&bar`).
//!
//! # Budgets
//!
//! Parsing is bounded by the shared C++ input limit and by explicit depth,
//! node and work budgets. A symbol that needs several legacy candidates is
//! parsed once per candidate, so the work budget is charged per candidate and
//! the symbol is rejected when any candidate exhausts it. Printing is bounded
//! by depth, visit and output-byte budgets. A symbol that exceeds a budget is
//! rejected, never truncated.

use super::names::role;
use crate::role::{Role, Sink};
use core::fmt::{self, Write};

use super::graph::{ChildIds, Graph, List, Pool, Text};
use super::node::{Kind, NodeRef};
use super::print_buffer::PrintBuffer;
use super::{
    Ast, BudgetKind, Dialect, MIN_WORK, ParseError, ParseErrorKind, ParseLimits, WORK_PER_BYTE,
    decode,
};
use crate::arena::NodeId;
use crate::budget::EffectiveBudget;
use crate::parse::split_clone_suffix;

/// Maximum nesting depth for recursive productions.
///
/// This is the compiled-in depth budget; a [`crate::Budget`] may lower it but
/// not raise it, because the fixed print envelope bounds the nesting a
/// retained tree may have.
pub const MAX_DEPTH: u32 = 64;
/// Maximum nodes one legacy parse may allocate.
///
/// This is the compiled-in node budget; a [`crate::Budget`] may lower or raise
/// it up to the scheme's hard ceiling.
pub const MAX_NODES: u32 = 1 << 12;

/// The `CPLUS_MARKER` characters GNU v2 accepts inside special names.
const MARKERS: [u8; 2] = *b"$.";

/// Special-name prefixes that identify an ARM, EDG or HP aCC symbol.
///
/// User code cannot define these names: an identifier starting with two
/// underscores is reserved to the implementation, and each of these prefixes is
/// the dialect's spelling of a compiler-generated entity.
const CFRONT_PREFIXES: [&str; 5] = ["__ct__", "__dt__", "__vtbl__", "__sti__", "__std__"];

/// Parameterized-type markers: ARM spells the form `__pt__`, EDG also accepts
/// `__tm__` and `__ps__`.
const CFRONT_TEMPLATE_MARKERS: [&str; 3] = ["__pt__", "__tm__", "__ps__"];

/// True when a byte string is a complete legacy C++ mangled name.
///
/// This predicate is the test-facing form of the same bounded parse.
#[cfg(test)]
pub fn is_legacy_name_bytes(symbol: &[u8]) -> bool {
    parse_if_legacy_with(symbol, super::DEFAULT_BUDGET, None).is_some()
}

/// Parse `symbol` as a complete legacy C++ name with one resolved budget.
///
/// Detection uses the AST's dialect to report the precise scheme and keeps the
/// AST for dispatch, avoiding a second parse.
pub fn parse_if_legacy_with<'a>(
    symbol: &'a [u8],
    budget: EffectiveBudget,
    pool: Option<&Pool>,
) -> Option<Ast<'a>> {
    let (name, _) = split_clone_suffix(symbol);
    if !looks_like_legacy_bytes(name) {
        return None;
    }
    let ast = parse_pooled(symbol, budget, pool).ok()?;
    (ast.dialect() != Dialect::GnuV2 || has_gnu_v2_signature(name)).then_some(ast)
}

/// True when a `__` in `symbol`, if there is one, is followed by what `g++` puts there.
///
/// The parser reads any list of types, so a C or Ada name such as `gdk__pixbuf__fill`
/// would be `gdk__pixbuf(float, int, long, long)`. But `g++` always writes `F` before the
/// parameters of a function, and a class before those of a method.
fn has_gnu_v2_signature(symbol: &[u8]) -> bool {
    // A constant that LLVM took from a C++ function, as macOS spells it.
    if symbol.starts_with(b"l___const.") {
        return false;
    }
    // An operator or a special name.
    if symbol.starts_with(b"_") {
        return true;
    }
    let separators = symbol
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair == b"__");
    // A name with `__` between words is one of another language more likely.
    let mut words = false;
    for (at, _) in separators {
        let before = at.checked_sub(1).and_then(|before| symbol.get(before));
        let rest = symbol.get(at + 2..).unwrap_or_default();
        match rest {
            [b'0'..=b'9', ..] => {
                let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
                let class = rest.get(digits..).unwrap_or_default();
                // GNAT writes `__2X`, `__2Xn` or `__2.5` after a name.
                let serial = matches!(class, [b'.', b'0'..=b'9', ..])
                    || (words
                        && class.strip_prefix(b"X").is_some_and(|nesting| {
                            nesting.iter().all(|byte| matches!(byte, b'n' | b'b'))
                        }));
                if !serial {
                    return true;
                }
            }
            [
                b'C' | b'F' | b'G' | b'H' | b'K' | b'Q' | b'S' | b'U' | b'V' | b'X',
                ..,
            ]
            | [b't', b'0'..=b'9' | b'Q', ..] => return true,
            [byte, ..] => {
                words |= byte.is_ascii_lowercase() && before.is_some_and(u8::is_ascii_alphanumeric);
            }
            [] => {}
        }
    }
    false
}

/// Cheap byte pre-filter for a legacy C++ name.
///
/// The shape test only: the input cap is enforced by the parse itself, so a
/// raised input budget reaches a symbol longer than the default cap.
pub fn looks_like_legacy_bytes(symbol: &[u8]) -> bool {
    if symbol.len() < 3 {
        return false;
    }
    if symbol.starts_with(b"_Z") || symbol.starts_with(b"?") {
        return false;
    }
    contains_bytes(symbol, b"__")
        || (symbol.starts_with(b"_") && symbol.iter().any(|byte| matches!(byte, b'$' | b'.')))
}

/// True when `haystack` contains `needle` as a byte substring.
fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// Parse a legacy C++ mangled name with one resolved budget, in memory from
/// `pool` when there is one.
///
/// [`parse_bytes`] wraps this with [`DEFAULT_BUDGET`]; a [`crate::Demangler`]
/// passes the budget it resolved for the legacy scheme. Every dimension is
/// clamped to the scheme's hard ceiling, and the four dialects share one
/// resolution because they share one default and one ceiling.
///
/// The dialect is selected by full parse: GNU v2 first, then ARM, EDG and HP
/// aCC, except that a symbol carrying a cfront special-name marker is tried as
/// ARM, EDG and HP first and falls back to GNU v2. The first dialect whose
/// parser consumes the whole symbol wins; a partial parse never selects a
/// dialect.
pub fn parse_pooled<'a>(
    symbol: &'a [u8],
    budget: EffectiveBudget,
    pool: Option<&Pool>,
) -> Result<Ast<'a>, ParseError> {
    let limits = ParseLimits::legacy(budget);
    if symbol.len() > limits.input() {
        return Err(ParseError::budget(BudgetKind::Input));
    }
    let (symbol, suffix) = split_clone_suffix(symbol);
    let candidates = if has_cfront_marker(symbol) {
        [Dialect::Arm, Dialect::Edg, Dialect::Hp, Dialect::GnuV2]
    } else {
        [Dialect::GnuV2, Dialect::Arm, Dialect::Edg, Dialect::Hp]
    };
    let mut first_error = None;
    for dialect in candidates {
        match Parser::new(symbol, dialect, limits, pool).parse_ast(suffix) {
            Ok(ast) => return Ok(ast),
            Err(error) => {
                if is_fatal(error.kind()) {
                    return Err(error);
                }
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }
    Err(first_error.unwrap_or_else(|| ParseError::new(ParseErrorKind::NotThisScheme)))
}

/// True when `symbol` carries a cfront special-name marker.
fn has_cfront_marker(symbol: &[u8]) -> bool {
    CFRONT_PREFIXES
        .iter()
        .any(|marker| symbol.starts_with(marker.as_bytes()))
        || CFRONT_TEMPLATE_MARKERS
            .iter()
            .any(|marker| contains_bytes(symbol, marker.as_bytes()))
}

/// True when `symbol` carries an EDG-only special-name marker.
fn has_edg_marker(symbol: &[u8]) -> bool {
    CFRONT_TEMPLATE_MARKERS[1..]
        .iter()
        .any(|marker| contains_bytes(symbol, marker.as_bytes()))
}

/// Recursive-descent parser over one legacy symbol.
struct Parser<'a> {
    bytes: &'a [u8],
    dialect: Dialect,
    pos: usize,
    limits: ParseLimits,
    depth: u32,
    nodes: u32,
    work: usize,
    work_limit: usize,
    /// The graph under construction. Its back-reference table holds the types
    /// remembered for `T<n>`/`N<count><n>`, in the order the demangler records
    /// them.
    graph: Graph<'a>,
    /// Non-zero inside a nested parameter list, where types are not
    /// remembered.
    forgetting: u32,
    /// Expansion visits charged by nested HP aCC literal renders.
    expanded_visits: usize,
    /// Rendered bytes charged by nested HP aCC literal renders.
    expanded_bytes: usize,
}

impl<'a> Parser<'a> {
    fn new(bytes: &'a [u8], dialect: Dialect, limits: ParseLimits, pool: Option<&Pool>) -> Self {
        // The allowance is derived from the symbol length and capped by the
        // resolved work budget, so raising the input budget alone does not
        // raise the work allowance.
        let work_limit = bytes
            .len()
            .saturating_mul(WORK_PER_BYTE)
            .saturating_add(MIN_WORK)
            .min(limits.work());
        Self {
            bytes,
            dialect,
            pos: 0,
            limits,
            depth: 0,
            nodes: 0,
            work: 0,
            work_limit,
            graph: Graph::new(bytes, pool),
            forgetting: 0,
            expanded_visits: 0,
            expanded_bytes: 0,
        }
    }

    /// True for the cfront-derived dialects (ARM, EDG and HP aCC).
    const fn is_cfront(&self) -> bool {
        matches!(self.dialect, Dialect::Arm | Dialect::Edg | Dialect::Hp)
    }

    /// True for the HP aCC dialect.
    const fn is_hp(&self) -> bool {
        matches!(self.dialect, Dialect::Hp)
    }

    // -- parser plumbing ---------------------------------------------------

    const fn error(&self, kind: ParseErrorKind) -> ParseError {
        ParseError::at(kind, self.pos)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn at(&self, index: usize) -> Option<u8> {
        self.bytes.get(index).copied()
    }

    fn starts_at(&self, index: usize, text: &[u8]) -> bool {
        self.bytes
            .get(index..)
            .is_some_and(|rest| rest.starts_with(text))
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), ParseError> {
        if self.eat(byte) {
            Ok(())
        } else if self.peek().is_none() {
            Err(self.error(ParseErrorKind::UnexpectedEnd))
        } else {
            Err(self.error(ParseErrorKind::Invalid))
        }
    }

    fn eat_marker(&mut self) -> bool {
        match self.peek() {
            Some(byte) if MARKERS.contains(&byte) => {
                self.pos += 1;
                true
            }
            _ => false,
        }
    }

    const fn tick(&mut self) -> Result<(), ParseError> {
        self.work += 1;
        if self.work > self.work_limit {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::Work)));
        }
        Ok(())
    }

    fn enter(&mut self) -> Result<(), ParseError> {
        self.tick()?;
        if self.depth >= self.limits.depth() {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::ParseDepth)));
        }
        self.depth += 1;
        Ok(())
    }

    const fn leave(&mut self) {
        self.depth -= 1;
    }

    fn make(
        &mut self,
        kind: Kind,
        text: Option<Text<'_>>,
        start: usize,
        children: impl ChildIds,
    ) -> Result<NodeId, ParseError> {
        self.nodes = self
            .nodes
            .checked_add(1)
            .ok_or_else(|| self.error(ParseErrorKind::Budget(BudgetKind::Nodes)))?;
        if self.nodes > self.limits.nodes() {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::Nodes)));
        }
        let end = self.pos;
        let span = if start <= end && end <= self.bytes.len() {
            u32::try_from(start)
                .ok()
                .zip(u32::try_from(end).ok())
                .map(|(start, end)| start..end)
        } else {
            None
        };
        Ok(self.graph.push(kind, text, span, children, false))
    }

    fn make_parameter(&mut self, ty: NodeId) -> Result<NodeId, ParseError> {
        let span = self.graph.node(ty).span();
        let start = span.map_or(self.pos, |range| range.start as usize);
        self.make(Kind::Parameter, None, start, [ty])
    }

    /// Consume the run of bytes that are all in `codes`.
    fn eat_codes(&mut self, codes: &[u8]) -> &'a [u8] {
        let rest = self.bytes.get(self.pos..).unwrap_or_default();
        let length = rest.iter().take_while(|byte| codes.contains(byte)).count();
        self.pos += length;
        &rest[..length]
    }

    /// Remember a type for back-references, unless a nested parameter list
    /// turned remembering off.
    fn remember(&mut self, node: NodeId) {
        if self.forgetting == 0 {
            self.graph.backrefs().push(node);
        }
    }

    // -- entry points ------------------------------------------------------

    fn parse_ast(mut self, suffix: &str) -> Result<Ast<'a>, ParseError> {
        let root = self.parse_root(suffix)?;
        Ok(Ast::from_graph(self.dialect, self.graph, root))
    }

    /// Parse the whole input into its root [`Kind::Encoding`] node, with the
    /// clone suffix that followed it, if any.
    fn parse_root(&mut self, suffix: &str) -> Result<NodeId, ParseError> {
        let mut shape = self.parse_symbol(0)?;
        if self.pos != self.bytes.len() {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        if !suffix.is_empty() {
            shape = self.make(Kind::DotSuffix, Some(Text::Plain(suffix)), 0, [shape])?;
        }
        self.make(Kind::Encoding, None, 0, [shape])
    }

    /// Parse one legacy entity starting at `start` and return its shape node.
    fn parse_symbol(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_symbol_inner(start);
        self.leave();
        result
    }

    fn parse_symbol_inner(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.tick()?;
        self.pos = start;
        if self.is_cfront() {
            if self.dialect == Dialect::Arm && has_edg_marker(&self.bytes[start..]) {
                // `__tm__`/`__ps__` are the EDG spellings of the
                // parameterized-type form; ARM declines the name so that the
                // EDG candidate can read it.
                return Err(self.error(ParseErrorKind::Unsupported));
            }
            if let Some(shape) = self.parse_cfront_special(start)? {
                return Ok(shape);
            }
            return self.parse_split(start);
        }
        if let Some(shape) = self.parse_special(start)? {
            return Ok(shape);
        }
        // The constructor form spells no name: `__<class>` is the constructor
        // of `<class>`, and `__H...` is the unsupported member-template form.
        // ARM and EDG spell constructors `__ct__<class>`, so this form is GNU
        // v2 only.
        if self.starts_at(start, b"__") {
            match self.at(start + 2) {
                Some(b'H') => return Err(self.error(ParseErrorKind::Unsupported)),
                Some(b'0'..=b'9' | b'Q' | b't' | b'K') => {
                    self.pos = start + 2;
                    return self.parse_entity(start, None, true, false);
                }
                _ => {}
            }
        }
        self.parse_split(start)
    }

    /// Try every `__` split point; the first one that parses the whole
    /// symbol wins.
    ///
    /// ARM and EDG encode a unique separator, so their front ends read only
    /// the first split point, as the reference demangler does. GNU v2 has no
    /// such guarantee (`a__b__c`), so it tries them all. Every attempt charges
    /// the one work counter of this parse, so the work budget bounds the
    /// total, however many split points the symbol has.
    fn parse_split(&mut self, start: usize) -> Result<NodeId, ParseError> {
        let bytes = self.bytes;
        let limit = if self.is_cfront() { 1 } else { usize::MAX };
        let mut first_error = None;
        for split in split_positions(&bytes[start..], start).take(limit) {
            self.pos = start;
            self.graph.backrefs().clear();
            self.forgetting = 0;
            let attempt = (|| {
                let mut name = self.parse_name_part(start, split)?;
                self.pos = split + 2;
                if self.is_hp() && self.peek() == Some(b'X') {
                    name = Some(self.parse_hp_template_name(start, split)?);
                }
                let shape = self.parse_entity(start, name, false, false)?;
                if self.pos != self.bytes.len() {
                    return Err(self.error(ParseErrorKind::Invalid));
                }
                Ok(shape)
            })();
            match attempt {
                Ok(shape) => return Ok(shape),
                Err(error) => {
                    if is_fatal(error.kind()) {
                        return Err(error);
                    }
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }
        Err(first_error.unwrap_or_else(|| ParseError::at(ParseErrorKind::NotThisScheme, start)))
    }

    // -- special names -----------------------------------------------------

    /// Parse a GNU v2 special name, or return `None` when `start` does not
    /// begin one.
    fn parse_special(&mut self, start: usize) -> Result<Option<NodeId>, ParseError> {
        if self.starts_at(start, b"__vt_")
            || self.starts_at(start, b"_vt$")
            || self.starts_at(start, b"_vt.")
        {
            let prefix = if self.starts_at(start, b"__vt_") {
                5
            } else {
                4
            };
            self.pos = start + prefix;
            let target = self.parse_dotted_name(start)?;
            return Ok(Some(self.make(Kind::VTable, None, start, [target])?));
        }
        if self.starts_at(start, b"__ti") || self.starts_at(start, b"__tf") {
            let function = self.at(start + 3) == Some(b'f');
            self.pos = start + 4;
            let target = self.parse_type()?;
            let text = function.then_some(Text::Plain("function"));
            return Ok(Some(self.make(Kind::TypeInfo, text, start, [target])?));
        }
        if self.starts_at(start, b"__thunk_") {
            self.pos = start + 8;
            let delta = self.parse_count()?;
            self.expect(b'_')?;
            let shape = self.parse_symbol(self.pos)?;
            return Ok(Some(self.make(
                Kind::Thunk,
                Some(Text::Format(format_args!("-{delta}"))),
                start,
                [shape],
            )?));
        }
        let global_marker = self.at(start + 8);
        let global_kind = self.at(start + 9);
        if self.starts_at(start, b"_GLOBAL_")
            && matches!(global_marker, Some(b'$' | b'.'))
            && matches!(global_kind, Some(b'I' | b'D'))
            && self.at(start + 10) == global_marker
        {
            // Linker bookkeeping for file-scope constructors and destructors.
            // The payload is a complete legacy symbol, so it is parsed as one.
            let text = if global_kind == Some(b'I') {
                Text::Plain("constructors")
            } else {
                Text::Plain("destructors")
            };
            self.pos = start + 11;
            let shape = self.parse_symbol(self.pos)?;
            if self.pos != self.bytes.len() {
                return Err(self.error(ParseErrorKind::Invalid));
            }
            return Ok(Some(self.make(
                Kind::LegacySpecial,
                Some(text),
                start,
                [shape],
            )?));
        }
        if let Some(shape) = self.parse_destructor(start)? {
            return Ok(Some(shape));
        }
        self.parse_static_data_member(start)
    }

    /// `_<marker>_<name>`: a destructor.
    fn parse_destructor(&mut self, start: usize) -> Result<Option<NodeId>, ParseError> {
        let Some(marker) = self.at(start + 1) else {
            return Ok(None);
        };
        if self.at(start) != Some(b'_')
            || !MARKERS.contains(&marker)
            || self.at(start + 2) != Some(b'_')
        {
            return Ok(None);
        }
        self.pos = start + 3;
        Ok(Some(self.parse_entity(start, None, false, true)?))
    }

    /// `_<name><marker><variable>`: a static data member.
    fn parse_static_data_member(&mut self, start: usize) -> Result<Option<NodeId>, ParseError> {
        if self.at(start) != Some(b'_') {
            return Ok(None);
        }
        let Some(kind) = self.at(start + 1) else {
            return Ok(None);
        };
        if !(kind.is_ascii_digit() || matches!(kind, b'Q' | b't' | b'K')) {
            return Ok(None);
        }
        if !self.bytes[start..]
            .iter()
            .any(|byte| MARKERS.contains(byte))
        {
            return Ok(None);
        }
        self.pos = start + 1;
        let class = match self.peek() {
            Some(b'Q') => self.parse_qualified_name()?,
            Some(b't') => self.parse_template()?,
            _ => self.parse_class_name()?,
        };
        if !self.eat_marker() {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        let variable_start = self.pos;
        let variable = &self.bytes[variable_start..];
        if variable.is_empty() {
            return Err(self.error(ParseErrorKind::UnexpectedEnd));
        }
        self.pos = self.bytes.len();
        let leaf = self.make(
            Kind::Identifier,
            Some(Text::Bytes(variable)),
            variable_start,
            [],
        )?;
        let name = self.make(Kind::NestedName, None, start + 1, [class, leaf])?;
        Ok(Some(self.make(Kind::Data, None, start, [name])?))
    }

    /// Parse a `<marker>`-separated name, as used by the virtual table form.
    fn parse_dotted_name(&mut self, start: usize) -> Result<NodeId, ParseError> {
        let mut components = List::new();
        loop {
            if self.peek() == Some(b'_') {
                self.pos += 1;
            }
            let component = match self.peek() {
                Some(b'Q') => self.parse_qualified_name()?,
                Some(b't') => self.parse_template()?,
                Some(byte) if byte.is_ascii_digit() => self.parse_class_name()?,
                _ => self.parse_raw_name()?,
            };
            self.graph.append(&mut components, component);
            if self.pos == self.bytes.len() {
                break;
            }
            if !self.eat_marker() {
                return Err(self.error(ParseErrorKind::Invalid));
            }
        }
        self.nest(start, components)
    }

    /// Parse a run of literal name bytes.
    fn parse_raw_name(&mut self) -> Result<NodeId, ParseError> {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if MARKERS.contains(&byte) || byte == b'_' && self.at(self.pos + 1) == Some(b'_') {
                break;
            }
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        let text = &self.bytes[start..self.pos];
        let ident = self.make(Kind::Identifier, Some(Text::Bytes(text)), start, [])?;
        self.make(Kind::UnqualifiedName, None, start, [ident])
    }

    // -- ARM/EDG special names ---------------------------------------------

    /// Parse an ARM or EDG special name, or return `None` when `start` does
    /// not begin one.
    fn parse_cfront_special(&mut self, start: usize) -> Result<Option<NodeId>, ParseError> {
        if self.starts_at(start, b"__ct__") || self.starts_at(start, b"__dt__") {
            let destructor = self.at(start + 2) == Some(b'd');
            self.pos = start + 6;
            return Ok(Some(self.parse_entity(start, None, true, destructor)?));
        }
        if self.starts_at(start, b"__vtbl__") {
            return Ok(Some(self.parse_cfront_vtable(start)?));
        }
        if let Some(wrapper) = self.cfront_wrapper(start) {
            return Ok(Some(self.parse_cfront_wrapper(start, wrapper)?));
        }
        self.parse_parameterized_type(start)
    }

    /// The wrapper name for a `__sti__`/`__std__` static initialiser or
    /// destructor, if `start` begins one.
    fn cfront_wrapper(&self, start: usize) -> Option<&'static str> {
        if self.starts_at(start, b"__sti__") {
            Some("constructors")
        } else if self.starts_at(start, b"__std__") {
            Some("destructors")
        } else {
            None
        }
    }

    /// `__vtbl__<class>[__<class>...]`: a virtual table.
    ///
    /// Components are length-prefixed class names in innermost-first order, so
    /// `__vtbl__3foo__3bar` is the table of `bar::foo`.
    fn parse_cfront_vtable(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.pos = start + 8;
        let mut components = List::new();
        loop {
            let component = self.parse_class_name()?;
            self.graph.prepend(&mut components, component);
            if self.pos == self.bytes.len() {
                break;
            }
            if !self.starts_at(self.pos, b"__") {
                return Err(self.error(ParseErrorKind::Invalid));
            }
            self.pos += 2;
        }
        let name = self.nest(start, components)?;
        self.make(Kind::VTable, None, start, [name])
    }

    /// `__sti__<name>` / `__std__<name>`: a static initialiser or destructor.
    ///
    /// The payload is a legacy symbol when it carries a `__` separator
    /// (`__sti__bar__Fv`), otherwise one name production that runs to the end
    /// of the symbol (`__sti__foo`, `__sti__Q23foo3bar`). The reference
    /// demangler appends an undecodable payload verbatim; that fallback is not
    /// reproduced.
    fn parse_cfront_wrapper(
        &mut self,
        start: usize,
        wrapper: &'static str,
    ) -> Result<NodeId, ParseError> {
        let payload = start + 7;
        if payload >= self.bytes.len() {
            return Err(self.error(ParseErrorKind::UnexpectedEnd));
        }
        let has_separator = self.bytes[payload..].windows(2).any(|pair| pair == b"__");
        let shape = if has_separator {
            self.parse_symbol(payload)?
        } else {
            let name = self.parse_encoded_name(payload, self.bytes.len())?;
            self.make(Kind::Data, None, payload, [name])?
        };
        self.make(
            Kind::LegacySpecial,
            Some(Text::Plain(wrapper)),
            start,
            [shape],
        )
    }

    /// `<name>__pt__<count>_<args>`: an ARM or EDG parameterized type.
    ///
    /// `count` is the byte length of the `_`-introduced argument list, so the
    /// arguments always run to the end of the symbol. `name` is the template
    /// base: a qualified name, a template-id, a length-prefixed class name or
    /// a plain name.
    fn parse_parameterized_type(&mut self, start: usize) -> Result<Option<NodeId>, ParseError> {
        let markers: &[&str] = match self.dialect {
            Dialect::Arm => &CFRONT_TEMPLATE_MARKERS[..1],
            // HP aCC reads the `X` template spec instead, and the reference
            // demangler rejects the parameterized-type form in HP mode.
            Dialect::Hp => &[],
            _ => &CFRONT_TEMPLATE_MARKERS,
        };
        let anchor = markers
            .iter()
            .filter_map(|marker| {
                self.bytes[start..]
                    .windows(marker.len())
                    .position(|window| window == marker.as_bytes())
                    .map(|offset| start + offset)
            })
            .min();
        let Some(anchor) = anchor else {
            return Ok(None);
        };
        if anchor == start {
            return Err(self.error(ParseErrorKind::Unsupported));
        }
        let base = self.parse_encoded_name(start, anchor)?;
        self.pos = anchor + 6;
        let length = self.parse_count()?;
        let args_start = self.pos;
        if length == 0 || self.bytes.len() - args_start != length {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        self.expect(b'_')?;
        let mut arguments = List::new();
        while self.pos < self.bytes.len() {
            let before = self.pos;
            let item = self.parse_type()?;
            self.graph.append(&mut arguments, item);
            if self.pos == before {
                return Err(self.error(ParseErrorKind::Invalid));
            }
        }
        let arguments = self.make(Kind::TemplateArgs, None, args_start, arguments)?;
        let name = self.make(Kind::Name, None, start, [base, arguments])?;
        Ok(Some(self.make(Kind::Data, None, start, [name])?))
    }

    // -- HP aCC template specs ---------------------------------------------

    /// Decode the name part `start..split` and attach its HP aCC template spec.
    ///
    /// The spec belongs to the name, so the name part is decoded as one name
    /// production (`3baz__XSP5` is `baz<5>`) before the arguments are attached.
    fn parse_hp_template_name(&mut self, start: usize, split: usize) -> Result<NodeId, ParseError> {
        let base = self.parse_encoded_name(start, split)?;
        self.pos = split + 2;
        let arguments = self.parse_hp_template_args()?;
        self.make(Kind::Name, None, start, [base, arguments])
    }

    /// `X<argument>*`: an HP aCC template spec.
    ///
    /// The argument list ends at the first byte that does not start an
    /// argument, so it runs to the end of the symbol, to the `_` that
    /// separates it from a following `F`-marked argument list, or to a byte
    /// the caller continues with. A terminating `_` is consumed.
    fn parse_hp_template_args(&mut self) -> Result<NodeId, ParseError> {
        self.expect(b'X')?;
        let args_start = self.pos;
        let mut arguments = List::new();
        loop {
            self.tick()?;
            match self.peek() {
                Some(b'T') => {
                    self.pos += 1;
                    let item = self.parse_type()?;
                    self.graph.append(&mut arguments, item);
                }
                Some(b'S' | b'U') => {
                    let item = self.parse_hp_integral_value()?;
                    self.graph.append(&mut arguments, item);
                }
                Some(b'A') => {
                    let item = self.parse_hp_literal()?;
                    self.graph.append(&mut arguments, item);
                }
                _ => break,
            }
        }
        let arguments = self.make(Kind::TemplateArgs, None, args_start, arguments)?;
        if self.peek() == Some(b'_') {
            self.pos += 1;
        }
        Ok(arguments)
    }

    /// `S`/`U` `P`/`N`/`M` `<digits>`: an HP aCC integral template argument.
    ///
    /// `S` is a signed value and `U` an unsigned one, printed with a trailing
    /// `U`. `P` prefixes a non-negative value, `N` a negated one and `M` is the
    /// special spelling of `-2147483648`, which prints without the `U` suffix.
    /// The digits are copied verbatim, as the reference demangler copies them.
    fn parse_hp_integral_value(&mut self) -> Result<NodeId, ParseError> {
        let start = self.pos;
        let unsigned = self.peek() == Some(b'U');
        self.pos += 1;
        let (sign, digits, suffix) = match self.peek() {
            Some(b'M') => {
                self.pos += 1;
                ("-", &b"2147483648"[..], "")
            }
            Some(sign @ (b'P' | b'N')) => {
                self.pos += 1;
                let digits_start = self.pos;
                while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    self.pos += 1;
                }
                if self.pos == digits_start {
                    return Err(self.error(ParseErrorKind::Invalid));
                }
                (
                    if sign == b'N' { "-" } else { "" },
                    &self.bytes[digits_start..self.pos],
                    if unsigned { "U" } else { "" },
                )
            }
            _ => return Err(self.error(ParseErrorKind::Invalid)),
        };
        let digits = decode(digits);
        let text = Text::Join([sign, &digits, suffix, ""]);
        self.make(Kind::Literal, Some(text), start, [])
    }

    /// `A<count><payload>`: an HP aCC named-literal template argument.
    ///
    /// The payload is an array or function name, so the argument prints `&`
    /// followed by the payload demangled as a legacy symbol when it is one, and
    /// by the payload verbatim when it is not. The reference demangler makes the
    /// same choice.
    fn parse_hp_literal(&mut self) -> Result<NodeId, ParseError> {
        let start = self.pos;
        self.expect(b'A')?;
        let length = self.parse_count()?;
        if length == 0 {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        let payload_start = self.pos;
        let payload_end = payload_start
            .checked_add(length)
            .ok_or_else(|| self.error(ParseErrorKind::Invalid))?;
        let Some(payload) = self.bytes.get(payload_start..payload_end) else {
            return Err(self.error(ParseErrorKind::Invalid));
        };
        self.pos = payload_end;
        self.make_hp_literal(payload, start)
    }

    /// The node of an `A` literal argument, whose text is `&` and the payload.
    ///
    /// A payload that parses as a legacy symbol is rendered at parse time. The
    /// nested parse is one more nesting level of this parse and shares its
    /// work and node counters, and the render is charged to this parse's
    /// expansion visit and byte budgets, so nested literals cannot escape the
    /// limits the caller configured. A budget failure rejects the whole
    /// symbol; a payload that is not a symbol prints verbatim.
    fn make_hp_literal(&mut self, payload: &'a [u8], start: usize) -> Result<NodeId, ParseError> {
        self.enter()?;
        let mut nested = Parser::new(payload, self.dialect, self.limits, None);
        nested.depth = self.depth;
        nested.work = self.work;
        nested.work_limit = self.work_limit;
        nested.nodes = self.nodes;
        nested.expanded_visits = self.expanded_visits;
        nested.expanded_bytes = self.expanded_bytes;
        let parsed = nested.parse_root("");
        self.work = nested.work;
        self.nodes = nested.nodes;
        self.expanded_visits = nested.expanded_visits;
        self.expanded_bytes = nested.expanded_bytes;
        self.leave();
        match parsed {
            Ok(root) => {
                let ast = Ast::from_graph(self.dialect, nested.graph, root);
                self.charge_expansion(&ast)?;
                if !ast.renders() {
                    return self.hp_verbatim_literal(payload, start);
                }
                self.make(
                    Kind::Literal,
                    Some(Text::Format(format_args!("&{ast}"))),
                    start,
                    [],
                )
            }
            Err(error) if is_fatal(error.kind()) => Err(self.error(error.kind())),
            Err(_) => self.hp_verbatim_literal(payload, start),
        }
    }

    /// An `A` literal argument whose payload is not a symbol.
    fn hp_verbatim_literal(&mut self, payload: &[u8], start: usize) -> Result<NodeId, ParseError> {
        let payload = decode(payload);
        let text = Text::Join(["&", &payload, "", ""]);
        self.make(Kind::Literal, Some(text), start, [])
    }

    /// Charge one parse-time render of a nested `ast` to the expansion
    /// budgets, and reject a tree the printer could not render safely.
    fn charge_expansion(&mut self, ast: &Ast<'a>) -> Result<(), ParseError> {
        if !ast.printer_depth_ok() {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::ParseDepth)));
        }
        self.expanded_visits = self.expanded_visits.saturating_add(ast.expanded_visits());
        if self.expanded_visits > self.limits.expansion_visits() {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::ExpansionVisits)));
        }
        self.expanded_bytes = self.expanded_bytes.saturating_add(ast.expanded_bytes());
        if self.expanded_bytes > self.limits.expansion_bytes() {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::ExpansionBytes)));
        }
        Ok(())
    }

    /// Skip an HP aCC alternate entry point suffix (`_<digits>`).
    ///
    /// The suffix names an alternate entry point of the function and is dropped,
    /// as the reference demangler drops it. An underscore with no digits is
    /// accepted, again as the reference accepts it.
    fn skip_hp_alternate_entry(&mut self) {
        while self.peek() == Some(b'_') {
            self.pos += 1;
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.pos += 1;
            }
        }
    }

    /// Parse one name production that spans exactly `start..end`.
    ///
    /// Used for the template base before a parameterized-type marker, for the
    /// template base of an HP aCC template spec and for a `__sti__`/`__std__`
    /// payload that carries no `__` separator.
    fn parse_encoded_name(&mut self, start: usize, end: usize) -> Result<NodeId, ParseError> {
        self.pos = start;
        let base = match self.peek() {
            Some(b'Q') => self.parse_qualified_name()?,
            Some(b't') => self.parse_template()?,
            Some(byte) if byte.is_ascii_digit() => self.parse_class_name()?,
            _ => self
                .parse_name_part(start, end)?
                .ok_or_else(|| self.error(ParseErrorKind::Unsupported))?,
        };
        if self.pos != end {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        Ok(base)
    }

    // -- names -------------------------------------------------------------

    /// Parse the name part of a `__`-separated legacy name.
    fn parse_name_part(&mut self, start: usize, end: usize) -> Result<Option<NodeId>, ParseError> {
        if end <= start {
            return Ok(None);
        }
        let text = &self.bytes[start..end];
        if has_blank(text) {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        if let Some(spelling) = operator_spelling_from_name(text) {
            self.pos = end;
            let operator = self.make(Kind::OperatorName, Some(Text::Plain(spelling)), start, [])?;
            return Ok(Some(self.make(
                Kind::UnqualifiedName,
                None,
                start,
                [operator],
            )?));
        }
        if let Some(offset) = conversion_operator_offset(text) {
            self.pos = start + offset;
            let target = self.parse_type()?;
            if self.pos != end {
                return Err(self.error(ParseErrorKind::Invalid));
            }
            let operator = self.make(
                Kind::OperatorName,
                Some(Text::Plain("operator")),
                start,
                [target],
            )?;
            return Ok(Some(self.make(
                Kind::UnqualifiedName,
                None,
                start,
                [operator],
            )?));
        }
        self.pos = end;
        let ident = self.make(Kind::Identifier, Some(Text::Bytes(text)), start, [])?;
        Ok(Some(self.make(
            Kind::UnqualifiedName,
            None,
            start,
            [ident],
        )?))
    }

    /// Parse the signature of one entity and combine it with its name.
    fn parse_entity(
        &mut self,
        start: usize,
        name_part: Option<NodeId>,
        constructor: bool,
        destructor: bool,
    ) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_entity_inner(start, name_part, constructor, destructor);
        self.leave();
        result
    }

    fn parse_entity_inner(
        &mut self,
        start: usize,
        name_part: Option<NodeId>,
        constructor: bool,
        destructor: bool,
    ) -> Result<NodeId, ParseError> {
        let modifiers = Modifiers(self.eat_codes(b"SCVu"));
        let component_start = self.peek();
        let component = match component_start {
            Some(b'K' | b'H' | b'B') => return Err(self.error(ParseErrorKind::Unsupported)),
            Some(b'_') => return Err(self.error(ParseErrorKind::Invalid)),
            Some(b'Q') => Some(self.parse_qualified_name()?),
            Some(b't') => Some(self.parse_template()?),
            Some(b'0'..=b'9') => Some(self.parse_class_name()?),
            _ => None,
        };
        if let Some(component) = component {
            self.remember(component);
        }
        // ARM and EDG encode the argument list with `F`, but a template
        // component implies one for both dialects, and EDG also implies one
        // after a length-prefixed class name. A qualified name never implies
        // one, so `bar__Q23foo3baz` names a data object in both dialects.
        let implicit_args = match component_start {
            Some(b't') => true,
            Some(byte) if byte.is_ascii_digit() => self.dialect == Dialect::Edg,
            _ => false,
        };
        let has_args = self.peek() == Some(b'F');
        if has_args {
            self.pos += 1;
            if self.is_cfront() {
                // ARM and EDG number argument back-references from one and
                // only count the types encoded after the `F` marker.
                self.graph.backrefs().clear();
            }
        } else if self.is_cfront() && !implicit_args {
            // Without an argument list the symbol names a data object.
            if self.is_hp() {
                self.skip_hp_alternate_entry();
            }
            let name = self.combine_name(start, component, name_part, constructor, destructor)?;
            return self.make(Kind::Data, modifiers.text(), start, [name]);
        }
        let parameters = self.parse_args()?;
        if has_args && self.dialect == Dialect::Edg && self.peek() == Some(b'_') {
            // EDG appends the return type after the argument list. The legacy
            // printers drop it, as the reference demangler does, so it is
            // parsed only to check that it is well formed.
            self.pos += 1;
            if self.pos < self.bytes.len() {
                let _return_type = self.parse_type()?;
            }
        }
        if self.is_hp() {
            self.skip_hp_alternate_entry();
        }
        let name = self.combine_name(start, component, name_part, constructor, destructor)?;
        self.make(Kind::Function, modifiers.text(), start, [name, parameters])
    }

    /// Combine the qualified prefix, the spelled name and a constructor or
    /// destructor marker into one name node.
    fn combine_name(
        &mut self,
        start: usize,
        component: Option<NodeId>,
        name_part: Option<NodeId>,
        constructor: bool,
        destructor: bool,
    ) -> Result<NodeId, ParseError> {
        if constructor || destructor {
            let Some(class) = component else {
                return Err(self.error(ParseErrorKind::Unsupported));
            };
            let code = if destructor { "D1" } else { "C1" };
            let leaf = self.make(Kind::CtorDtorName, Some(Text::Plain(code)), start, [])?;
            let leaf = self.make(Kind::UnqualifiedName, None, start, [leaf])?;
            return self.make(Kind::NestedName, None, start, [class, leaf]);
        }
        match (component, name_part) {
            (Some(prefix), Some(leaf)) => self.make(Kind::NestedName, None, start, [prefix, leaf]),
            (None, Some(leaf)) => Ok(leaf),
            _ => Err(self.error(ParseErrorKind::Unsupported)),
        }
    }

    /// Fold name components into a left-nested qualified name.
    fn nest(&mut self, start: usize, mut components: List) -> Result<NodeId, ParseError> {
        let Some(mut name) = self.graph.pop_first(&mut components) else {
            return Err(self.error(ParseErrorKind::UnexpectedEnd));
        };
        while let Some(component) = self.graph.pop_first(&mut components) {
            name = self.make(Kind::NestedName, None, start, [name, component])?;
        }
        Ok(name)
    }

    /// Parse a `<length><characters>` source name.
    fn parse_class_name(&mut self) -> Result<NodeId, ParseError> {
        let start = self.pos;
        let length = self.parse_count()?;
        if length == 0 {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        let text_start = self.pos;
        let text_end = text_start
            .checked_add(length)
            .ok_or_else(|| self.error(ParseErrorKind::Invalid))?;
        let Some(text) = self.bytes.get(text_start..text_end) else {
            return Err(self.error(ParseErrorKind::Invalid));
        };
        self.pos = text_end;
        let ident = self.make(Kind::Identifier, Some(Text::Bytes(text)), text_start, [])?;
        let name = self.make(Kind::UnqualifiedName, None, start, [ident])?;
        if self.is_hp() && self.peek() == Some(b'X') {
            // An HP aCC template spec may follow any length-prefixed class
            // name, so `3barXSP6` is `bar<6>`.
            let arguments = self.parse_hp_template_args()?;
            return self.make(Kind::Name, None, start, [name, arguments]);
        }
        Ok(name)
    }

    /// Parse a `Q<n>_` qualified name.
    fn parse_qualified_name(&mut self) -> Result<NodeId, ParseError> {
        let start = self.pos;
        self.expect(b'Q')?;
        let count = match self.peek() {
            Some(b'_') => {
                self.pos += 1;
                let count = self.parse_count()?;
                self.expect(b'_')?;
                count
            }
            Some(digit @ b'1'..=b'9') => {
                self.pos += 1;
                if self.peek() == Some(b'_') {
                    self.pos += 1;
                }
                usize::from(digit - b'0')
            }
            _ => return Err(self.error(ParseErrorKind::Invalid)),
        };
        let mut components = List::new();
        for _ in 0..count {
            if self.peek() == Some(b'_') {
                self.pos += 1;
            }
            let component = match self.peek() {
                Some(b't') => self.parse_template()?,
                _ => self.parse_type()?,
            };
            self.graph.append(&mut components, component);
        }
        self.nest(start, components)
    }

    /// Parse a `t<length><name><count><argument>*` template-id.
    fn parse_template(&mut self) -> Result<NodeId, ParseError> {
        let start = self.pos;
        self.expect(b't')?;
        if self.peek() == Some(b'z') {
            // A template template parameter argument.
            return Err(self.error(ParseErrorKind::Unsupported));
        }
        let length = self.parse_count()?;
        if length == 0 {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        let text_start = self.pos;
        let text_end = text_start
            .checked_add(length)
            .ok_or_else(|| self.error(ParseErrorKind::Invalid))?;
        let Some(text) = self.bytes.get(text_start..text_end) else {
            return Err(self.error(ParseErrorKind::Invalid));
        };
        self.pos = text_end;
        let ident = self.make(Kind::Identifier, Some(Text::Bytes(text)), text_start, [])?;
        let base = self.make(Kind::UnqualifiedName, None, start, [ident])?;
        let arguments_start = self.pos;
        let count = self.parse_get_count()?;
        let mut arguments = List::new();
        for _ in 0..count {
            match self.peek() {
                Some(b'Z') => {
                    self.pos += 1;
                    let item = self.parse_type()?;
                    self.graph.append(&mut arguments, item);
                }
                Some(b'z') => return Err(self.error(ParseErrorKind::Unsupported)),
                _ => {
                    let element_start = self.pos;
                    let ty = self.parse_type()?;
                    let value = self.parse_integral_value()?;
                    let literal =
                        self.make(Kind::Literal, Some(Text::Bytes(value)), element_start, [ty])?;
                    self.graph.append(&mut arguments, literal);
                }
            }
        }
        let arguments = self.make(Kind::TemplateArgs, None, arguments_start, arguments)?;
        self.make(Kind::Name, None, start, [base, arguments])
    }

    /// Parse the value of an integral template argument.
    fn parse_integral_value(&mut self) -> Result<&'a [u8], ParseError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == digits_start {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        Ok(&self.bytes[start..self.pos])
    }

    // -- types -------------------------------------------------------------

    fn parse_type(&mut self) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_type_inner();
        self.leave();
        result
    }

    /// Parse the optional `_<return type>` suffix of a function type.
    ///
    /// GNU v2 spells a function type as `F<arguments>[_<return type>]`. The
    /// historical demangler accepts a missing suffix and prints `void`; when
    /// the suffix is present but empty (a trailing `_`) it also prints `void`.
    fn parse_function_return_type(&mut self) -> Result<Option<NodeId>, ParseError> {
        if self.eat(b'_') {
            self.parse_return_type()
        } else {
            Ok(None)
        }
    }

    /// Parse a return type after the `_` separator has been consumed.
    fn parse_return_type(&mut self) -> Result<Option<NodeId>, ParseError> {
        self.tick()?;
        if self.pos == self.bytes.len() || self.peek() == Some(b'_') {
            return Ok(None);
        }
        self.parse_type().map(Some)
    }

    fn parse_type_inner(&mut self) -> Result<NodeId, ParseError> {
        let start = self.pos;
        match self.peek() {
            None => Err(self.error(ParseErrorKind::UnexpectedEnd)),
            Some(b'P' | b'p') => {
                self.pos += 1;
                let inner = self.parse_type()?;
                self.make(Kind::PointerType, None, start, [inner])
            }
            Some(b'R') => {
                self.pos += 1;
                let inner = self.parse_type()?;
                self.make(Kind::ReferenceType, None, start, [inner])
            }
            Some(b'O') => {
                self.pos += 1;
                let inner = self.parse_type()?;
                self.make(Kind::RvalueReferenceType, None, start, [inner])
            }
            Some(b'A') => {
                self.pos += 1;
                let dimension = if self.peek() == Some(b'_') {
                    None
                } else {
                    Some(Text::Bytes(self.parse_integral_value()?))
                };
                self.expect(b'_')?;
                let inner = self.parse_type()?;
                self.make(Kind::ArrayType, dimension, start, [inner])
            }
            Some(b'F') => {
                self.pos += 1;
                self.forgetting += 1;
                let parameters = self.parse_args();
                self.forgetting -= 1;
                let parameters = parameters?;
                let return_type = self.parse_function_return_type()?;
                let mut children = self.graph.list([parameters]);
                if let Some(return_type) = return_type {
                    self.graph.append(&mut children, return_type);
                }
                self.make(Kind::FunctionType, None, start, children)
            }
            Some(b'M') => {
                self.pos += 1;
                let class = match self.peek() {
                    Some(b'Q') => self.parse_qualified_name()?,
                    Some(b't') => self.parse_template()?,
                    Some(byte) if byte.is_ascii_digit() => self.parse_class_name()?,
                    _ => return Err(self.error(ParseErrorKind::Unsupported)),
                };
                let qualifiers = Qualifiers(self.eat_codes(b"CVu"));
                let function_start = self.pos;
                self.expect(b'F')?;
                self.forgetting += 1;
                let parameters = self.parse_args();
                self.forgetting -= 1;
                let parameters = parameters?;
                self.expect(b'_')?;
                let return_type = self.parse_return_type()?;
                let mut children = self.graph.list([parameters]);
                if let Some(return_type) = return_type {
                    self.graph.append(&mut children, return_type);
                }
                let text = qualifiers.text();
                let function = self.make(Kind::FunctionType, text, function_start, children)?;
                self.make(Kind::MemberPointerType, None, start, [class, function])
            }
            Some(b'T') => self.parse_backref(),
            Some(b'C' | b'V' | b'u') if self.qualifier_precedes_builtin() => self.parse_fund_type(),
            Some(b'C' | b'V' | b'u') => {
                let qualifier = match self.peek() {
                    Some(b'C') => "const",
                    Some(b'V') => "volatile",
                    _ => "__restrict",
                };
                self.pos += 1;
                let inner = self.parse_type()?;
                self.make(
                    Kind::QualifiedType,
                    Some(Text::Plain(qualifier)),
                    start,
                    [inner],
                )
            }
            Some(b'G') => {
                // `G` marks a class, struct or union type. The marker does not
                // change the spelling, but a primitive type after it is not a
                // valid use of the production.
                self.pos += 1;
                let inner = self.parse_type()?;
                if !is_class_like(self.graph.node(inner)) {
                    return Err(self.error(ParseErrorKind::Unsupported));
                }
                Ok(inner)
            }
            Some(b'K' | b'B' | b'X' | b'Y') => Err(self.error(ParseErrorKind::Unsupported)),
            Some(b'Q') => self.parse_qualified_name(),
            Some(b't') => self.parse_template(),
            Some(byte) if byte.is_ascii_digit() => self.parse_class_name(),
            _ => self.parse_fund_type(),
        }
    }

    /// True when the qualifier at the cursor qualifies a builtin type, so it
    /// folds into the builtin spelling (`const unsigned int`) instead of
    /// wrapping the type.
    fn qualifier_precedes_builtin(&self) -> bool {
        let mut index = self.pos;
        while matches!(
            self.at(index),
            Some(b'C' | b'V' | b'u' | b'U' | b'S' | b'J')
        ) {
            index += 1;
        }
        matches!(
            self.at(index),
            Some(b'v' | b'x' | b'l' | b'i' | b's' | b'b' | b'c' | b'w' | b'r' | b'd' | b'f' | b'I')
        )
    }

    /// Parse a builtin type with its qualifiers and sign.
    fn parse_fund_type(&mut self) -> Result<NodeId, ParseError> {
        let start = self.pos;
        let codes = self.eat_codes(b"CVuUSJ");
        let qualifiers = Qualifiers(codes);
        let sign = match codes.iter().rev().find(|code| matches!(code, b'U' | b'S')) {
            Some(b'U') => "unsigned ",
            Some(_) => "signed ",
            None => "",
        };
        let base = match self.peek() {
            Some(b'v') => "void",
            Some(b'x') => "long long",
            Some(b'l') => "long",
            Some(b'i') => "int",
            Some(b's') => "short",
            Some(b'b') => "bool",
            Some(b'c') => "char",
            Some(b'w') => "wchar_t",
            Some(b'r') => "long double",
            Some(b'd') => "double",
            Some(b'f') => "float",
            Some(b'I') => return self.parse_fixed_width_int(start, qualifiers),
            _ => return Err(self.error(ParseErrorKind::Unsupported)),
        };
        self.pos += 1;
        let complex = if codes.contains(&b'J') {
            "__complex "
        } else {
            ""
        };
        let text = Text::Join([sign, complex, base, ""]);
        let builtin = self.make(Kind::BuiltinType, Some(text), start, [])?;
        let Some(text) = qualifiers.text() else {
            return Ok(builtin);
        };
        self.make(Kind::QualifiedType, Some(text), start, [builtin])
    }

    /// Parse the `I<hex>_` fixed-width integer form.
    fn parse_fixed_width_int(
        &mut self,
        start: usize,
        qualifiers: Qualifiers<'_>,
    ) -> Result<NodeId, ParseError> {
        self.expect(b'I')?;
        let digits_start = self.pos;
        while self.peek().is_some_and(|byte| byte.is_ascii_hexdigit()) {
            self.pos += 1;
        }
        if self.pos == digits_start {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        let digits = decode(&self.bytes[digits_start..self.pos]);
        let bits = u32::from_str_radix(digits.as_ref(), 16)
            .map_err(|_| self.error(ParseErrorKind::Invalid))?;
        self.expect(b'_')?;
        let builtin = self.make(
            Kind::BuiltinType,
            Some(Text::Format(format_args!("int{bits}_t"))),
            start,
            [],
        )?;
        let Some(text) = qualifiers.text() else {
            return Ok(builtin);
        };
        self.make(Kind::QualifiedType, Some(text), start, [builtin])
    }

    /// Parse a `T<n>` back-reference to a remembered type.
    ///
    /// This is the type-position form. ARM and EDG keep it zero-based even
    /// though their argument-position references are one-based, which is what
    /// the reference demangler does.
    fn parse_backref(&mut self) -> Result<NodeId, ParseError> {
        self.expect(b'T')?;
        let index = self.parse_get_count()?;
        self.graph
            .backrefs()
            .get(index)
            .copied()
            .ok_or_else(|| self.error(ParseErrorKind::Invalid))
    }

    /// Parse a `T<n>` back-reference in argument position.
    fn parse_arg_backref(&mut self) -> Result<NodeId, ParseError> {
        self.expect(b'T')?;
        let count = self.parse_get_count()?;
        let index = self.backref_offset(count)?;
        self.graph
            .backrefs()
            .get(index)
            .copied()
            .ok_or_else(|| self.error(ParseErrorKind::Invalid))
    }

    /// Translate an encoded argument back-reference index into a position in
    /// the remembered-type table: zero-based for GNU v2, one-based for ARM and
    /// EDG.
    fn backref_offset(&self, count: usize) -> Result<usize, ParseError> {
        if self.is_cfront() {
            count
                .checked_sub(1)
                .ok_or_else(|| self.error(ParseErrorKind::Invalid))
        } else {
            Ok(count)
        }
    }

    // -- parameter lists ---------------------------------------------------

    fn parse_args(&mut self) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_args_inner();
        self.leave();
        result
    }

    fn parse_args_inner(&mut self) -> Result<NodeId, ParseError> {
        let start = self.pos;
        let mut parameters = List::new();
        loop {
            match self.peek() {
                None | Some(b'_') => break,
                Some(b'e') => {
                    self.pos += 1;
                    let ellipsis =
                        self.make(Kind::BuiltinType, Some(Text::Plain("...")), start, [])?;
                    let item = self.make_parameter(ellipsis)?;
                    self.graph.append(&mut parameters, item);
                    break;
                }
                Some(b'T') => {
                    let ty = self.parse_arg_backref()?;
                    self.remember(ty);
                    let item = self.make_parameter(ty)?;
                    self.graph.append(&mut parameters, item);
                }
                Some(b'N') => {
                    self.pos += 1;
                    let repeats = self.parse_get_count()?;
                    let index = self.parse_get_count()?;
                    let index = self.backref_offset(index)?;
                    let Some(ty) = self.graph.backrefs().get(index).copied() else {
                        return Err(self.error(ParseErrorKind::Invalid));
                    };
                    for _ in 0..repeats {
                        self.remember(ty);
                        let item = self.make_parameter(ty)?;
                        self.graph.append(&mut parameters, item);
                    }
                }
                Some(_) => {
                    let ty = self.parse_type()?;
                    self.remember(ty);
                    let item = self.make_parameter(ty)?;
                    self.graph.append(&mut parameters, item);
                }
            }
        }
        self.make(Kind::ParameterList, None, start, parameters)
    }

    // -- counts ------------------------------------------------------------

    /// Read a decimal count, consuming the whole digit run.
    fn parse_count(&mut self) -> Result<usize, ParseError> {
        let start = self.pos;
        let mut value = 0_usize;
        while let Some(byte) = self.peek() {
            let Some(digit) = byte.checked_sub(b'0').filter(|digit| *digit < 10) else {
                break;
            };
            value = value
                .checked_mul(10)
                .and_then(|value| value.checked_add(usize::from(digit)))
                .ok_or_else(|| self.error(ParseErrorKind::Invalid))?;
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        Ok(value)
    }

    /// Read a count with the historical single-digit rule: a multi-digit run
    /// counts only when it is followed by `_`.
    fn parse_get_count(&mut self) -> Result<usize, ParseError> {
        let Some(first) = self.peek() else {
            return Err(self.error(ParseErrorKind::UnexpectedEnd));
        };
        let Some(digit) = first.checked_sub(b'0').filter(|digit| *digit < 10) else {
            return Err(self.error(ParseErrorKind::Invalid));
        };
        self.pos += 1;
        let mut value = usize::from(digit);
        if self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            let mut scan = self.pos;
            let mut wide = value;
            while let Some(byte) = self.at(scan) {
                let Some(digit) = byte.checked_sub(b'0').filter(|digit| *digit < 10) else {
                    break;
                };
                wide = wide
                    .checked_mul(10)
                    .and_then(|wide| wide.checked_add(usize::from(digit)))
                    .ok_or_else(|| self.error(ParseErrorKind::Invalid))?;
                scan += 1;
            }
            if self.at(scan) == Some(b'_') {
                value = wide;
                self.pos = scan + 1;
            }
        }
        Ok(value)
    }
}

/// True for errors that must abort the whole parse instead of trying the next
/// split point.
const fn is_fatal(kind: ParseErrorKind) -> bool {
    matches!(kind, ParseErrorKind::Budget(_))
}

/// Collect the `__` split points of `bytes`, left to right.
///
/// A run of `_` bytes contributes its last pair, so `foo___bar` splits at the
/// second and third underscore. The signature must be non-empty.
fn split_positions(bytes: &[u8], base: usize) -> impl Iterator<Item = usize> {
    let mut index = 0;
    core::iter::from_fn(move || {
        while index + 1 < bytes.len() {
            if bytes[index] != b'_' || bytes[index + 1] != b'_' {
                index += 1;
                continue;
            }
            while index < bytes.len() && bytes[index] == b'_' {
                index += 1;
            }
            if index < bytes.len() {
                return Some(base + index - 2);
            }
        }
        None
    })
}

/// The operator spelling for a legacy operator code, including the
/// `operator` keyword.
fn operator_spelling(code: &str) -> Option<&'static str> {
    Some(match code {
        "nw" | "new" => "operator new",
        "dl" | "delete" => "operator delete",
        "vn" => "operator new[]",
        "vd" => "operator delete[]",
        "as" => "operator=",
        "ne" => "operator!=",
        "eq" => "operator==",
        "ge" => "operator>=",
        "gt" => "operator>",
        "le" => "operator<=",
        "lt" => "operator<",
        "plus" | "pl" | "convert" => "operator+",
        "apl" => "operator+=",
        "minus" | "mi" | "negate" => "operator-",
        "ami" => "operator-=",
        "mult" | "ml" | "indirect" => "operator*",
        "amu" | "aml" => "operator*=",
        "trunc_mod" | "md" => "operator%",
        "amd" => "operator%=",
        "trunc_div" | "dv" => "operator/",
        "adv" => "operator/=",
        "truth_andif" | "aa" => "operator&&",
        "truth_orif" | "oo" => "operator||",
        "truth_not" | "nt" => "operator!",
        "postincrement" | "pp" => "operator++",
        "postdecrement" | "mm" => "operator--",
        "bit_ior" | "or" => "operator|",
        "aor" => "operator|=",
        "bit_xor" | "er" => "operator^",
        "aer" => "operator^=",
        "bit_and" | "ad" | "addr" => "operator&",
        "aad" => "operator&=",
        "bit_not" | "co" => "operator~",
        "call" | "cl" => "operator()",
        "alshift" | "ls" => "operator<<",
        "als" => "operator<<=",
        "arshift" | "rs" => "operator>>",
        "ars" => "operator>>=",
        "component" | "pt" | "rf" => "operator->",
        "method_call" => "operator->()",
        "array" | "vc" => "operator[]",
        "compound" | "cm" => "operator, ",
        "cond" | "cn" => "operator?:",
        "max" | "mx" => "operator>?",
        "min" | "mn" => "operator<?",
        "nop" => "operator",
        "rm" => "operator->*",
        "sz" => "operator sizeof ",
        _ => return None,
    })
}

/// The operator spelling encoded directly in a legacy name part, if any.
fn operator_spelling_from_name(name: &[u8]) -> Option<&'static str> {
    let rest = name
        .strip_prefix(b"op$")
        .or_else(|| name.strip_prefix(b"op."))
        // GNU v2 spells a method operator as `__<code>__<class>...`, so the
        // name part before the second `__` carries the separator too.
        .or_else(|| name.strip_prefix(b"__"))?;
    if let Some(code) = rest.strip_prefix(b"assign_") {
        let code = core::str::from_utf8(code).ok()?;
        // An assignment operator appends `=`, which no table entry carries.
        return match operator_spelling(code)? {
            "operator+=" | "operator-=" | "operator*=" | "operator%=" | "operator/="
            | "operator|=" | "operator^=" | "operator&=" | "operator<<=" | "operator>>=" => {
                operator_spelling(code)
            }
            "operator+" => Some("operator+="),
            "operator-" => Some("operator-="),
            "operator*" => Some("operator*="),
            "operator%" => Some("operator%="),
            "operator/" => Some("operator/="),
            "operator|" => Some("operator|="),
            "operator^" => Some("operator^="),
            "operator&" => Some("operator&="),
            "operator<<" => Some("operator<<="),
            "operator>>" => Some("operator>>="),
            _ => None,
        };
    }
    operator_spelling(core::str::from_utf8(rest).ok()?)
}

/// The byte offset of the conversion operator's target type inside a name
/// part, if the name part is a conversion operator.
fn conversion_operator_offset(name: &[u8]) -> Option<usize> {
    if name.starts_with(b"__op") {
        return Some(4);
    }
    let rest = name
        .strip_prefix(b"type$")
        .or_else(|| name.strip_prefix(b"type."))?;
    if rest.is_empty() {
        return None;
    }
    Some(5)
}

/// True when a name part contains whitespace or a control character.
///
/// Valid UTF-8 is checked character-wise, so a Unicode space is rejected as
/// before; bytes that are not UTF-8 are checked for the ASCII classes.
fn has_blank(text: &[u8]) -> bool {
    if let Ok(text) = core::str::from_utf8(text) {
        return text.chars().any(|ch| ch.is_whitespace() || ch.is_control());
    }
    text.iter()
        .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
}

/// The cv-qualifiers in a run of codes, in order.
#[derive(Clone, Copy)]
struct Qualifiers<'a>(&'a [u8]);

impl Qualifiers<'_> {
    /// The text, unless there is no qualifier.
    fn text(&self) -> Option<Text<'_>> {
        let any = self
            .0
            .iter()
            .any(|&code| qualifier_spelling(code).is_some());
        any.then_some(Text::Show(self))
    }
}

impl fmt::Display for Qualifiers<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_qualifiers(f, self.0, "")
    }
}

/// The encoded modifiers of a function, `static` before its cv-qualifiers.
struct Modifiers<'a>(&'a [u8]);

impl Modifiers<'_> {
    /// The text, unless there is no modifier.
    fn text(&self) -> Option<Text<'_>> {
        (!self.0.is_empty()).then_some(Text::Show(self))
    }
}

impl fmt::Display for Modifiers<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.0.contains(&b'S') {
            return write_qualifiers(f, self.0, "");
        }
        f.write_str("static")?;
        write_qualifiers(f, self.0, " ")
    }
}

/// Write the cv-qualifiers of `codes`, the first one after `separator`.
fn write_qualifiers(out: &mut impl Write, codes: &[u8], mut separator: &str) -> fmt::Result {
    for qualifier in codes.iter().filter_map(|&code| qualifier_spelling(code)) {
        out.write_str(separator)?;
        out.write_str(qualifier)?;
        separator = " ";
    }
    Ok(())
}

const fn qualifier_spelling(code: u8) -> Option<&'static str> {
    match code {
        b'C' => Some("const"),
        b'V' => Some("volatile"),
        b'u' => Some("__restrict"),
        _ => None,
    }
}

// -- printer ---------------------------------------------------------------

/// Render a parsed GNU v2 symbol into `out`.
pub fn print<W: Sink + ?Sized>(ast: &Ast<'_>, out: &mut W) -> fmt::Result {
    let mut printer = Printer::new();
    if out.has_roles() {
        printer.buf.record_roles();
        printer.own = super::names::own(ast);
    }
    match super::names::function(ast.root()) {
        Some(function) if out.omits_signature() => printer.name(required(function, 0)?)?,
        _ => printer.symbol(ast.root())?,
    }
    printer.buf.write_to(out)
}

/// Render `ast` and return the printer's visit/depth/byte counts.
#[cfg(test)]
pub fn stats<W: Sink + ?Sized>(
    ast: &Ast<'_>,
    out: &mut W,
) -> Result<(usize, u32, usize), fmt::Error> {
    let mut printer = Printer::new();
    printer.symbol(ast.root())?;
    let (visits, depth, bytes) = (
        printer.buf.visits(),
        printer.buf.max_depth(),
        printer.buf.bytes(),
    );
    out.write_str(printer.buf.as_str())?;
    Ok((visits, depth, bytes))
}

/// One pass over a legacy [`Ast`], writing text into an owned buffer.
struct Printer<'a> {
    /// Output text, recursion depth and node-visit accounting.
    buf: PrintBuffer,
    /// The node that names the symbol, when the sink wants the roles.
    own: Option<NodeRef<'a>>,
    /// The role of the class name that a constructor or destructor repeats.
    structor: Option<Role>,
}

impl<'a> Printer<'a> {
    const fn new() -> Self {
        Self {
            buf: PrintBuffer::new(),
            own: None,
            structor: None,
        }
    }

    fn enter(&mut self) -> fmt::Result {
        self.buf.enter()
    }

    const fn leave(&mut self) {
        self.buf.leave();
    }

    fn write(&mut self, text: &str) -> fmt::Result {
        self.buf.write(text)
    }

    /// Write `text` with `role`.
    fn write_role(&mut self, role: Role, text: &str) -> fmt::Result {
        let before = self.buf.set_role(role);
        let result = self.write(text);
        let _ = self.buf.set_role(before);
        result
    }

    /// The role of what is written for `node` itself.
    fn role(&self, node: NodeRef<'a>) -> Role {
        match self.structor {
            Some(role) if node.kind() == Kind::Identifier => role,
            _ => role(node, self.own),
        }
    }

    fn write_char(&mut self, ch: char) -> fmt::Result {
        self.buf.write_char(ch)
    }

    fn last_char(&self) -> Option<char> {
        self.buf.last_char()
    }

    fn text(node: NodeRef<'_>) -> Result<&str, fmt::Error> {
        node.text().ok_or(fmt::Error)
    }

    // -- shapes ------------------------------------------------------------

    fn symbol(&mut self, root: NodeRef<'a>) -> fmt::Result {
        if root.kind() != Kind::Encoding {
            return Err(fmt::Error);
        }
        self.shape(required(root, 0)?)
    }

    fn shape(&mut self, node: NodeRef<'a>) -> fmt::Result {
        self.enter()?;
        let role = self.role(node);
        let before = self.buf.set_role(role);
        let result = self.shape_inner(node);
        let _ = self.buf.set_role(before);
        self.leave();
        result
    }

    fn shape_inner(&mut self, node: NodeRef<'a>) -> fmt::Result {
        match node.kind() {
            Kind::Encoding => self.shape(required(node, 0)?),
            Kind::DotSuffix => {
                self.shape(required(node, 0)?)?;
                self.write(" (")?;
                self.write(Self::text(node)?)?;
                self.write_char(')')
            }
            Kind::Function => {
                self.name(required(node, 0)?)?;
                self.write_char('(')?;
                self.parameters(required(node, 1)?)?;
                self.write_char(')')?;
                if let Some(modifiers) = node.text() {
                    self.write_char(' ')?;
                    self.write_role(Role::Qualifier, modifiers)?;
                }
                Ok(())
            }
            Kind::Data => {
                self.name(required(node, 0)?)?;
                if let Some(modifiers) = node.text() {
                    self.write_char(' ')?;
                    self.write_role(Role::Qualifier, modifiers)?;
                }
                Ok(())
            }
            Kind::VTable => {
                self.print_type(required(node, 0)?)?;
                self.write(" virtual table")
            }
            Kind::TypeInfo => {
                self.print_type(required(node, 0)?)?;
                if node.text() == Some("function") {
                    self.write(" type_info function")
                } else {
                    self.write(" type_info node")
                }
            }
            Kind::Thunk => {
                let delta = Self::text(node)?;
                self.write("virtual function thunk (delta:")?;
                self.write(delta)?;
                self.write(") for ")?;
                self.shape(required(node, 0)?)
            }
            Kind::LegacySpecial => {
                self.write("global ")?;
                self.write(Self::text(node)?)?;
                self.write(" keyed to ")?;
                self.shape(required(node, 0)?)
            }
            _ => Err(fmt::Error),
        }
    }

    fn parameters(&mut self, list: NodeRef<'a>) -> fmt::Result {
        if list.child_count() == 0 {
            return self.write("void");
        }
        for (index, parameter) in list.children().iter().enumerate() {
            if index > 0 {
                self.write(", ")?;
            }
            let ty = match parameter.kind() {
                Kind::Parameter => required(parameter, 0)?,
                _ => parameter,
            };
            self.print_type(ty)?;
        }
        Ok(())
    }

    // -- names -------------------------------------------------------------

    fn name(&mut self, node: NodeRef<'a>) -> fmt::Result {
        self.enter()?;
        let role = self.role(node);
        let before = self.buf.set_role(role);
        let result = self.name_inner(node);
        let _ = self.buf.set_role(before);
        self.leave();
        result
    }

    fn name_inner(&mut self, node: NodeRef<'a>) -> fmt::Result {
        match node.kind() {
            Kind::Identifier => self.write(Self::text(node)?),
            Kind::UnqualifiedName => self.name(required(node, 0)?),
            Kind::NestedName => self.nested_name(node),
            Kind::Name => {
                self.name(required(node, 0)?)?;
                self.name(required(node, 1)?)
            }
            Kind::TemplateArgs => {
                self.write_char('<')?;
                for (index, argument) in node.children().iter().enumerate() {
                    if index > 0 {
                        self.write(", ")?;
                    }
                    match argument.kind() {
                        Kind::Literal => {
                            let value = Self::text(argument)?;
                            let is_bool = argument.child(0).is_some_and(|ty| {
                                ty.kind() == Kind::BuiltinType
                                    && Self::text(ty).is_ok_and(|text| text == "bool")
                            });
                            match (is_bool, value) {
                                (true, "0") => self.write("false")?,
                                (true, "1") => self.write("true")?,
                                _ => self.write(value)?,
                            }
                        }
                        _ => self.print_type(argument)?,
                    }
                }
                self.write_char('>')
            }
            Kind::OperatorName => {
                let spelling = Self::text(node)?;
                self.write(spelling)?;
                if node.child_count() == 1 {
                    self.write_char(' ')?;
                    self.print_type(required(node, 0)?)?;
                }
                Ok(())
            }
            Kind::CtorDtorName => Err(fmt::Error),
            _ => self.print_type(node),
        }
    }

    fn nested_name(&mut self, node: NodeRef<'a>) -> fmt::Result {
        let prefix = required(node, 0)?;
        let leaf = required(node, 1)?;
        let ctor_dtor = match leaf.kind() {
            Kind::UnqualifiedName => match leaf.child(0) {
                Some(inner) if inner.kind() == Kind::CtorDtorName => Some(inner),
                _ => None,
            },
            _ => None,
        };
        self.name(prefix)?;
        self.write("::")?;
        if let Some(inner) = ctor_dtor {
            let role = role(inner, self.own);
            if Self::text(inner)?.starts_with('D') {
                self.write_role(role, "~")?;
            }
            self.structor = Some(role);
            let result = self.name(leaf_name(prefix)?);
            self.structor = None;
            result
        } else {
            self.name(leaf)
        }
    }

    // -- types -------------------------------------------------------------

    fn print_type(&mut self, node: NodeRef<'a>) -> fmt::Result {
        self.type_left(node)?;
        if has_right(node) {
            self.type_right(node)?;
        }
        Ok(())
    }

    fn type_left(&mut self, node: NodeRef<'a>) -> fmt::Result {
        self.enter()?;
        let role = self.role(node);
        let before = self.buf.set_role(role);
        let result = self.type_left_inner(node);
        let _ = self.buf.set_role(before);
        self.leave();
        result
    }

    fn type_left_inner(&mut self, node: NodeRef<'a>) -> fmt::Result {
        match node.kind() {
            Kind::BuiltinType => self.write(Self::text(node)?),
            Kind::QualifiedType => {
                let inner = required(node, 0)?;
                self.type_left(inner)?;
                if !matches!(self.last_char(), Some('*' | '&')) {
                    self.write_char(' ')?;
                }
                self.write(Self::text(node)?)
            }
            Kind::PointerType | Kind::ReferenceType | Kind::RvalueReferenceType => {
                let inner = required(node, 0)?;
                self.type_left(inner)?;
                if parenthesised(inner) {
                    if !matches!(self.last_char(), Some(' ' | '*' | '&')) {
                        self.write_char(' ')?;
                    }
                    self.write_char('(')?;
                } else if matches!(
                    self.last_char(),
                    Some(ch) if ch.is_alphanumeric() || matches!(ch, '>' | '_' | '$')
                ) {
                    self.write_char(' ')?;
                }
                let declarator = match node.kind() {
                    Kind::PointerType => "*",
                    Kind::ReferenceType => "&",
                    _ => "&&",
                };
                self.write(declarator)
            }
            Kind::ArrayType => self.type_left(required(node, 0)?),
            Kind::FunctionType => {
                match node.child(1) {
                    Some(return_type) => self.type_left(return_type)?,
                    // A function type with no encoded return type returns `void`.
                    None => self.write("void ")?,
                }
                Ok(())
            }
            Kind::MemberPointerType => {
                let class = required(node, 0)?;
                let member = required(node, 1)?;
                self.type_left(member)?;
                if matches!(
                    self.last_char(),
                    Some(ch) if ch.is_alphanumeric() || matches!(ch, '>' | '_' | '$')
                ) {
                    self.write_char(' ')?;
                }
                self.write_char('(')?;
                self.name(class)?;
                self.write("::*")
            }
            Kind::Name | Kind::NestedName | Kind::UnqualifiedName | Kind::Identifier => {
                self.name(node)
            }
            _ => Err(fmt::Error),
        }
    }

    fn type_right(&mut self, node: NodeRef<'a>) -> fmt::Result {
        self.enter()?;
        let role = self.role(node);
        let before = self.buf.set_role(role);
        let result = self.type_right_inner(node);
        let _ = self.buf.set_role(before);
        self.leave();
        result
    }

    fn type_right_inner(&mut self, node: NodeRef<'a>) -> fmt::Result {
        match node.kind() {
            Kind::QualifiedType => self.type_right(required(node, 0)?),
            Kind::PointerType | Kind::ReferenceType | Kind::RvalueReferenceType => {
                let inner = required(node, 0)?;
                if parenthesised(inner) {
                    self.write_char(')')?;
                }
                self.type_right(inner)
            }
            Kind::ArrayType => {
                let inner = required(node, 0)?;
                if !matches!(self.last_char(), Some(')' | ']')) {
                    self.write_char(' ')?;
                }
                self.write_char('[')?;
                if let Some(dimension) = node.text() {
                    self.write(dimension)?;
                }
                self.write_char(']')?;
                self.type_right(inner)
            }
            Kind::FunctionType => {
                self.write_char('(')?;
                self.parameters(required(node, 0)?)?;
                self.write_char(')')?;
                if let Some(return_type) = node.child(1) {
                    self.type_right(return_type)?;
                }
                if let Some(qualifiers) = node.text() {
                    self.write_char(' ')?;
                    self.write_role(Role::Qualifier, qualifiers)?;
                }
                Ok(())
            }
            Kind::MemberPointerType => {
                let member = required(node, 1)?;
                self.write_char(')')?;
                self.type_right(member)
            }
            _ => Ok(()),
        }
    }
}

/// The child at `index`, or a print error when the node contract is broken.
fn required(node: NodeRef<'_>, index: usize) -> Result<NodeRef<'_>, fmt::Error> {
    node.child(index).ok_or(fmt::Error)
}

/// True when a type names a class, struct, union or template-id.
fn is_class_like(node: NodeRef<'_>) -> bool {
    matches!(
        node.kind(),
        Kind::Name | Kind::NestedName | Kind::UnqualifiedName | Kind::Identifier
    )
}

/// True when a type needs declarator parentheses before a `*` or `&`.
fn parenthesised(node: NodeRef<'_>) -> bool {
    matches!(
        node.kind(),
        Kind::ArrayType | Kind::FunctionType | Kind::MemberPointerType
    )
}

/// True when a type writes anything after its declarator name.
fn has_right(node: NodeRef<'_>) -> bool {
    match node.kind() {
        Kind::ArrayType | Kind::FunctionType | Kind::MemberPointerType => true,
        Kind::QualifiedType
        | Kind::PointerType
        | Kind::ReferenceType
        | Kind::RvalueReferenceType => node.child(0).is_some_and(|inner| has_right(inner)),
        _ => false,
    }
}

/// The innermost name component, used as a constructor or destructor name.
fn leaf_name(node: NodeRef<'_>) -> Result<NodeRef<'_>, fmt::Error> {
    match node.kind() {
        Kind::Identifier | Kind::BuiltinType | Kind::OperatorName => Ok(node),
        Kind::UnqualifiedName | Kind::NestedName => {
            leaf_name(node.child(node.child_count() - 1).ok_or(fmt::Error)?)
        }
        Kind::Name => leaf_name(node.child(0).ok_or(fmt::Error)?),
        _ => Err(fmt::Error),
    }
}

#[cfg(test)]
mod tests;
