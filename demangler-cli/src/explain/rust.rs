//! The letters of Rust names.

use std::ops::Range;

use demangler::rust::{Ast, ConstValueKind, ImplKind, Kind, Namespace, NodeData, NodeRef};

use super::pieces::{
    Part, Piece, Pieces, Placed, Token, dim, part_of, parts, quals, reference, runs,
};
use crate::color::{Paint, escaped};

impl<'t> Placed<'t> for NodeRef<'t> {
    fn range(self) -> Option<Range<usize>> {
        let span = self.span()?;
        Some(span.start as usize..span.end as usize)
    }

    fn note(self, index: usize, _child: Self) -> Option<String> {
        let last = self.children().len().checked_sub(1)?;
        match self.kind() {
            Kind::Fn if index == last => Some("returns: ".to_string()),
            Kind::Fn => Some(format!("{} parameter: ", super::ordinal(index + 1))),
            _ => None,
        }
    }

    fn own_text(self) -> Option<String> {
        match self.kind() {
            Kind::CrateRoot
            | Kind::Ident
            | Kind::BasicType
            | Kind::LegacyElement
            | Kind::ConstValue => {
                let text = self.text().filter(|text| !text.is_empty())?;
                let sign = match self.data() {
                    NodeData::Const(ConstValueKind::Integer { negative: true }) => "-",
                    _ => "",
                };
                Some(format!("{sign}{}", escaped(text)))
            }
            Kind::Lifetime => Some("lifetime".to_string()),
            _ => None,
        }
    }

    fn is_path(self) -> bool {
        self.kind() == Kind::Nested
    }

    fn is_flat(self) -> bool {
        self.kind() == Kind::LegacyPath
    }
}

