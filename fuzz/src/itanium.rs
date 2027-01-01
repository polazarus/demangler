//! Itanium C++ names, as in
//! <https://itanium-cxx-abi.github.io/cxx-abi/abi.html#mangling>.

use arbitrary::Arbitrary;
use std::fmt;

/// `_Z <encoding>`.
#[derive(Arbitrary, Debug)]
pub struct Symbol {
    encoding: Encoding,
}

#[derive(Arbitrary, Debug)]
enum Encoding {
    Function(Name, Option<Type>, Vec<Type>),
    Data(Name),
    Special(u8, Type),
    Thunk(u8, Box<Encoding>),
    Guard(u8, Name),
}

#[derive(Arbitrary, Debug)]
enum Name {
    Plain(Unqualified),
    Std(Unqualified),
    Nested {
        cv: u8,
        reference: u8,
        prefix: Prefix,
        last: Unqualified,
        args: Option<Args>,
    },
    Template(Unqualified, Args),
    Local(Box<Encoding>, Option<Box<Name>>, Option<u8>),
}

#[derive(Arbitrary, Debug)]
enum Prefix {
    Name(Unqualified),
    Std(u8),
    Substitution(u8),
    TemplateParam(u8),
    Decltype(Box<Expr>),
    Join(Box<Prefix>, Unqualified),
    Args(Box<Prefix>, Args),
}

#[derive(Arbitrary, Debug)]
enum Unqualified {
    Source(u8),
    Operator(u8),
    Conversion(Box<Type>),
    Literal(u8),
    Structor(u8),
    Lambda(Vec<Type>, Option<u8>),
    Unnamed(Option<u8>),
    Binding(u8, Vec<u8>),
    Tagged(Box<Unqualified>, u8),
}

#[derive(Arbitrary, Debug)]
struct Args(Vec<Arg>);

#[derive(Arbitrary, Debug)]
enum Arg {
    Type(Type),
    Literal(Literal),
    Expr(Expr),
    Pack(Vec<Arg>),
}

#[derive(Arbitrary, Debug)]
enum Literal {
    Integer(u8, bool, u32),
    Bool(bool),
    Float(f32),
    Double(f64),
    Nullptr,
    Enum(u8, u8),
    Function(Box<Encoding>),
}

#[derive(Arbitrary, Debug)]
enum Type {
    Builtin(u8),
    Named(Box<Name>),
    Pointer(u8, Box<Type>),
    Qualified(u8, Box<Type>),
    Vendor(u8, Option<Args>, Box<Type>),
    Function {
        cv: u8,
        noexcept: u8,
        extern_c: bool,
        ret: Box<Type>,
        params: Vec<Type>,
        reference: u8,
    },
    Array(Option<u8>, Box<Type>),
    ArrayExpr(Box<Expr>, Box<Type>),
    Member(Box<Type>, Box<Type>),
    TemplateParam(u8),
    TemplateTemplate(u8, Args),
    Substitution(u8),
    StdSubstitution(u8),
    Decltype(Box<Expr>),
    Expansion(Box<Type>),
    Vector(u8, Box<Type>),
    BitInt(u8),
}

