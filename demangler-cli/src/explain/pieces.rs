//! Which part of a tree each byte of a name belongs to.
//!
//! A tree tells the range of each of its parts, but not of the letters between them,
//! such as the `N` and `E` around a qualified name. A byte belongs to the innermost
//! part whose range has it; the part's kind then tells what its own letters mean.
//!
//! A part that the name refers back to is in the tree at each place, with the range
//! where it was written first. Such a range is outside of the part around it.

use std::cmp::Reverse;
use std::ops::Range;

use demangler::Node;

use super::words;
use crate::color::{Paint, escaped};

/// The most parts of one name that are looked at.
const MOST: usize = 20_000;

/// The most parts that are looked at to name a part.
const NAMED: usize = 32;

/// Some bytes of the name, and what they mean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// The first byte.
    pub start: usize,
    /// One past the last byte.
    pub end: usize,
    /// How deep the piece is nested.
    pub level: usize,
    /// What the piece means.
    pub meaning: String,
    /// The colour of the piece.
    pub paint: Paint,
}

impl Piece {
    pub fn new(start: usize, end: usize, meaning: &str, paint: Paint) -> Self {
        Self {
            start,
            end,
            level: 0,
            meaning: escaped(meaning.as_bytes()),
            paint,
        }
    }

    /// The piece, `by` bytes further.
    pub const fn moved(mut self, by: usize) -> Self {
        self.start += by;
        self.end += by;
        self
    }
}

/// A part of the tree at the place where it is written.
#[derive(Debug)]
pub struct Part<N> {
    pub node: N,
    pub range: Range<usize>,
    /// The index of the part around it; its own index at the root.
    pub parent: usize,
    /// The parts inside that were written before.
    pub references: Vec<N>,
    /// True when it has no part of its own inside.
    pub is_leaf: bool,
    /// What its first piece starts with, such as `returns: `.
    pub note: String,
    level: usize,
    has_letters: bool,
}

/// A run of bytes that belong to the same part.
#[derive(Debug, Clone)]
pub struct Run {
    pub part: usize,
    pub range: Range<usize>,
}

/// A node that knows where it was written.
pub trait Placed<'t>: Node<'t> {
    /// The bytes of the name that the node was parsed from.
    fn range(self) -> Option<Range<usize>>;

    /// What the pieces of a child start with, such as `returns: `.
    fn note(self, index: usize, child: Self) -> Option<String>;

    /// The name of the node by itself.
    fn own_text(self) -> Option<String>;

    /// The text between the names of the children, if the node is a path.
    fn is_path(self) -> bool;

    /// True for a part whose letters do not nest what is inside, such as a function.
    fn is_flat(self) -> bool;
}

/// The parts of a tree that are where they are written, each before those inside.
///
/// `None` when a part has no range, or there are too many.
pub fn parts<'t, N: Placed<'t>>(root: N, len: usize) -> Option<Vec<Part<N>>> {
    let range = root.range().filter(|range| range.end <= len)?;
    let mut parts = vec![Part {
        node: root,
        range,
        parent: 0,
        references: Vec::new(),
        is_leaf: true,
        note: String::new(),
        level: 0,
        has_letters: false,
    }];
    // The parts whose children are still to do. A stack, since a name can nest deeper
    // than the program's own.
    let mut open = vec![0];
    while let Some(index) = open.pop() {
        let (node, outer) = {
            let part = parts.get(index)?;
            (part.node, part.range.clone())
        };
        let mut taken: Vec<Range<usize>> = Vec::new();
        let mut inner = Vec::new();
        let mut references = Vec::new();
        for (at, child) in node.children().enumerate() {
            if parts.len() + inner.len() + references.len() >= MOST {
                return None;
            }
            let mut range = child.range()?;
            // A reference to a whole parameter starts where that parameter does.
            if let Some(last) = taken.last()
                && range.start < last.end
                && range.end > last.end
                && last.start == range.start
            {
                range.start = last.end;
            }
            let is_inside = outer.start <= range.start && range.end <= outer.end;
            // Several levels of a path can have the range of the whole.
            let is_whole = range == outer;
            let overlaps = taken
                .iter()
                .any(|other| range.start < other.end && other.start < range.end);
            if !is_inside || range.is_empty() || (overlaps && !is_whole) {
                references.push(child);
                continue;
            }
            if !is_whole {
                taken.push(range.clone());
            }
            inner.push(Part {
                node: child,
                range,
                parent: index,
                references: Vec::new(),
                is_leaf: true,
                note: node.note(at, child).unwrap_or_default(),
                level: 0,
                has_letters: false,
            });
        }
        let part = parts.get_mut(index)?;
        part.is_leaf = inner.is_empty() && references.is_empty();
        part.references = references;
        let first = parts.len();
        parts.extend(inner);
        open.extend(first..parts.len());
    }
    Some(parts)
}

/// The length, the meaning and the colour of some letters of a part.
pub type Token = (usize, String, Paint);

/// Letters that only hold the name together.
#[expect(clippy::unnecessary_wraps, reason = "the arms of the callers' matches")]
pub fn dim(len: usize, text: &str) -> Option<Token> {
    Some((len, text.to_string(), Paint::Dim))
}

/// Letters that qualify what follows.
#[expect(clippy::unnecessary_wraps, reason = "the arms of the callers' matches")]
pub fn quals(len: usize, text: &str) -> Option<Token> {
    Some((len, text.trim_end().to_string(), Paint::Qualifier))
}

