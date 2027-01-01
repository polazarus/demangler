//! The languages whose names are lists of parts: no type holds another, or the
//! parser only looks for the end of it.

use crate::pick;
use arbitrary::Arbitrary;
use demangler::Scheme;
use std::fmt;

#[derive(Arbitrary, Debug)]
pub enum Symbol {
    Rust(Vec<Rust>, u32, u8),
    ObjCMethod(bool, u8, Option<u8>, Vec<u8>),
    ObjCData(u8, u8, u8),
    Go(Go),
    Jni(Vec<Java>, Java, Option<Vec<JavaType>>),
    Ada(Vec<Ada>, u8, Option<u8>, u8),
    Fortran(Vec<u8>, u8, u8),
    Delphi(Delphi),
    OCaml(Vec<OCaml>, OCaml, u8, u8),
}

/// Pieces of one element of a path.
#[derive(Arbitrary, Debug)]
pub struct Rust(Vec<u8>);

#[derive(Arbitrary, Debug)]
pub enum Go {
    Function {
        package: u8,
        receiver: Option<(bool, GoType)>,
        name: u8,
        args: Vec<GoType>,
        suffixes: Vec<u8>,
        abi: u8,
    },
    Type(u8, GoType),
    Table(u8, GoType, GoType),
    Special(u8, u8),
    Gccgo(Vec<u8>, Vec<u8>),
}

#[derive(Arbitrary, Debug)]
pub enum GoType {
    Name(u8, u8),
    Pointer(Box<GoType>),
    Slice(Box<GoType>),
    Map(Box<GoType>, Box<GoType>),
    Function(Vec<GoType>, Box<GoType>),
    Struct(Vec<(u8, GoType)>),
    Generic(u8, Vec<GoType>),
}

#[derive(Arbitrary, Debug)]
pub struct Java(u8, Option<u8>);

#[derive(Arbitrary, Debug)]
pub enum JavaType {
    Primitive(u8),
    Object(Vec<Java>),
    Array(Box<JavaType>),
}

#[derive(Arbitrary, Debug)]
pub enum Ada {
    Name(u8),
    Task(u8),
    Operator(u8),
}

#[derive(Arbitrary, Debug)]
pub struct Delphi {
    kind: u8,
    unit: Pascal,
    scopes: Vec<Pascal>,
    name: u8,
    params: Vec<(u8, Pascal)>,
    result: Option<Pascal>,
}

#[derive(Arbitrary, Debug)]
pub struct Pascal(u8, Option<u8>);

#[derive(Arbitrary, Debug)]
pub struct OCaml(u8, Option<u8>);

const WORDS: [&str; 8] = ["a", "foo", "bar", "x1", "my_name", "vector", "t", "main"];
/// The same, as types and modules are spelled.
const NAMES: [&str; 8] = ["A", "Foo", "BAR", "X1", "My_name", "Vector", "T", "Main"];

impl Symbol {
    /// Each of these is of one scheme only.
    #[must_use]
    pub const fn scheme(&self) -> Scheme {
        match self {
            Self::Rust(..) => Scheme::RustLegacy,
            Self::ObjCMethod(..) | Self::ObjCData(..) => Scheme::ObjC,
            Self::Go(_) => Scheme::Go,
            Self::Jni(..) => Scheme::Jni,
            Self::Ada(..) => Scheme::Ada,
            Self::Fortran(..) => Scheme::Fortran,
            Self::Delphi(_) => Scheme::Delphi,
            Self::OCaml(..) => Scheme::OCaml,
        }
    }
}

