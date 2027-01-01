//! Rust v0 names, as in <https://doc.rust-lang.org/rustc/symbol-mangling/v0.html>.

use arbitrary::Arbitrary;
use std::fmt;

/// `_R <path> [<instantiating-crate>]`.
#[derive(Arbitrary, Debug)]
pub struct Symbol {
    path: Path,
    instantiating_crate: Option<Ident>,
}

#[derive(Arbitrary, Debug)]
enum Path {
    Crate(Ident),
    Nested(Namespace, Box<Path>, Ident),
    InherentImpl(Option<u8>, Box<Path>, Box<Type>),
    TraitImpl(Option<u8>, Box<Path>, Box<Type>, Box<Path>),
    TraitDef(Box<Type>, Box<Path>),
    Generic(Box<Path>, Vec<GenericArg>),
    Backref(u8),
}

#[derive(Arbitrary, Debug)]
enum Namespace {
    Value,
    Type,
    Closure,
    Shim,
    Special(u8),
    Internal(u8),
}

#[derive(Arbitrary, Debug)]
struct Ident {
    disambiguator: Option<u8>,
    name: Name,
}

#[derive(Arbitrary, Debug)]
enum Name {
    Word(u8),
    Empty,
    LeadingDigit,
    LeadingUnderscore,
    Punycode(Option<u8>, Vec<u8>),
}

#[derive(Arbitrary, Debug)]
enum GenericArg {
    Lifetime(u8),
    Type(Type),
    Const(Const),
}

#[derive(Arbitrary, Debug)]
enum Type {
    Basic(u8),
    Path(Path),
    Ref(bool, Option<u8>, Box<Type>),
    Pointer(bool, Box<Type>),
    Array(Box<Type>, Const),
    Slice(Box<Type>),
    Tuple(Vec<Type>),
    Fn {
        binder: Option<u8>,
        is_unsafe: bool,
        abi: Option<Abi>,
        params: Vec<Type>,
        ret: Box<Type>,
    },
    Dyn(Option<u8>, Vec<DynTrait>, u8),
    Pattern(Box<Type>, Pattern),
    Splat(Box<Type>),
    Backref(u8),
}

#[derive(Arbitrary, Debug)]
enum Abi {
    C,
    Named(u8),
}

#[derive(Arbitrary, Debug)]
struct DynTrait {
    path: Path,
    bindings: Vec<(Ident, Term)>,
}

#[derive(Arbitrary, Debug)]
enum Term {
    Type(Type),
    Const(Const),
}

#[derive(Arbitrary, Debug)]
enum Pattern {
    NotNull,
    Range(Box<Const>, Box<Const>),
    Or(Vec<Pattern>),
}

#[derive(Arbitrary, Debug)]
enum Const {
    Placeholder,
    Integer(u8, bool, u128),
    Bool(bool),
    Char(char),
    Str(String),
    StrRef(String),
    Ref(bool, Box<Const>),
    Array(Vec<Const>),
    Tuple(Vec<Const>),
    Unit(Box<Path>),
    TupleStruct(Box<Path>, Vec<Const>),
    Struct(Box<Path>, Vec<(Ident, Const)>),
    Backref(u8),
}

const WORDS: [&str; 8] = ["a", "core", "Foo", "new", "h0", "x_y", "T", "mycrate"];
const ABIS: [&str; 4] = ["system", "win64", "aapcs_unwind", "rust_call"];

/// The name so far, and where the productions of each kind start.
#[derive(Default)]
struct Writer {
    out: String,
    paths: Vec<usize>,
    types: Vec<usize>,
    consts: Vec<usize>,
    /// Lifetimes bound around the current place.
    bound: u64,
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut writer = Writer::default();
        writer.path(&self.path);
        if let Some(ident) = &self.instantiating_crate {
            writer.path(&Path::Crate(Ident {
                disambiguator: ident.disambiguator,
                name: Name::Word(0),
            }));
        }
        write!(f, "_R{}", writer.out)
    }
}

impl Writer {
    fn integer_62(&mut self, value: u64) {
        const DIGITS: &[u8; 62] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        if let Some(mut rest) = value.checked_sub(1) {
            let mut digits = Vec::new();
            loop {
                digits.push(char::from(DIGITS[(rest % 62) as usize]));
                rest /= 62;
                if rest == 0 {
                    break;
                }
            }
            self.out.extend(digits.iter().rev());
        }
        self.out.push('_');
    }

    fn disambiguator(&mut self, value: Option<u8>) {
        if let Some(value) = value {
            self.out.push('s');
            self.integer_62(value.into());
        }
    }