#[derive(Arbitrary, Debug)]
enum Expr {
    TemplateParam(u8),
    FunctionParam(u8, u8),
    Literal(Literal),
    Unary(u8, Box<Expr>),
    Binary(u8, Box<Expr>, Box<Expr>),
    Conditional(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    Cast(u8, Box<Type>, Box<Expr>),
    Convert(Box<Type>, Vec<Expr>),
    Construct(Box<Type>, Vec<Expr>),
    New(Box<Type>, Vec<Expr>),
    SizeofType(u8, Box<Type>),
    SizeofPack(u8),
    Expansion(Box<Expr>),
    Fold(u8, u8, Box<Expr>, Box<Expr>),
    Unresolved(u8, Option<Args>),
    UnresolvedIn(Box<Type>, u8),
    Member(u8, Box<Expr>, u8),
    Throw(Option<Box<Expr>>),
    Requires(Vec<Expr>),
}

const WORDS: [&str; 8] = ["a", "foo", "Bar", "x1", "_y", "vector", "T", "_GLOBAL__N_1"];
const UNARY: [&str; 9] = ["ps", "ng", "ad", "de", "co", "nt", "pp_", "mm_", "nx"];
const BINARY: [&str; 20] = [
    "pl", "mi", "ml", "dv", "rm", "an", "or", "eo", "aS", "eq", "ne", "lt", "gt", "le", "ge", "ss",
    "aa", "oo", "ls", "rs",
];

#[derive(Default)]
struct Writer {
    out: String,
    /// About how many components a substitution can name.
    substitutions: usize,
    /// True once template arguments give `T_` something to name.
    has_args: bool,
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut writer = Writer::default();
        writer.encoding(&self.encoding);
        write!(f, "_Z{}", writer.out)
    }
}

/// One of `choices`.
fn pick<'a>(choices: &[&'a str], choice: u8) -> &'a str {
    choices[usize::from(choice) % choices.len()]
}

impl Writer {
    fn push(&mut self, text: &str) {
        self.out.push_str(text);
    }

    /// `_`, `0_`, `1_`, ...
    fn sequence(&mut self, value: u8) {
        if let Some(value) = value.checked_sub(1) {
            self.push(&value.to_string());
        }
        self.push("_");
    }

    fn source(&mut self, word: u8) {
        let word = pick(&WORDS, word);
        self.push(&format!("{}{word}", word.len()));
    }

    fn discriminator(&mut self, value: Option<u8>) {
        match value {
            None => {}
            Some(value @ 0..10) => self.push(&format!("_{value}")),
            Some(value) => self.push(&format!("__{value}_")),
        }
    }

    fn encoding(&mut self, encoding: &Encoding) {
        match encoding {
            Encoding::Function(name, ret, params) => {
                let has_return = name.takes_return();
                self.name(name);
                if has_return {
                    match ret {
                        Some(ty) => self.ty(ty),
                        None => self.push("v"),
                    }
                }
                self.params(params);
            }
            Encoding::Data(name) => self.name(name),
            Encoding::Special(kind, ty) => {
                self.push(pick(&["TV", "TT", "TI", "TS"], *kind));
                self.ty(ty);
            }
            Encoding::Thunk(kind, of) => {
                self.push(pick(&["Th16_", "Thn8_", "Tv0_n24_", "Tch8_h16_"], *kind));
                self.encoding(of);
            }
            Encoding::Guard(kind, name) => {
                self.push(pick(&["GV", "TH", "TW"], *kind));
                self.name(name);
            }
        }
    }

    fn params(&mut self, params: &[Type]) {
        if params.is_empty() {
            self.push("v");
        }
        params.iter().for_each(|ty| self.ty(ty));
    }

    fn name(&mut self, name: &Name) {
        match name {
            // Constructors are always in a class.
            Name::Plain(Unqualified::Structor(word)) => self.source(*word),
            Name::Plain(name) => self.unqualified(name),
            Name::Std(name) => {
                self.push("St");
                self.unqualified(name);
            }
            Name::Nested {
                cv,
                reference,
                prefix,
                last,
                args,
            } => {
                self.push("N");
                self.push(pick(&["", "", "K", "V", "VK", "r"], *cv));
                self.push(pick(&["", "", "R", "O"], *reference));
                self.prefix(prefix);
                self.unqualified(last);
                if let Some(args) = args {
                    self.substitutions += 1;
                    self.args(args);
                }
                self.push("E");
            }
            Name::Template(name, args) => {
                self.unqualified(name);
                self.substitutions += 1;
                self.args(args);
            }
            Name::Local(of, name, discriminator) => {
                self.push("Z");
                self.encoding(of);
                self.push("E");
                match name {
                    Some(name) => self.name(name),
                    None => self.push("s"),
                }
                self.discriminator(*discriminator);
            }
        }
    }

