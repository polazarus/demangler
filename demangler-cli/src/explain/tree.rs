//! The parts of a name whose tree does not tell where they are.

use std::io::{self, Write};

use demangler::{AstRef, Demangled, Node};

use super::{DEEPEST, Style, words};
use crate::color::{Paint, escaped, write_painted};

/// The most lines written for one name.
const MOST: usize = 2_000;

/// Write the parts of the name, each under the one around it.
pub fn write(
    out: &mut (impl Write + ?Sized),
    style: Style,
    symbol: &[u8],
    demangled: &Demangled<'_>,
) -> io::Result<()> {
    writeln!(out, "  {}", escaped(symbol))?;
    let Some(ast) = demangled.ast() else {
        return Ok(());
    };
    let mut left = MOST;
    let mut tree = Tree {
        out,
        style,
        left: &mut left,
    };
    match ast {
        AstRef::Cpp(ast) => tree.node(ast.root(), 0),
        AstRef::Rust(ast) => tree.node(ast.root(), 0),
        AstRef::Swift(ast) => tree.node(ast.root(), 0),
        AstRef::Go(ast) => tree.node(ast.root(), 0),
        AstRef::ObjC(ast) => tree.node(ast.root(), 0),
        AstRef::KotlinNative(ast) => tree.node(ast.root(), 0),
        AstRef::D(ast) => tree.node(ast.root(), 0),
        AstRef::Jni(ast) => tree.node(ast.root(), 0),
        AstRef::Ada(ast) => tree.node(ast.root(), 0),
        AstRef::Fortran(ast) => tree.node(ast.root(), 0),
        AstRef::Delphi(ast) => tree.node(ast.root(), 0),
        AstRef::OCaml(ast) => tree.node(ast.root(), 0),
        _ => Ok(()),
    }
}

struct Tree<'w, W: Write + ?Sized> {
    out: &'w mut W,
    style: Style,
    /// The lines that may still be written.
    left: &'w mut usize,
}

impl<W: Write + ?Sized> Tree<'_, W> {
    fn node<'t>(&mut self, node: impl Node<'t>, level: usize) -> io::Result<()> {
        let mut open = vec![(node, level)];
        while let Some((node, level)) = open.pop() {
            let Some(left) = self.left.checked_sub(1) else {
                return writeln!(self.out, "  ...");
            };
            *self.left = left;
            let kind = words(&format!("{:?}", node.kind()));
            write!(self.out, "  {:1$}{kind}", "", 2 * level.min(DEEPEST))?;
            if let Some(text) = node.text_bytes().filter(|text| !text.is_empty()) {
                self.out.write_all(b": ")?;
                let paint = match kind.as_str() {
                    "module" | "package" | "class" | "scope" | "unit" | "path" => Paint::Scope,
                    "name" | "identifier" | "selector" | "member" => Paint::Name,
                    _ => Paint::Type,
                };
                write_painted(self.out, self.style.color, paint, &escaped(text))?;
            }
            self.out.write_all(b"\n")?;
            // What cannot be written is not worth keeping.
            let children = node.children().take(*self.left + 1);
            let first = open.len();
            open.extend(children.map(|child| (child, level + 1)));
            if let Some(added) = open.get_mut(first..) {
                added.reverse();
            }
        }
        Ok(())
    }
}