    /// A reference to one of `places`; false when there is none yet.
    fn backref(&mut self, places: &[usize], choice: u8) -> bool {
        let Some(&place) = places.get(usize::from(choice) % places.len().max(1)) else {
            return false;
        };
        self.out.push('B');
        self.integer_62(place as u64);
        true
    }

    fn ident(&mut self, ident: &Ident) {
        self.disambiguator(ident.disambiguator);
        self.name(&ident.name);
    }

    fn name(&mut self, name: &Name) {
        let text = match name {
            Name::Word(word) => WORDS[usize::from(*word) % WORDS.len()].into(),
            Name::Empty => String::new(),
            Name::LeadingDigit => "0x".into(),
            Name::LeadingUnderscore => "_x".into(),
            Name::Punycode(ascii, digits) => {
                self.out.push('u');
                let mut text = String::new();
                if let Some(word) = ascii {
                    text.push_str(WORDS[usize::from(*word) % WORDS.len()]);
                    text.push('_');
                }
                text.extend(digits.iter().map(|digit| match digit % 36 {
                    digit @ 0..26 => char::from(b'a' + digit),
                    digit => char::from(b'0' + digit - 26),
                }));
                text
            }
        };
        self.out.push_str(&text.len().to_string());
        if text.starts_with(|first: char| first == '_' || first.is_ascii_digit()) {
            self.out.push('_');
        }
        self.out.push_str(&text);
    }

    fn lifetime(&mut self, choice: u8) {
        self.out.push('L');
        self.integer_62(u64::from(choice) % (self.bound + 1));
    }

    /// Write `body` with the lifetimes of `binder` bound.
    fn bind(&mut self, binder: Option<u8>, body: impl FnOnce(&mut Self)) {
        let outer = self.bound;
        if let Some(count) = binder {
            self.out.push('G');
            self.integer_62(count.into());
            self.bound += u64::from(count) + 1;
        }
        body(self);
        self.bound = outer;
    }

    fn path(&mut self, path: &Path) {
        let start = self.out.len();
        match path {
            Path::Crate(ident) => {
                self.out.push('C');
                self.ident(ident);
            }
            Path::Nested(namespace, parent, ident) => {
                self.out.push('N');
                self.out.push(match namespace {
                    Namespace::Value => 'v',
                    Namespace::Type => 't',
                    Namespace::Closure => 'C',
                    Namespace::Shim => 'S',
                    Namespace::Special(letter) => char::from(b'A' + letter % 26),
                    Namespace::Internal(letter) => char::from(b'a' + letter % 26),
                });
                self.path(parent);
                self.ident(ident);
            }
            Path::InherentImpl(disambiguator, parent, ty) => {
                self.out.push('M');
                self.disambiguator(*disambiguator);
                self.path(parent);
                self.ty(ty);
            }
            Path::TraitImpl(disambiguator, parent, ty, of) => {
                self.out.push('X');
                self.disambiguator(*disambiguator);
                self.path(parent);
                self.ty(ty);
                self.path(of);
            }
            Path::TraitDef(ty, of) => {
                self.out.push('Y');
                self.ty(ty);
                self.path(of);
            }
            Path::Generic(base, args) => {
                self.out.push('I');
                self.path(base);
                for arg in args {
                    match arg {
                        GenericArg::Lifetime(choice) => self.lifetime(*choice),
                        GenericArg::Type(ty) => self.ty(ty),
                        GenericArg::Const(value) => {
                            self.out.push('K');
                            self.constant(value);
                        }
                    }
                }
                self.out.push('E');
            }
            Path::Backref(choice) => {
                let places = std::mem::take(&mut self.paths);
                let found = self.backref(&places, *choice);
                self.paths = places;
                if !found {
                    self.out.push_str("C1b");
                }
            }
        }
        // Only a finished production can be referred to.
        self.paths.push(start);
    }