    fn prefix(&mut self, prefix: &Prefix) {
        match prefix {
            Prefix::Name(name) => self.unqualified(name),
            Prefix::Std(choice) => return self.push(pick(&["St", "Sa", "Ss", "Sb"], *choice)),
            Prefix::Substitution(choice) => return self.substitution(*choice),
            Prefix::TemplateParam(word) if !self.has_args => self.source(*word),
            Prefix::TemplateParam(index) => self.template_param(*index),
            Prefix::Decltype(expr) => {
                self.push("DT");
                self.expr(expr);
                self.push("E");
            }
            Prefix::Join(prefix, name) => {
                self.prefix(prefix);
                self.unqualified(name);
            }
            Prefix::Args(prefix, args) => {
                // Arguments follow a name, not other arguments.
                match **prefix {
                    Prefix::Args(..) | Prefix::Std(_) => self.source(2),
                    ref prefix => self.prefix(prefix),
                }
                self.args(args);
            }
        }
        self.substitutions += 1;
    }

    fn unqualified(&mut self, name: &Unqualified) {
        match name {
            Unqualified::Source(word) => self.source(*word),
            Unqualified::Operator(choice) => {
                let operators = [
                    "nw", "dl", "da", "pl", "mI", "aS", "cl", "ix", "pt", "pp", "ss", "lS", "aa",
                    "cm", "aw",
                ];
                self.push(pick(&operators, *choice));
            }
            Unqualified::Conversion(ty) => {
                self.push("cv");
                self.ty(ty);
            }
            Unqualified::Literal(word) => {
                self.push("li");
                self.source(*word);
            }
            Unqualified::Structor(choice) => self.push(pick(&["C1", "C2", "D0", "D1"], *choice)),
            Unqualified::Lambda(params, number) => {
                self.push("Ul");
                self.params(params);
                self.push("E");
                self.sequence(number.unwrap_or(0));
            }
            Unqualified::Unnamed(number) => {
                self.push("Ut");
                self.sequence(number.unwrap_or(0));
            }
            Unqualified::Binding(first, rest) => {
                self.push("DC");
                self.source(*first);
                rest.iter().for_each(|word| self.source(*word));
                self.push("E");
            }
            Unqualified::Tagged(name, tag) => {
                self.unqualified(name);
                self.push("B");
                self.source(*tag);
            }
        }
    }

    fn args(&mut self, args: &Args) {
        self.push("I");
        args.0.iter().for_each(|arg| self.arg(arg));
        self.push("E");
        self.has_args |= !args.0.is_empty();
    }

    fn arg(&mut self, arg: &Arg) {
        match arg {
            Arg::Type(ty) => self.ty(ty),
            Arg::Literal(literal) => self.literal(literal),
            Arg::Expr(expr) => {
                self.push("X");
                self.expr(expr);
                self.push("E");
            }
            Arg::Pack(args) => {
                self.push("J");
                args.iter().for_each(|arg| self.arg(arg));
                self.push("E");
            }
        }
    }

    fn literal(&mut self, literal: &Literal) {
        self.push("L");
        match literal {
            Literal::Integer(ty, negative, value) => {
                self.push(pick(&["i", "j", "l", "m", "x", "y", "s", "c", "h"], *ty));
                self.push(if *negative { "n" } else { "" });
                self.push(&value.to_string());
            }
            Literal::Bool(value) => self.push(if *value { "b1" } else { "b0" }),
            Literal::Float(value) => self.push(&format!("f{:08x}", value.to_bits())),
            Literal::Double(value) => self.push(&format!("d{:016x}", value.to_bits())),
            Literal::Nullptr => self.push("Dn0"),
            Literal::Enum(ty, value) => {
                self.substitution(*ty);
                self.push(&value.to_string());
            }
            Literal::Function(encoding) => {
                self.push("_Z");
                self.encoding(encoding);
            }
        }
        self.push("E");
    }

