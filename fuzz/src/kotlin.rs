//! Kotlin/Native names, as `refs/kotlin-native.md` describes them.

use crate::pick;
use arbitrary::Arbitrary;
use std::fmt;

/// `kfun:<path>#<name><signature>`, or one of the other prefixes.
#[derive(Arbitrary, Debug)]
pub enum Symbol {
    Function(Function),
    Type(Type),
    Named(u8, Vec<u8>, bool),
}

#[derive(Arbitrary, Debug)]
pub struct Function {
    path: Vec<u8>,
    name: u8,
    markers: u8,
    receiver: Option<(bool, Type)>,
    context: Option<Vec<Type>>,
    params: Vec<Type>,
    generics: Vec<Vec<Type>>,
    result: Option<Type>,
    platform: bool,
    suffix: u8,
}

#[derive(Arbitrary, Debug)]
pub enum Type {
    Class {
        path: Vec<u8>,
        args: Vec<Arg>,
        nullable: bool,
        vararg: bool,
    },
    Param(u8, u8, bool),
    Flexible(Box<Type>, Box<Type>),
    Dynamic,
    Error,
}

#[derive(Arbitrary, Debug)]
pub enum Arg {
    Star,
    Type(u8, Type),
}

const WORDS: [&str; 8] = [
    "a",
    "kotlin",
    "Foo",
    "x1",
    "collections",
    "<init>",
    "Companion",
    "caf\u{e9}",
];

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Function(function) => write!(f, "{function}"),
            Self::Type(ty) => write!(f, "ktype:{ty}"),
            Self::Named(kind, words, internal) => {
                let kinds = [
                    "kclass:",
                    "kproperty:",
                    "_kobj:",
                    "kfield:",
                    "ktypealias:",
                    "kpackage:",
                    "knamespace:",
                    "__kvar:",
                ];
                f.write_str(pick(&kinds, *kind))?;
                path(words, f)?;
                f.write_str(if *internal { "#internal" } else { "" })
            }
        }
    }
}

fn path(words: &[u8], f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("top")?;
    words
        .iter()
        .try_for_each(|word| write!(f, ".{}", pick(&WORDS, *word)))
}

fn separated<T: fmt::Display>(
    items: &[T],
    separator: &str,
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    for (index, item) in items.iter().enumerate() {
        f.write_str(if index > 0 { separator } else { "" })?;
        write!(f, "{item}")?;
    }
    Ok(())
}

impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("kfun:")?;
        path(&self.path, f)?;
        write!(f, "#{}", pick(&WORDS, self.name))?;
        let markers = ["", "", "", "#static", "#suspend", "#static#suspend"];
        f.write_str(pick(&markers, self.markers))?;
        if let Some((spelled, ty)) = &self.receiver {
            write!(f, "{}{ty}", if *spelled { "__at__" } else { "@" })?;
        }
        for params in self.context.iter().chain([&self.params]) {
            f.write_str("(")?;
            separated(params, ";", f)?;
            f.write_str(")")?;
        }
        f.write_str("{")?;
        for (index, bounds) in self.generics.iter().enumerate() {
            write!(f, "{}{index}§<", if index > 0 { ";" } else { "" })?;
            separated(bounds, "&", f)?;
            f.write_str(">")?;
        }
        f.write_str("}")?;
        if let Some(ty) = &self.result {
            write!(f, "{ty}")?;
        }
        f.write_str(if self.platform { "%jvm" } else { "" })?;
        let suffixes = [
            "",
            "",
            "",
            "-trampoline",
            "-impl",
            "#internal",
            "-12:3",
            ".1",
        ];
        f.write_str(pick(&suffixes, self.suffix))
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Class {
                path: words,
                args,
                nullable,
                vararg,
            } => {
                f.write_str("kotlin")?;
                for word in words {
                    // `<` starts the arguments of a type.
                    let word = pick(&WORDS, *word).trim_matches(['<', '>']);
                    write!(f, ".{word}")?;
                }
                if !args.is_empty() {
                    f.write_str("<")?;
                    separated(args, ",", f)?;
                    f.write_str(">")?;
                }
                f.write_str(if *nullable { "?" } else { "" })?;
                f.write_str(if *vararg { "..." } else { "" })
            }
            Self::Param(container, index, nullable) => {
                write!(f, "{container}:{index}{}", if *nullable { "?" } else { "" })
            }
            Self::Flexible(lower, upper) => write!(f, "[{lower}~{upper}]"),
            Self::Dynamic => f.write_str("<dynamic>"),
            Self::Error => f.write_str("<ERROR CLASS>"),
        }
    }
}

impl fmt::Display for Arg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Star => f.write_str("*"),
            Self::Type(variance, ty) => {
                write!(f, "{}{ty}", pick(&["", "", "out|", "in|"], *variance))
            }
        }
    }
}
