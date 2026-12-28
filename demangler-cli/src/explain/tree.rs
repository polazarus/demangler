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
    match ast {
        AstRef::Cpp(ast) => write_node(out, style, ast.root()),
        AstRef::Rust(ast) => write_node(out, style, ast.root()),
        AstRef::Swift(ast) => write_node(out, style, ast.root()),
        AstRef::Go(ast) => write_node(out, style, ast.root()),
        AstRef::ObjC(ast) => write_node(out, style, ast.root()),
        AstRef::KotlinNative(ast) => write_node(out, style, ast.root()),
        AstRef::D(ast) => write_node(out, style, ast.root()),
        AstRef::Jni(ast) => write_node(out, style, ast.root()),
        AstRef::Ada(ast) => write_node(out, style, ast.root()),
        AstRef::Fortran(ast) => write_node(out, style, ast.root()),
        AstRef::Delphi(ast) => write_node(out, style, ast.root()),
        AstRef::OCaml(ast) => write_node(out, style, ast.root()),
        _ => Ok(()),
    }
}

fn write_node<'t>(
    out: &mut (impl Write + ?Sized),
    style: Style,
    root: impl Node<'t>,
) -> io::Result<()> {
    // The lines that may still be written.
    let mut left = MOST;
    let mut open = vec![(root, 0_usize)];
    while let Some((node, level)) = open.pop() {
        let Some(rest) = left.checked_sub(1) else {
            return writeln!(out, "  ...");
        };
        left = rest;
        let kind = words(&format!("{:?}", node.kind()));
        write!(out, "  {:1$}{kind}", "", 2 * level.min(DEEPEST))?;
        if let Some(text) = node.text_bytes().filter(|text| !text.is_empty()) {
            out.write_all(b": ")?;
            let paint = match kind.as_str() {
                "module" | "package" | "class" | "scope" | "unit" | "path" => Paint::Scope,
                "name" | "identifier" | "selector" | "member" => Paint::Name,
                _ => Paint::Type,
            };
            write_painted(out, style.color, paint, &escaped(text))?;
        }
        out.write_all(b"\n")?;
        // What cannot be written is not worth keeping.
        let children = node.children().take(left + 1);
        let first = open.len();
        open.extend(children.map(|child| (child, level + 1)));
        if let Some(added) = open.get_mut(first..) {
            added.reverse();
        }
    }
    Ok(())
}