/// The node that names the symbol.
fn own_name(root: NodeRef<'_>) -> Option<NodeRef<'_>> {
    let mut node = root;
    while node.kind() == Kind::GenericArgs {
        node = node.children().first()?;
    }
    node.children()
        .iter()
        .rfind(|child| !matches!(child.data(), NodeData::Hash(true)))
}

/// The pieces of `name`, or `None` when the tree does not fit it.
pub fn pieces(name: &[u8], ast: &Ast<'_>) -> Option<Vec<Piece>> {
    let root = ast.root();
    let mut parts = parts(root, name.len())?;
    let runs = runs(&mut parts, name.len());
    let own = own_name(root);
    let start = parts.first()?.range.start;
    let mut pieces = Pieces::new(name, &parts);
    pieces.add(0, 0..start, "Rust name", Paint::Dim);

    let last = runs.len().saturating_sub(1);
    for (at, run) in runs.into_iter().enumerate() {
        let part = parts.get(run.part)?;
        let mut range = run.range;
        // The length of an old name's element is not in its range.
        let digits = |end: usize| {
            let before = name.get(..end).unwrap_or_default().iter().rev();
            before.take_while(|byte| byte.is_ascii_digit()).count()
        };
        if part.is_leaf {
            if part.node.kind() == Kind::LegacyElement {
                range.start -= digits(range.start);
            }
            let outer = parts.get(part.parent)?;
            let (meaning, paint) = leaf(part.node, outer.node, own);
            pieces.add(run.part, range, &meaning, paint);
            continue;
        }
        if part.node.kind() == Kind::LegacyPath && at < last {
            range.end -= digits(range.end).min(range.len());
        }
        pieces.add_letters(run.part, range, |at, rest| {
            letters(part, at, rest)
                .unwrap_or_else(|| (rest.len(), part_of(part.node), Paint::Plain))
        })?;
    }

    let end = pieces.end(start);
    let suffix = name.len().checked_sub(ast.suffix().len())?.max(end);
    if ast.instantiating_crate().is_some() {
        pieces.add(0, end..suffix, "crate that made this copy", Paint::Dim);
    } else {
        pieces.add(0, end..suffix, "", Paint::Plain);
    }
    pieces.add(
        0,
        suffix..name.len(),
        "added by the compiler",
        Paint::Suffix,
    );
    Some(pieces.list)
}

/// What a part without others inside means.
fn leaf(node: NodeRef<'_>, outer: NodeRef<'_>, own: Option<NodeRef<'_>>) -> (String, Paint) {
    let role = if own == Some(node) {
        Paint::Name
    } else {
        Paint::Scope
    };
    let text = node.own_text();
    match (node.kind(), node.data()) {
        (Kind::LegacyElement, NodeData::Hash(true)) => ("hash".to_string(), Paint::Dim),
        (Kind::Ident, NodeData::Disambiguator(number)) => {
            let text = text.unwrap_or_default();
            let what = match outer.data() {
                NodeData::Namespace(Namespace::Closure) => "closure",
                NodeData::Namespace(Namespace::Shim) => "shim",
                _ => return (text, role),
            };
            let space = if text.is_empty() { "" } else { " " };
            (format!("{what}{space}{text} #{number}"), role)
        }
        (Kind::CrateRoot, _) => (format!("crate {}", text.unwrap_or_default()), role),
        (Kind::Ident | Kind::LegacyElement, _) => (text.unwrap_or_default(), role),
        (Kind::BasicType, _) => (text.unwrap_or_default(), Paint::Type),
        (Kind::Lifetime, NodeData::Lifetime(0)) => ("lifetime '_".to_string(), Paint::Qualifier),
        (Kind::Lifetime, _) => ("lifetime".to_string(), Paint::Qualifier),
        (Kind::ConstValue, _) => (text.unwrap_or_else(|| part_of(node)), Paint::Plain),
        (Kind::Tuple, _) => ("unit ()".to_string(), Paint::Type),
        _ => (text.unwrap_or_else(|| part_of(node)), Paint::Plain),
    }
}

/// The first token of `rest`, letters of `part` at `at`.
fn letters(part: &Part<NodeRef<'_>>, at: usize, rest: &[u8]) -> Option<Token> {
    let node = part.node;
    let first = *rest.first()?;
    let number = |from: usize| {
        let digits = rest
            .iter()
            .skip(from)
            .take_while(|byte| byte.is_ascii_alphanumeric());
        let len = from + digits.count();
        (rest.get(len) == Some(&b'_')).then_some(len + 1)
    };
    let is_start = at == part.range.start;
    if !is_start
        && first == b'B'
        && let Some(len) = number(1)
    {
        let nodes = part.references.get(..1)?;
        return Some((len, reference(nodes), Paint::Reference));
    }
    if !is_start && first == b'E' {
        return match node.kind() {
            Kind::LegacyPath => dim(1, "end of the path"),
            Kind::GenericArgs => dim(1, "end of the generic arguments"),
            Kind::Tuple => dim(1, "end of the tuple"),
            Kind::Dyn => dim(1, "end of the traits"),
            Kind::Fn => dim(1, "end of the parameters"),
            _ => dim(1, "end"),
        };
    }
    match (node.kind(), node.data()) {
        (Kind::Nested, NodeData::Namespace(namespace)) if is_start => dim(
            2,
            match (namespace, rest.get(1)) {
                (Namespace::Closure, _) => "closure in",
                (Namespace::Shim, _) => "shim in",
                (_, Some(b't')) => "type or module in",
                (_, Some(b'v')) => "function or value in",
                _ => "item in",
            },
        ),
        (Kind::Impl, NodeData::Impl(kind)) if is_start => {
            let text = match kind {
                ImplKind::Inherent => "impl, written in",
                ImplKind::TraitImpl => "trait impl, written in",
                ImplKind::TraitDef => "trait impl: type, then trait",
            };
            let len = if rest.get(1) == Some(&b's') {
                number(2)
            } else {
                None
            };
            dim(len.unwrap_or(1), text)
        }
        (Kind::GenericArgs, _) if is_start => dim(1, "generic arguments"),
        (Kind::GenericArgs, _) if first == b'K' => dim(1, "constant"),
        (Kind::Array, _) if is_start => quals(1, "array of"),
        (Kind::Slice, _) if is_start => quals(1, "slice of"),
        (Kind::Tuple, _) if is_start => dim(1, "tuple"),
        (Kind::Ref, NodeData::Mutability(true)) if is_start => quals(1, "&mut"),
        (Kind::Ref, _) if is_start => quals(1, "&"),
        (Kind::RawPtr, NodeData::Mutability(true)) if is_start => quals(1, "*mut"),
        (Kind::RawPtr, _) if is_start => quals(1, "*const"),
        (Kind::Dyn, _) if is_start => quals(1, "dyn"),
        (Kind::DynAssocBinding, _) if is_start => dim(1, "where the associated type"),
        (Kind::Fn, NodeData::Function { is_unsafe, abi, .. }) if is_start => {
            let before = if is_unsafe { "unsafe " } else { "" };
            let abi = abi.map_or_else(String::new, |abi| format!("extern {:?} ", escaped(abi)));
            quals(rest.len(), &format!("{before}{abi}fn"))
        }
        (Kind::Const, _) if rest == b"_" => dim(1, "end of the constant"),
        _ => None,
    }
}