    fn template_param(&mut self, index: u8) {
        self.push("T");
        // The arguments of the name come first, and there are seldom many.
        self.sequence(index % 3);
    }

    fn substitution(&mut self, choice: u8) {
        if self.substitutions == 0 {
            return self.push("Ss");
        }
        let mut index = usize::from(choice) % self.substitutions;
        self.push("S");
        if index > 0 {
            index -= 1;
            let digit = |digit: usize| char::from(b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"[digit]);
            if index >= 36 {
                self.out.push(digit(index / 36));
            }
            self.out.push(digit(index % 36));
        }
        self.push("_");
    }

    fn ty(&mut self, ty: &Type) {
        match ty {
            Type::Builtin(choice) => {
                let types = [
                    "i", "c", "b", "d", "f", "j", "l", "m", "w", "x", "y", "h", "a", "s", "t", "n",
                    "o", "e", "g", "z", "Dn", "Ds", "Di", "Du", "Da", "Dc", "Dh", "DF16_", "u3foo",
                ];
                return self.push(pick(&types, *choice));
            }
            Type::Named(name) => self.name(name),
            Type::Pointer(choice, to) => {
                self.push(pick(&["P", "R", "O", "C", "G"], *choice));
                self.ty(to);
            }
            Type::Qualified(choice, of) => {
                self.push(pick(&["K", "V", "VK", "r"], *choice));
                self.ty(of);
            }
            Type::Vendor(word, args, of) => {
                self.push("U");
                self.source(*word);
                if let Some(args) = args {
                    self.args(args);
                }
                self.ty(of);
            }
            Type::Function {
                cv,
                noexcept,
                extern_c,
                ret,
                params,
                reference,
            } => {
                self.push(pick(&["", "", "K", "VK"], *cv));
                self.push(pick(&["", "", "Do", "DOLb1EE", "Dx"], *noexcept));
                self.push(if *extern_c { "FY" } else { "F" });
                self.ty(ret);
                self.params(params);
                self.push(pick(&["E", "E", "RE", "OE"], *reference));
            }
            Type::Array(len, of) => {
                self.push("A");
                if let Some(len) = len {
                    self.push(&len.to_string());
                }
                self.push("_");
                self.ty(of);
            }
            Type::ArrayExpr(len, of) => {
                self.push("A");
                self.expr(len);
                self.push("_");
                self.ty(of);
            }
            Type::Member(class, member) => {
                self.push("M");
                self.ty(class);
                self.ty(member);
            }
            Type::TemplateParam(_) if !self.has_args => return self.push("i"),
            Type::TemplateParam(index) => self.template_param(*index),
            Type::TemplateTemplate(index, args) => {
                if self.has_args {
                    self.template_param(*index);
                } else {
                    self.source(*index);
                }
                self.substitutions += 1;
                self.args(args);
            }
            Type::Substitution(choice) => return self.substitution(*choice),
            Type::StdSubstitution(choice) => {
                return self.push(pick(&["Ss", "Si", "So", "Sd"], *choice));
            }
            Type::Decltype(expr) => {
                self.push("DT");
                self.expr(expr);
                self.push("E");
            }
            Type::Expansion(ty) => {
                self.push("Dp");
                self.ty(ty);
            }
            Type::Vector(len, of) => {
                self.push(&format!("Dv{len}_"));
                self.ty(of);
            }
            Type::BitInt(bits) => return self.push(&format!("DB{bits}_")),
        }
        self.substitutions += 1;
    }

    fn exprs(&mut self, exprs: &[Expr]) {
        exprs.iter().for_each(|expr| self.expr(expr));
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::TemplateParam(_) | Expr::SizeofPack(_) if !self.has_args => self.push("Li1E"),
            Expr::TemplateParam(index) => self.template_param(*index),
            Expr::FunctionParam(level, index) => {
                match level % 3 {
                    0 => self.push("fp"),
                    level => self.push(&format!("fL{}p", level - 1)),
                }
                self.sequence(*index);
            }
            Expr::Literal(literal) => self.literal(literal),
            Expr::Unary(operator, of) => {
                self.push(pick(&UNARY, *operator));
                self.expr(of);
            }
            Expr::Binary(operator, left, right) => {
                self.push(pick(&BINARY, *operator));
                self.expr(left);
                self.expr(right);
            }
            Expr::Conditional(test, yes, no) => {
                self.push("qu");
                self.expr(test);
                self.expr(yes);
                self.expr(no);
            }
            Expr::Call(callee, args) => {
                self.push("cl");
                self.expr(callee);
                self.exprs(args);
                self.push("E");
            }
            Expr::Cast(kind, ty, of) => {
                self.push(pick(&["sc", "cc", "dc", "rc", "cv"], *kind));
                self.ty(ty);
                self.expr(of);
            }
            Expr::Convert(ty, args) => {
                self.push("cv");
                self.ty(ty);
                self.push("_");
                self.exprs(args);
                self.push("E");
            }
            Expr::Construct(ty, args) => {
                self.push("tl");
                self.ty(ty);
                self.exprs(args);
                self.push("E");
            }
            Expr::New(ty, args) => {
                self.push("nw_");
                self.ty(ty);
                if args.is_empty() {
                    return self.push("E");
                }
                self.push("pi");
                self.exprs(args);
                self.push("E");
            }
            Expr::SizeofType(kind, ty) => {
                self.push(pick(&["st", "at", "ti"], *kind));
                self.ty(ty);
            }
            Expr::SizeofPack(index) => {
                self.push("sZ");
                self.template_param(*index);
            }
            Expr::Expansion(of) => {
                self.push("sp");
                self.expr(of);
            }
            Expr::Fold(kind, operator, pack, init) => {
                let kind = pick(&["fl", "fr", "fL", "fR"], *kind);
                self.push(kind);
                self.push(pick(&BINARY, *operator));
                self.expr(pack);
                if matches!(kind, "fL" | "fR") {
                    self.expr(init);
                }
            }
            Expr::Unresolved(word, args) => {
                self.source(*word);
                if let Some(args) = args {
                    self.args(args);
                }
            }
            Expr::UnresolvedIn(ty, word) => {
                self.push("sr");
                match **ty {
                    Type::TemplateParam(_) | Type::Decltype(_) | Type::Substitution(_) => {
                        self.ty(ty);
                    }
                    _ => self.push("Ss"),
                }
                self.source(*word);
            }
            Expr::Member(kind, of, word) => {
                self.push(pick(&["dt", "pt"], *kind));
                self.expr(of);
                self.source(*word);
            }
            Expr::Throw(of) => match of {
                Some(of) => {
                    self.push("tw");
                    self.expr(of);
                }
                None => self.push("tr"),
            },
            Expr::Requires(exprs) => {
                self.push("rq");
                for expr in exprs {
                    self.push("X");
                    self.expr(expr);
                }
                if exprs.is_empty() {
                    self.push("XLb1E");
                }
                self.push("E");
            }
        }
    }
}

impl Name {
    /// True for a function whose name ends with template arguments: its
    /// encoding has the return type, but for constructors and conversions.
    fn takes_return(&self) -> bool {
        let has_type = |name: &Unqualified| {
            let mut name = name;
            while let Unqualified::Tagged(inner, _) = name {
                name = inner;
            }
            !matches!(name, Unqualified::Structor(_) | Unqualified::Conversion(_))
        };
        match self {
            Self::Template(name, _) => has_type(name),
            Self::Nested {
                last,
                args: Some(_),
                ..
            } => has_type(last),
            Self::Local(_, Some(name), _) => name.takes_return(),
            _ => false,
        }
    }
}