/// Write `items`, with `separator` between them.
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

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rust(path, hash, suffix) => {
                f.write_str("_ZN")?;
                for element in path {
                    write!(f, "{element}")?;
                }
                f.write_str(if path.is_empty() { "3foo" } else { "" })?;
                let hash = u64::from(*hash).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                write!(f, "17h{hash:016x}E")?;
                f.write_str(pick(&["", "", "", ".llvm.123", ".cold"], *suffix))
            }
            Self::ObjCMethod(is_class, class, category, selector) => {
                f.write_str(if *is_class { "+[" } else { "-[" })?;
                f.write_str(pick(&NAMES, *class))?;
                if let Some(category) = category {
                    write!(f, "({})", pick(&NAMES, *category))?;
                }
                f.write_str(" ")?;
                match selector.as_slice() {
                    [] => f.write_str("init")?,
                    [word] => f.write_str(pick(&WORDS, *word))?,
                    words => words
                        .iter()
                        .try_for_each(|word| write!(f, "{}:", pick(&WORDS, *word)))?,
                }
                f.write_str("]")
            }
            Self::ObjCData(kind, class, member) => {
                let kinds = [
                    "_OBJC_CLASS_$_",
                    "OBJC_METACLASS_$_",
                    "__OBJC_CLASS_RO_$_",
                    "__OBJC_PROTOCOL_$_",
                    "_OBJC_EHTYPE_$_",
                    "__OBJC_$_PROP_LIST_",
                    "__OBJC_$_INSTANCE_METHODS_",
                    "__objc_class_name_",
                    "OBJC_IVAR_$_",
                    "__OBJC_$_CATEGORY_",
                ];
                let (kind, class) = (pick(&kinds, *kind), pick(&NAMES, *class));
                let member = pick(&WORDS, *member);
                match kind {
                    "OBJC_IVAR_$_" => write!(f, "{kind}{class}.{member}"),
                    "__OBJC_$_CATEGORY_" => write!(f, "{kind}{class}_$_{member}"),
                    _ => write!(f, "{kind}{class}"),
                }
            }
            Self::Go(go) => write!(f, "{go}"),
            Self::Jni(path, method, signature) => {
                f.write_str("Java_top")?;
                path.iter().try_for_each(|name| write!(f, "_{name}"))?;
                write!(f, "_{method}")?;
                if let Some(signature) = signature {
                    f.write_str("__")?;
                    separated(signature, "", f)?;
                }
                Ok(())
            }
            Self::Ada(path, suffix, overload, copy) => {
                f.write_str(pick(&["", "_ada_", "ada__"], *copy / 4))?;
                f.write_str("pkg")?;
                path.iter().try_for_each(|part| write!(f, "__{part}"))?;
                let suffixes = ["", "", "", "TKB", "_E", "N", "P", "___elabb", "_B4s", "DF"];
                f.write_str(pick(&suffixes, *suffix))?;
                if let Some(overload) = overload {
                    write!(f, "__{overload}Xnb")?;
                }
                f.write_str(pick(&["", "", ".cold", ".part.0"], *copy))
            }
            Self::Fortran(modules, member, kind) => {
                let member = pick(&WORDS, *member);
                if modules.is_empty() {
                    return write!(f, "{}_", member.replace('_', ""));
                }
                let modules: Vec<_> = modules.iter().map(|word| pick(&WORDS, *word)).collect();
                let module = modules.join(".");
                match pick(&["", "", "vtab", "def_init", "copy", "final"], *kind) {
                    "" => write!(f, "__{module}_MOD_{member}"),
                    tag => write!(f, "__{module}_MOD___{tag}_{module}_{}", {
                        let mut name = member.to_owned();
                        name[..1].make_ascii_uppercase();
                        name
                    }),
                }
            }
            Self::Delphi(delphi) => write!(f, "{delphi}"),
            Self::OCaml(modules, member, kind, number) => {
                f.write_str("camlTop")?;
                let separator = pick(&["__", "__", "."], *kind);
                for OCaml(word, escape) in modules {
                    let module = OCaml(0, *escape);
                    write!(f, "{separator}{}{module}", pick(&NAMES, *word))?;
                }
                let separator = if separator == "." { "." } else { "__" };
                match pick(&["v", "v", "v", "entry", "frametable", "n"], *kind / 3) {
                    "v" => write!(f, "{separator}{member}_{number}"),
                    "n" => write!(f, "{separator}{number}"),
                    marker => write!(f, "{separator}{marker}"),
                }
            }
        }
    }
}