/// What can be said of letters whose meaning is not known: `part of the impl`.
pub fn part_of<'t>(node: impl Node<'t>) -> String {
    format!("part of the {}", words(&format!("{:?}", node.kind())))
}

/// The pieces of a name, as they are found.
pub struct Pieces<'p, N> {
    name: &'p [u8],
    parts: &'p [Part<N>],
    pub list: Vec<Piece>,
}

impl<'p, N: Copy> Pieces<'p, N> {
    pub const fn new(name: &'p [u8], parts: &'p [Part<N>]) -> Self {
        Self {
            name,
            parts,
            list: Vec::new(),
        }
    }

    /// Where the last piece ends, or `start` if there is none.
    pub fn end(&self, start: usize) -> usize {
        self.list.last().map_or(start, |piece| piece.end)
    }

    /// Add a piece of the part `index`, with the notes of the parts that start here.
    pub fn add(&mut self, index: usize, range: Range<usize>, meaning: &str, paint: Paint) {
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
        piece.level = self.parts.get(index).map_or(0, |part| part.level);
        self.list.push(piece);
    }

    /// Add the letters of the part `index` in `range`, one token after the other.
    ///
    /// `token` tells the first one of the letters it is given, which are at an offset.
    pub fn add_letters(
        &mut self,
        index: usize,
        range: Range<usize>,
        token: impl Fn(usize, &[u8]) -> Token,
    ) -> Option<()> {
        let mut at = range.start;
        while at < range.end {
            let rest = self.name.get(at..range.end)?;
            let (len, meaning, paint) = token(at, rest);
            let end = at + len.clamp(1, rest.len());
            self.add(index, at..end, &meaning, paint);
            at = end;
        }
        Some(())
    }
}

/// The runs of bytes of a name of `len` bytes, each with its innermost part.
pub fn runs<'t, N: Placed<'t>>(parts: &mut [Part<N>], len: usize) -> Vec<Run> {
    // The smallest part is the last to take its bytes, and of equal ones the innermost,
    // which is after those around it.
    let mut order: Vec<(usize, &Part<N>)> = parts.iter().enumerate().collect();
    order.sort_by_key(|(_, part)| Reverse(part.range.len()));
    let mut owners: Vec<Option<usize>> = vec![None; len];
    for (index, part) in order {
        if let Some(bytes) = owners.get_mut(part.range.clone()) {
            bytes.fill(Some(index));
        }
    }
    let mut runs: Vec<Run> = Vec::new();
    for (at, owner) in owners.into_iter().enumerate() {
        let Some(owner) = owner else { continue };
        match runs.last_mut() {
            Some(run) if run.part == owner && run.range.end == at => run.range.end = at + 1,
            _ => runs.push(Run {
                part: owner,
                range: at..at + 1,
            }),
        }
    }
    for run in &runs {
        if let Some(part) = parts.get_mut(run.part) {
            part.has_letters = !part.is_leaf && !part.node.is_flat();
        }
    }
    set_levels(parts);
    runs
}

/// How deep each part is nested. Parts that start at the same byte are at one level.
fn set_levels<N>(parts: &mut [Part<N>]) {
    for index in 1..parts.len() {
        let Some(part) = parts.get(index) else {
            continue;
        };
        let Some(outer) = parts.get(part.parent) else {
            continue;
        };
        let same_start = outer.range.start == part.range.start;
        let level = outer.level + usize::from(!same_start && outer.has_letters);
        let has_letters = part.has_letters || (same_start && outer.has_letters);
        if let Some(part) = parts.get_mut(index) {
            part.level = level;
            part.has_letters = has_letters;
        }
    }
}

/// The name of a part that was written before, and where: `app::Cache (seen at 4)`.
pub fn reference<'t, N: Placed<'t>>(nodes: &[N]) -> String {
    let mut left = NAMED;
    let names: Option<Vec<String>> = nodes.iter().map(|node| name(*node, &mut left)).collect();
    let mut left = NAMED;
    let at = nodes
        .iter()
        .filter_map(|node| {
            if names.is_some() {
                first_byte(*node, &mut left)
            } else {
                Some(node.range()?.start)
            }
        })
        .min();
    match (names, at) {
        (Some(names), Some(at)) => format!("{} (seen at {at})", names.join("::")),
        (None, Some(at)) => format!("same as at {at}"),
        (Some(names), None) => names.join("::"),
        (None, None) => "a part seen before".to_string(),
    }
}

/// The name of a node: its own text, or that of its path.
pub fn name<'t, N: Placed<'t>>(node: N, left: &mut usize) -> Option<String> {
    *left = left.checked_sub(1)?;
    if let Some(text) = node.own_text() {
        return Some(text);
    }
    let mut children = node.children();
    if node.is_path() {
        let names: Option<Vec<String>> = children.map(|child| name(child, left)).collect();
        return names.map(|names| names.join("::"));
    }
    // A node that only wraps another.
    let only = children.next()?;
    match (children.next(), node.text_bytes()) {
        (None, None) => name(only, left),
        _ => None,
    }
}

/// The first byte of the names in a node.
fn first_byte<'t, N: Placed<'t>>(node: N, left: &mut usize) -> Option<usize> {
    *left = left.checked_sub(1)?;
    let mut first = None;
    for child in node.children() {
        let at = first_byte(child, left);
        first = match (first, at) {
            (Some(first), Some(at)) => Some(usize::min(first, at)),
            (first, at) => first.or(at),
        };
    }
    first.or_else(|| Some(node.range()?.start))
}
