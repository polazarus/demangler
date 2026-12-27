//! The letters of C++ names.

use std::ops::Range;

use demangler::Scheme;
use demangler::cpp::{Ast, Kind, NodeRef};

use super::pieces::{Part, Piece, Placed, Run, parts, reference, runs};
use super::{ordinal, words};
use crate::color::{Paint, escaped};

impl<'t> Placed<'t> for NodeRef<'t> {
    fn range(self) -> Option<Range<usize>> {
        let span = self.span()?;
        Some(span.start as usize..span.end as usize)
    }

    fn note(self, index: usize, child: Self) -> Option<String> {
        match self.kind() {
            Kind::ParameterList => Some(format!("{} parameter: ", ordinal(index + 1))),
            Kind::Function | Kind::MemberFunction
                if index > 0 && child.kind() != Kind::ParameterList =>
            {
                Some("returns: ".to_string())
            }
            Kind::FunctionType if child.kind() != Kind::ParameterList => {
                Some("returns: ".to_string())
            }
            Kind::Variable | Kind::Data if index > 0 => Some("of type: ".to_string()),
            _ => None,
        }
    }

    fn own_text(self) -> Option<String> {
        let text = self.text();
        match self.kind() {
            Kind::Identifier if text == Some("_GLOBAL__N_1") => {
                Some("(anonymous namespace)".to_string())
            }
            Kind::Identifier | Kind::BuiltinType | Kind::Substitution | Kind::OperatorName => {
                text.map(str::to_string)
            }
            Kind::TemplateParam => Some(template_parameter(text?)),
            Kind::CtorDtorName if text?.starts_with('D') => Some("destructor".to_string()),
            Kind::CtorDtorName => Some("constructor".to_string()),
            Kind::Lambda => Some("lambda".to_string()),
            Kind::Literal => text.map(str::to_string),
            Kind::Pack => Some("no arguments".to_string()),
            Kind::UnnamedType => Some("unnamed type".to_string()),
            Kind::ParameterList if self.children().first().is_none() => {
                Some("no parameters".to_string())
            }
            _ => None,
        }
    }

    fn is_path(self) -> bool {
        self.kind() == Kind::NestedName
    }

    fn is_flat(self) -> bool {
        matches!(
            self.kind(),
            Kind::Encoding
                | Kind::Function
                | Kind::MemberFunction
                | Kind::Variable
                | Kind::Data
                | Kind::ParameterList
                | Kind::Parameter
                | Kind::DotSuffix
                | Kind::AbiTag
        )
    }
}

/// `T0_` as `template parameter 2`, `T_` as the first.
fn template_parameter(text: &str) -> String {
    let index = text
        .strip_prefix('T')
        .and_then(|rest| rest.strip_suffix('_'))
        .and_then(|digits| match digits {
            "" => Some(1),
            _ => usize::from_str_radix(digits, 36).ok()?.checked_add(2),
        });
    index.map_or_else(
        || format!("template parameter {text}"),
        |index| format!("template parameter {index}"),
    )
}