impl fmt::Display for Rust {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pieces = [
            "foo", "Bar", "..", ".", "$LT$", "$GT$", "$RF$", "$BP$", "$C$", "$LP$", "$RP$", "$SP$",
            "$u20$", "$u7b$", "$u7d$", "$u27$", "$u1f600$", "$u7$", "$XX$", "as", "impl", "_", "h",
            "0f",
        ];
        let element: String = self.0.iter().map(|piece| pick(&pieces, *piece)).collect();
        // The compiler writes `_` before what would not start an identifier.
        match element.as_bytes().first() {
            None => f.write_str("3top"),
            Some(b'$') => write!(f, "{}_{element}", element.len() + 1),
            Some(byte) if byte.is_ascii_digit() => write!(f, "{}_{element}", element.len() + 1),
            Some(_) => write!(f, "{}{element}", element.len()),
        }
    }
}

const PACKAGES: [&str; 6] = [
    "main",
    "fmt",
    "net/http",
    "github.com/a/b",
    "gopkg.in/x%2ev1",
    "internal/abi",
];

impl fmt::Display for Go {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Function {
                package,
                receiver,
                name,
                args,
                suffixes,
                abi,
            } => {
                write!(f, "{}.", pick(&PACKAGES, *package))?;
                if let Some((pointer, ty)) = receiver {
                    write!(f, "({}{ty}).", if *pointer { "*" } else { "" })?;
                }
                f.write_str(pick(&NAMES, *name))?;
                if !args.is_empty() {
                    f.write_str("[")?;
                    separated(args, ",", f)?;
                    f.write_str("]")?;
                }
                let all = [
                    ".func1",
                    ".1",
                    ".gowrap2",
                    ".deferwrap1",
                    "-range3",
                    "-fm",
                    ".Inlined",
                    ".(*T).Method",
                    ".jump4",
                    ".args_stackmap",
                    "·f",
                    ".a/b.C",
                ];
                for suffix in suffixes {
                    f.write_str(pick(&all, *suffix))?;
                }
                f.write_str(pick(&["", "", ".abi0", ".abiinternal", "<1>"], *abi))
            }
            Self::Type(kind, ty) => {
                let kinds = [
                    "type:",
                    "type:*",
                    "type:.eq.",
                    "type:.hash.",
                    "type.",
                    "type:.namedata.",
                    "type:noalg.",
                    "go.shape.",
                ];
                write!(f, "{}{ty}", pick(&kinds, *kind))
            }
            Self::Table(kind, concrete, interface) => {
                write!(
                    f,
                    "{}{concrete},{interface}",
                    pick(&["go:itab.", "go.itab."], *kind)
                )
            }
            Self::Special(kind, payload) => {
                let kinds = [
                    "go:string.",
                    "go.func.",
                    "go:cuinfo.producer.",
                    "$f64.",
                    "go:info.",
                ];
                write!(f, "{}{payload:02x}", pick(&kinds, *kind))
            }
            Self::Gccgo(path, suffixes) => {
                let names = ["main", "Foo", "a_0b", "x_u00e9", "glob", "T_x2e"];
                f.write_str("go_0pkg")?;
                for name in path {
                    write!(f, ".{}", pick(&names, *name))?;
                }
                let all = [
                    "f", "d", "p", "eq", "stub", "func1", "init0", "thunk2", "types",
                ];
                for suffix in suffixes {
                    write!(f, "..{}", pick(&all, *suffix))?;
                }
                f.write_str(if suffixes.is_empty() { "..f" } else { "" })
            }
        }
    }
}