    fn ty(&mut self, ty: &Type) {
        const BASIC: &[u8] = b"abcdefhijlmnopstuvxyz";
        let start = self.out.len();
        match ty {
            Type::Basic(choice) => {
                let tag = BASIC[usize::from(*choice) % BASIC.len()];
                self.out.push(char::from(tag));
            }
            Type::Path(path) => self.path(path),
            Type::Ref(mutable, lifetime, to) => {
                self.out.push(if *mutable { 'Q' } else { 'R' });
                if let Some(choice) = lifetime {
                    self.lifetime(*choice);
                }
                self.ty(to);
            }
            Type::Pointer(mutable, to) => {
                self.out.push(if *mutable { 'O' } else { 'P' });
                self.ty(to);
            }
            Type::Array(of, len) => {
                self.out.push('A');
                self.ty(of);
                self.constant(len);
            }
            Type::Slice(of) => {
                self.out.push('S');
                self.ty(of);
            }
            Type::Tuple(types) => {
                self.out.push('T');
                types.iter().for_each(|ty| self.ty(ty));
                self.out.push('E');
            }
            Type::Fn {
                binder,
                is_unsafe,
                abi,
                params,
                ret,
            } => {
                self.out.push('F');
                self.bind(*binder, |writer| {
                    if *is_unsafe {
                        writer.out.push('U');
                    }
                    match abi {
                        None => {}
                        Some(Abi::C) => writer.out.push_str("KC"),
                        Some(Abi::Named(choice)) => {
                            let abi = ABIS[usize::from(*choice) % ABIS.len()];
                            writer.out.push_str(&format!("K{}{abi}", abi.len()));
                        }
                    }
                    params.iter().for_each(|ty| writer.ty(ty));
                    writer.out.push('E');
                    writer.ty(ret);
                });
            }
            Type::Dyn(binder, traits, lifetime) => {
                self.out.push('D');
                self.bind(*binder, |writer| {
                    traits.iter().for_each(|of| writer.dyn_trait(of));
                    writer.out.push('E');
                });
                self.lifetime(*lifetime);
            }
            Type::Pattern(ty, pattern) => {
                self.out.push('W');
                self.ty(ty);
                self.pattern(pattern);
            }
            Type::Splat(ty) => {
                if !matches!(**ty, Type::Splat(_)) {
                    self.out.push('w');
                }
                self.ty(ty);
            }
            Type::Backref(choice) => {
                let places = std::mem::take(&mut self.types);
                let found = self.backref(&places, *choice);
                self.types = places;
                if !found {
                    self.out.push('u');
                }
            }
        }
        self.types.push(start);
    }

    fn dyn_trait(&mut self, of: &DynTrait) {
        self.path(&of.path);
        for (name, term) in &of.bindings {
            self.out.push('p');
            self.ident(name);
            match term {
                Term::Type(ty) => self.ty(ty),
                Term::Const(value) => {
                    self.out.push('K');
                    self.constant(value);
                }
            }
        }
    }

    fn pattern(&mut self, pattern: &Pattern) {
        match pattern {
            Pattern::NotNull => self.out.push('N'),
            Pattern::Range(low, high) => {
                self.out.push('R');
                self.constant(low);
                self.constant(high);
            }
            Pattern::Or(patterns) => {
                self.out.push('O');
                patterns.iter().for_each(|pattern| self.pattern(pattern));
                self.out.push('E');
            }
        }
    }

    fn str(&mut self, text: &str) {
        self.out.push('e');
        for byte in text.bytes() {
            self.out.push_str(&format!("{byte:02x}"));
        }
        self.out.push('_');
    }

    fn constant(&mut self, value: &Const) {
        const INTEGERS: &[u8] = b"hmjtoyalixns";
        let start = self.out.len();
        match value {
            Const::Placeholder => self.out.push('p'),
            Const::Integer(choice, negative, value) => {
                let tag = INTEGERS[usize::from(*choice) % INTEGERS.len()];
                self.out.push(char::from(tag));
                if *negative && b"alixns".contains(&tag) {
                    self.out.push('n');
                }
                self.out.push_str(&format!("{value:x}_"));
            }
            Const::Bool(value) => self.out.push_str(if *value { "b1_" } else { "b0_" }),
            Const::Char(value) => self.out.push_str(&format!("c{:x}_", u32::from(*value))),
            Const::Str(text) => self.str(text),
            Const::StrRef(text) => {
                self.out.push('R');
                self.str(text);
            }
            Const::Ref(mutable, value) => {
                self.out.push(if *mutable { 'Q' } else { 'R' });
                self.constant(value);
            }
            Const::Array(values) | Const::Tuple(values) => {
                let is_array = matches!(value, Const::Array(_));
                self.out.push(if is_array { 'A' } else { 'T' });
                values.iter().for_each(|value| self.constant(value));
                self.out.push('E');
            }
            Const::Unit(path) => {
                self.out.push('V');
                self.path(path);
                self.out.push('U');
            }
            Const::TupleStruct(path, values) => {
                self.out.push('V');
                self.path(path);
                self.out.push('T');
                values.iter().for_each(|value| self.constant(value));
                self.out.push('E');
            }
            Const::Struct(path, fields) => {
                self.out.push('V');
                self.path(path);
                self.out.push('S');
                for (name, value) in fields {
                    self.ident(name);
                    self.constant(value);
                }
                self.out.push('E');
            }
            Const::Backref(choice) => {
                let places = std::mem::take(&mut self.consts);
                let found = self.backref(&places, *choice);
                self.consts = places;
                if !found {
                    self.out.push('p');
                }
            }
        }
        self.consts.push(start);
    }
}