/// The node that names the symbol: the innermost part of its name.
fn own_name(root: NodeRef<'_>) -> Option<NodeRef<'_>> {
    let mut node = root;
    // Each step goes one level down.
    loop {
        node = match node.kind() {
            Kind::NestedName | Kind::LocalName => node.children().last()?,
            Kind::Identifier | Kind::CtorDtorName | Kind::OperatorName | Kind::Lambda => {
                return Some(node);
            }
            _ => node.children().first()?,
        };
    }
}

/// The pieces of `name`, or `None` when the tree does not fit it.
pub fn pieces(name: &[u8], ast: &Ast<'_>, scheme: Scheme) -> Option<Vec<Piece>> {
    let mut parts = parts(ast.root(), name.len())?;
    // The ranges are those of the name, or every meaning is wrong.
    let fits = parts.iter().all(|part| {
        let written = name.get(part.range.clone()).unwrap_or_default();
        let text = part.node.text().unwrap_or_default().as_bytes();
        part.node.kind() != Kind::Identifier
            || !text.iter().all(u8::is_ascii_alphanumeric)
            || written.is_empty()
            || written.windows(text.len().max(1)).any(|part| part == text)
    });
    if !fits {
        return None;
    }
    let runs = runs(&mut parts, name.len());
    let mut writer = Writer {
        name,
        parts,
        scheme,
        own: own_name(ast.root()),
        pieces: Vec::new(),
    };
    let start = writer.parts.first()?.range.start;
    writer.add(0, 0..start, "C++ name", Paint::Dim);
    for run in &runs {
        writer.run(run)?;
    }
    let end = writer.pieces.last().map_or(start, |piece| piece.end);
    writer.add(0, end..name.len(), "", Paint::Plain);
    Some(writer.pieces)
}

struct Writer<'t, 'n> {
    name: &'n [u8],
    parts: Vec<Part<NodeRef<'t>>>,
    scheme: Scheme,
    /// The node that names the symbol.
    own: Option<NodeRef<'t>>,
    pieces: Vec<Piece>,
}

impl<'t> Writer<'t, '_> {
    fn part(&self, index: usize) -> Option<&Part<NodeRef<'t>>> {
        self.parts.get(index)
    }

    /// Add a piece of the part `index`, with the notes of the parts that start here.
    fn add(&mut self, index: usize, range: Range<usize>, meaning: &str, paint: Paint) {
        if range.is_empty() {
            return;
        }
        let mut note = String::new();
        let mut at = index;
        while let Some(part) = self.parts.get(at)
            && part.range.start == range.start
        {
            note.insert_str(0, &part.note);
            if part.parent == at {
                break;
            }
            at = part.parent;
        }
        let mut piece = Piece::new(range.start, range.end, &format!("{note}{meaning}"), paint);
        piece.level = self.part(index).map_or(0, Part::level);
        self.pieces.push(piece);
    }

    fn run(&mut self, run: &Run) -> Option<()> {
        let part = self.part(run.part)?;
        if part.is_leaf {
            let (meaning, paint) = self.leaf(part);
            self.add(run.part, run.range.clone(), &meaning, paint);
            return Some(());
        }
        let mut at = run.range.start;
        while at < run.range.end {
            let rest = self.name.get(at..run.range.end)?;
            let (len, meaning, paint) = self.letters(run.part, at, rest)?;
            let end = at + len.clamp(1, rest.len());
            self.add(run.part, at..end, &meaning, paint);
            at = end;
        }
        Some(())
    }

    /// What a part without others inside means.
    fn leaf(&self, part: &Part<NodeRef<'t>>) -> (String, Paint) {
        let node = part.node;
        let role = if self.own == Some(node) {
            Paint::Name
        } else {
            Paint::Scope
        };
        let paint = match node.kind() {
            Kind::Identifier
            | Kind::CtorDtorName
            | Kind::OperatorName
            | Kind::Lambda
            | Kind::UnnamedType => role,
            Kind::Substitution if node.text() == Some("std") => Paint::Scope,
            Kind::Substitution | Kind::BuiltinType | Kind::TemplateParam => Paint::Type,
            Kind::ParameterList => Paint::Dim,
            _ => Paint::Plain,
        };
        let mut meaning = node.own_text().unwrap_or_else(|| part_of(node));
        // The old compilers' trees give a type and its qualifier the same letters.
        let outer = self.part(part.parent);
        if self.is_legacy()
            && let Some(outer) = outer
            && outer.node.kind() == Kind::QualifiedType
            && outer.range == part.range
        {
            meaning = format!("{} {meaning}", outer.node.text().unwrap_or_default());
        }
        (meaning, paint)
    }

    const fn is_legacy(&self) -> bool {
        !matches!(self.scheme, Scheme::CppItanium | Scheme::CppMsvc)
    }

    /// The first token of `rest`, letters of the part `index` at `at`: its length and
    /// meaning.
    fn letters(&self, index: usize, at: usize, rest: &[u8]) -> Option<(usize, String, Paint)> {
        let part = self.part(index)?;
        let found = match self.scheme {
            Scheme::CppItanium => itanium(part, at, rest),
            Scheme::CppMsvc => self.msvc(index, at, rest),
            _ => legacy(part, rest),
        };
        Some(found.unwrap_or_else(|| (rest.len(), part_of(part.node), Paint::Plain)))
    }

    fn msvc(&self, index: usize, at: usize, rest: &[u8]) -> Option<(usize, String, Paint)> {
        let part = self.part(index)?;
        let node = part.node;
        let text = node.text().unwrap_or_default();
        let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
        if digits > 0 && !part.references.is_empty() {
            let len = digits + usize::from(rest.get(digits) == Some(&b'@'));
            return Some((len, reference(&part.references), Paint::Reference));
        }
        if at == 0 && rest.starts_with(b"?") {
            return Some((1, "C++ name".to_string(), Paint::Dim));
        }
        let dim = |len: usize, text: &str| Some((len, text.to_string(), Paint::Dim));
        let quals = |text: &str| Some((rest.len(), text.to_string(), Paint::Qualifier));
        let is_start = at == part.range.start;
        // The letters after a name belong to what has the name.
        let mut entity = part;
        let mut entity_index = index;
        while matches!(entity.node.kind(), Kind::NestedName | Kind::LocalName)
            && entity.parent != entity_index
        {
            entity_index = entity.parent;
            entity = self.part(entity_index)?;
        }
        let after_name = at > entity.range.start;
        match node.kind() {
            Kind::ExceptionTable | Kind::ThrowInfo if is_start => quals(&format!("{text} for")),
            Kind::Rtti if after_name && at < 8 => quals(&format!("RTTI {text} for")),
            Kind::Vftable | Kind::Vbtable if after_name && rest.ends_with(b"@") => {
                quals(format!("{text} {}", words(&format!("{:?}", node.kind()))).trim_start())
            }
            Kind::TemplateArgs if rest.starts_with(b"$$V") => dim(3, "no arguments"),
            Kind::Variable if rest == b"A" => quals("neither const nor volatile"),
            Kind::NestedName if rest.iter().all(|byte| *byte == b'?') => {
                dim(rest.len(), "start of a name")
            }
            Kind::Name if rest.starts_with(b"?$") => dim(2, "template"),
            Kind::TemplateArgs if rest.starts_with(b"@") => dim(1, "end of the template arguments"),
            Kind::ParameterList if rest.starts_with(b"@") => dim(1, "end of the parameters"),
            Kind::FunctionType if is_start => {
                let outer = self.part(part.parent)?;
                let pointer = pointer(outer.node).filter(|_| outer.range.start == at);
                quals(&format!("{}function, {text}", pointer.unwrap_or_default()))
            }
            Kind::PointerType | Kind::ReferenceType | Kind::RvalueReferenceType if is_start => {
                let inner = node.children().first();
                let qualifier = inner
                    .filter(|inner| inner.kind() == Kind::QualifiedType)
                    .and_then(NodeRef::text)
                    .unwrap_or_default();
                quals(format!("{}{qualifier}", pointer(node)?).trim_end())
            }
            Kind::TaggedType if is_start => {
                // `W4` is an enumeration, `V` a class.
                let len = if rest.starts_with(b"W") { 2 } else { 1 };
                Some((len, text.to_string(), Paint::Qualifier))
            }
            Kind::QualifiedType => quals(text),
            Kind::TaggedType | Kind::NestedName if rest == b"@" => {
                dim(1, "end of the qualified name")
            }
            _ if rest.starts_with(b"@") && after_name && at + 1 < self.name.len() => {
                dim(1, "end of the qualified name")
            }
            _ if rest == b"Z" || rest == b"@Z" => dim(rest.len(), "end"),
            _ if after_name
                && matches!(entity.node.kind(), Kind::Function | Kind::MemberFunction)
                && !rest.contains(&b'?') =>
            {
                quals(entity.node.text().unwrap_or_default())
            }
            _ if after_name
                && entity.node.kind() == Kind::Variable
                && rest.len() == 1
                && rest[0].is_ascii_digit() =>
            {
                quals(&format!(
                    "{} variable",
                    entity.node.text().unwrap_or_default().replace('-', " ")
                ))
            }
            _ => None,
        }
    }
}