impl fmt::Display for GoType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(package, name) => match package {
                0..64 => f.write_str(pick(&["int", "string", "error", "go.shape.int"], *name)),
                _ => write!(f, "{}.{}", pick(&PACKAGES, *package), pick(&NAMES, *name)),
            },
            Self::Pointer(to) => write!(f, "*{to}"),
            Self::Slice(of) => write!(f, "[]{of}"),
            Self::Map(key, value) => write!(f, "map[{key}]{value}"),
            Self::Function(params, result) => {
                f.write_str("func(")?;
                separated(params, ", ", f)?;
                write!(f, ") {result}")
            }
            Self::Struct(fields) => {
                f.write_str("struct {")?;
                for (name, ty) in fields {
                    write!(f, " {} {ty};", pick(&NAMES, *name))?;
                }
                f.write_str(" }")
            }
            Self::Generic(name, args) => {
                write!(f, "main.{}[", pick(&NAMES, *name))?;
                separated(args, ",", f)?;
                f.write_str(if args.is_empty() { "int]" } else { "]" })
            }
        }
    }
}

impl fmt::Display for Java {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&pick(&WORDS, self.0).replace('_', "_1"))?;
        match self.1 {
            Some(escape) => f.write_str(pick(
                &["_1", "_00024", "_000e9", "_0d83d_0de00", "_04E2D"],
                escape,
            )),
            None => Ok(()),
        }
    }
}

impl fmt::Display for JavaType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Primitive(choice) => {
                f.write_str(pick(&["Z", "B", "C", "S", "I", "J", "F", "D"], *choice))
            }
            Self::Object(path) => {
                f.write_str("Ljava")?;
                path.iter().try_for_each(|name| write!(f, "_{name}"))?;
                f.write_str("_2")
            }
            Self::Array(of) => write!(f, "_3{of}"),
        }
    }
}

impl fmt::Display for Ada {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(word) => f.write_str(pick(&WORDS, *word)),
            Self::Task(word) => write!(f, "{}TK", pick(&WORDS, *word)),
            Self::Operator(choice) => {
                let operators = ["Oadd", "Oeq", "One", "Oconcat", "Oabs", "Oexpon", "Oxor"];
                f.write_str(pick(&operators, *choice))
            }
        }
    }
}

impl fmt::Display for Delphi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kinds = [
            "",
            "",
            "",
            "",
            "",
            "P$",
            "U_$",
            "VMT_$",
            "RTTI_$",
            "INIT_$",
            "TC_$",
            "IID_$",
            "DBG_$",
            "INIT$_$",
            "_$",
            "THREADVARLIST_$",
        ];
        let kind = pick(&kinds, self.kind);
        write!(f, "{kind}{}", self.unit)?;
        match kind {
            "INIT$_$" | "THREADVARLIST_$" => return Ok(()),
            "_$" => return write!(f, "$_Ld{}", self.name),
            _ => {}
        }
        if !self.scopes.is_empty() {
            f.write_str("$_$")?;
            for scope in &self.scopes {
                write!(f, "{scope}_$_")?;
            }
        }
        f.write_str("_$$_")?;
        if !matches!(kind, "" | "P$") {
            f.write_str(pick(&NAMES, self.name))?;
            let indirect = matches!(kind, "VMT_$" | "RTTI_$" | "INIT_$") && self.name > 127;
            return f.write_str(if indirect { "$indirect" } else { "" });
        }
        match self.name {
            0..16 => f.write_str("$plus")?,
            16..24 => return f.write_str("init$"),
            name => f.write_str(pick(&NAMES, name))?,
        }
        for (kind, ty) in &self.params {
            match pick(
                &["", "", "", "array_of_", "array_of_const", "formal"],
                *kind,
            ) {
                whole @ ("array_of_const" | "formal") => write!(f, "${whole}")?,
                before => write!(f, "${before}{ty}")?,
            }
        }
        if let Some(ty) = &self.result {
            write!(f, "$${ty}")?;
        }
        Ok(())
    }
}

impl fmt::Display for Pascal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(pick(&NAMES, self.0))?;
        match self.1 {
            Some(generic) => f.write_str(pick(&["$1", "$2$crc0123ABCD"], generic)),
            None => Ok(()),
        }
    }
}

impl fmt::Display for OCaml {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(pick(&WORDS, self.0))?;
        match self.1 {
            Some(escape) => f.write_str(pick(&["$27", "$2b$2b", "_x", "$c3$a9"], escape)),
            None => Ok(()),
        }
    }
}