/// `pointer to `, for a pointer or a reference.
fn pointer(node: NodeRef<'_>) -> Option<&'static str> {
    Some(match node.kind() {
        Kind::PointerType => "pointer to ",
        Kind::ReferenceType => "reference to ",
        Kind::RvalueReferenceType => "rvalue reference to ",
        _ => return None,
    })
}

/// A token of an old compiler's name.
fn legacy(part: &Part<NodeRef<'_>>, rest: &[u8]) -> Option<(usize, String, Paint)> {
    let qualifier = |text: &str| Some((1, text.trim_end().to_string(), Paint::Qualifier));
    let text = part.node.text().unwrap_or_default();
    if rest.starts_with(b"__") {
        return Some((2, "end of the name".to_string(), Paint::Dim));
    }
    match (part.node.kind(), rest) {
        (Kind::UnqualifiedName, _) if rest.iter().all(u8::is_ascii_digit) => {
            Some((rest.len(), "length of the name".to_string(), Paint::Dim))
        }
        (Kind::PointerType, [b'P', ..]) | (Kind::ReferenceType, [b'R', ..]) => {
            qualifier(pointer(part.node)?)
        }
        (Kind::QualifiedType, _) => qualifier(text),
        (Kind::Function, b"F") => Some((1, "function".to_string(), Paint::Dim)),
        _ => None,
    }
}

/// A token of a name of the Itanium ABI.
fn itanium(part: &Part<NodeRef<'_>>, at: usize, rest: &[u8]) -> Option<(usize, String, Paint)> {
    let node = part.node;
    let kind = node.kind();
    let text = node.text().unwrap_or_default();
    let is_start = at == part.range.start;
    let dim = |len: usize, text: &str| Some((len, text.to_string(), Paint::Dim));
    let quals = |len: usize, text: &str| Some((len, text.trim_end().to_string(), Paint::Qualifier));
    let first = *rest.first()?;

    // `S0_` or `T_`, for a part that was written before.
    let index = rest
        .iter()
        .skip(1)
        .take_while(|byte| byte.is_ascii_alphanumeric())
        .count();
    if matches!(first, b'S' | b'T') && rest.get(index + 1) == Some(&b'_') {
        let children: Vec<NodeRef<'_>> = node.children().iter().collect();
        let nodes = if part.references.is_empty() && kind == Kind::Parameter {
            &children
        } else {
            &part.references
        };
        if let Some(nodes) = nodes.get(..1) {
            return Some((index + 2, reference(nodes), Paint::Reference));
        }
    }
    if first == b'E' && !is_start {
        let end = |text: &str| dim(1, text);
        return match kind {
            // The range of a name without its own parameters ends before the letter.
            Kind::NestedName | Kind::Function => end("end of the qualified name"),
            Kind::TemplateArgs | Kind::Pack => end("end of the template arguments"),
            Kind::LocalName => end("end of the function around it"),
            Kind::FunctionType => end("end of the function type"),
            Kind::Literal | Kind::Expression | Kind::Decltype => end("end"),
            Kind::Lambda => dim(rest.len(), "end of the lambda"),
            _ if node
                .children()
                .iter()
                .any(|child| matches!(child.kind(), Kind::NestedName | Kind::Name)) =>
            {
                end("end of the qualified name")
            }
            _ => None,
        };
    }
    if kind == Kind::NestedName {
        return match first {
            b'N' if is_start => dim(1, "qualified name"),
            b'K' => quals(1, "const member function"),
            b'V' => quals(1, "volatile member function"),
            b'r' => quals(1, "restrict member function"),
            b'R' => quals(1, "member function of an lvalue (&)"),
            b'O' => quals(1, "member function of an rvalue (&&)"),
            _ => None,
        };
    }
    if kind == Kind::DotSuffix && rest == text.as_bytes() {
        return Some((
            rest.len(),
            "added by the compiler".to_string(),
            Paint::Suffix,
        ));
    }
    if kind == Kind::AbiTag {
        return Some((rest.len(), format!("ABI tag {text}"), Paint::Qualifier));
    }
    if kind == Kind::Literal && !is_start {
        return Some((
            rest.iter().take_while(|byte| **byte != b'E').count(),
            text.to_string(),
            Paint::Plain,
        ));
    }
    if is_start { opening(node, rest) } else { None }
}

/// The first token of a part of a name of the Itanium ABI, which tells its kind.
fn opening(node: NodeRef<'_>, rest: &[u8]) -> Option<(usize, String, Paint)> {
    let text = node.text().unwrap_or_default();
    let dim = |len: usize, text: &str| Some((len, text.to_string(), Paint::Dim));
    let quals = |len: usize, text: &str| Some((len, text.trim_end().to_string(), Paint::Qualifier));
    match (node.kind(), *rest.first()?) {
        (Kind::PointerType, b'P')
        | (Kind::ReferenceType, b'R')
        | (Kind::RvalueReferenceType, b'O') => quals(1, pointer(node)?),
        (Kind::QualifiedType, b'K' | b'V' | b'r') => quals(
            rest.iter()
                .take_while(|byte| matches!(byte, b'K' | b'V' | b'r'))
                .count(),
            text,
        ),
        (Kind::UnqualifiedName | Kind::Name, b'L') => dim(1, "internal to its file"),
        (Kind::TemplateArgs, b'I') => dim(1, "template arguments"),
        (Kind::Pack, b'J') => dim(1, "pack of template arguments"),
        (Kind::Pack, b'D') => quals(2, "each of"),
        (Kind::LocalName, b'Z') => dim(1, "inside a function"),
        (Kind::Lambda, b'U') => dim(2, "lambda, which takes"),
        (Kind::MemberPointerType, b'M') => quals(1, "pointer to a member of"),
        (Kind::ArrayType, b'A') => quals(rest.len(), &format!("array of {text}")),
        (Kind::VectorType, b'D') => quals(rest.len(), &format!("vector of {text}")),
        (Kind::VendorExtQualifier, b'U') => quals(rest.len(), text),
        (Kind::ComplexType, b'C') => quals(1, "complex"),
        (Kind::ComplexType, b'G') => quals(1, "imaginary"),
        (Kind::Literal, b'L') => dim(1, "value of type"),
        (Kind::FunctionType, _) => {
            let len = rest.iter().take_while(|byte| **byte != b'F').count() + 1;
            let qualifier = if rest.starts_with(b"K") {
                "const function"
            } else {
                "function"
            };
            quals(len + usize::from(rest.get(len) == Some(&b'Y')), qualifier)
        }
        (Kind::VTable, _) => quals(rest.len(), "vtable for"),
        (Kind::Vtt, _) => quals(rest.len(), "VTT for"),
        (Kind::TypeInfo, _) => quals(rest.len(), "typeinfo for"),
        (Kind::TypeInfoName, _) => quals(rest.len(), "typeinfo name for"),
        (Kind::GuardVariable, _) => quals(rest.len(), "guard variable for"),
        (Kind::Thunk, _) => quals(rest.len(), &format!("thunk, {text}, to")),
        (Kind::Decltype, b'D') => quals(2, "decltype of"),
        _ => None,
    }
}

/// What can be said of letters whose meaning is not known: `part of a requirement`.
fn part_of(node: NodeRef<'_>) -> String {
    let kind = words(&format!("{:?}", node.kind()));
    node.text().map_or_else(
        || format!("part of the {kind}"),
        |text| format!("part of the {kind} {}", escaped(text.as_bytes())),
    )
}
