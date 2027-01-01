//! Stable Swift names, as in
//! <https://github.com/swiftlang/swift/blob/main/docs/ABI/Mangling.rst>.
//!
//! The grammar is postfix: operands come before the operator that takes them.

use arbitrary::Arbitrary;
use std::fmt;

/// `$s <entity or type> <suffix>*`.
#[derive(Arbitrary, Debug)]
pub struct Symbol {
    global: Global,
    thunks: Vec<Thunk>,
}

#[derive(Arbitrary, Debug)]
enum Global {
    Type(Type),
    Function(Function),
    Variable(Context, Ident, Type, u8),
    Init(Nominal, Type, bool),
    Metadata(Nominal, u8),
    Conformance(Nominal, Nominal, u8),
    AutoDiff(Function, u8, Subset, Subset),
    SubsetThunk(Function, u8, Subset, Subset, Subset),
    Specialized(Vec<Type>, Function, u8, u8),
}

#[derive(Arbitrary, Debug)]
struct Function {
    context: Context,
    name: Ident,
    signature: Signature,
    generic: Option<GenericSignature>,
    is_static: bool,
}

#[derive(Arbitrary, Debug)]
struct Signature {
    result: Box<Type>,
    params: Params,
    is_async: bool,
    throws: bool,
}

#[derive(Arbitrary, Debug)]
enum Params {
    None,
    One(Box<Type>),
    Many(Box<Type>, Vec<Type>),
}

#[derive(Arbitrary, Debug)]
struct GenericSignature {
    more: u8,
    requirements: Vec<(Nominal, u8)>,
}

#[derive(Arbitrary, Debug)]
enum Context {
    Module(Ident),
    Swift,
    Nominal(Box<Nominal>),
    Extension(Box<Nominal>, Ident),
    Function(Box<Function>),
}

#[derive(Arbitrary, Debug)]
struct Nominal {
    context: Context,
    name: Ident,
    kind: u8,
}

#[derive(Arbitrary, Debug)]
enum Ident {
    Word(u8),
    /// Words of earlier identifiers, then new text.
    Words(Vec<u8>, Option<u8>),
    Punycode(Vec<u8>),
    Operator(u8),
    Private(Box<Ident>, u8),
}

#[derive(Arbitrary, Debug)]
enum Type {
    Standard(u8),
    Nominal(Box<Nominal>),
    Bound(Box<Nominal>, Box<Type>, Vec<Type>),
    Optional(Box<Type>),
    Array(Box<Type>),
    Tuple(Box<Type>, Vec<(Type, Option<Ident>)>),
    Empty,
    Function(Box<Signature>, u8),
    Metatype(Box<Type>),
    Wrapped(Box<Type>, u8),
    Existential(Vec<Nominal>, u8),
    Param(u8, u8),
    Member(Ident, u8),
    Builtin(u8),
    /// An earlier node, `n` times.
    Substitution(u8, Option<u8>),
}

/// Marks of an autodiff index subset.
#[derive(Arbitrary, Debug)]
struct Subset {
    marks: Vec<bool>,
    /// More marks: a real list is short, and a long one prints a lot.
    more: u16,
}

#[derive(Arbitrary, Debug)]
enum Thunk {
    Plain(u8),
    Merged,
    Suffix(u8),
}

const WORDS: [&str; 8] = [
    "main",
    "fooBar",
    "x",
    "MyBigType",
    "a_b",
    "value",
    "URLSession",
    "description",
];

#[derive(Default)]
struct Writer {
    out: String,
    /// Words that an identifier can repeat.
    words: usize,
    /// The nodes that a substitution can name, true for a type.
    substitutions: Vec<bool>,
    /// Productions of types still allowed, as arguments nest in every context.
    depth: usize,
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut writer = Writer::default();
        writer.global(&self.global);
        self.thunks.iter().for_each(|thunk| writer.thunk(thunk));
        write!(f, "$s{}", writer.out)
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

    fn global(&mut self, global: &Global) {
        match global {
            Global::Type(ty) => {
                self.ty(ty);
                self.push("D");
            }
            Global::Function(function) => self.function(function),
            Global::Variable(context, name, ty, accessor) => {
                self.context(context);
                self.ident(name);
                self.ty(ty);
                self.push("v");
                self.push(pick(
                    &["p", "g", "s", "M", "r", "w", "W", "au", "pZ", "gZ"],
                    *accessor,
                ));
            }
            Global::Init(nominal, param, allocating) => {
                self.nominal(nominal);
                self.push("y");
                self.nominal(nominal);
                self.ty(param);
                self.push("c");
                self.push(if *allocating { "fC" } else { "fc" });
            }
            Global::Metadata(nominal, kind) => {
                self.nominal(nominal);
                let kinds = [
                    "Ma", "Mn", "N", "Mf", "Mm", "ML", "MR", "Mr", "Mi", "MI", "Ml", "Mu", "MD",
                    "Mo", "MP", "WV", "WOb", "WOe", "WOh", "Wvd", "fD", "fd",
                ];
                self.push(pick(&kinds, *kind));
            }
            Global::Conformance(nominal, protocol, kind) => {
                self.nominal(nominal);
                self.protocol(protocol);
                self.ident(&Ident::Word(0));
                self.push(pick(&["Mc", "WP", "Wa", "WG", "WI", "Wr", "HPyHC"], *kind));
            }
            Global::AutoDiff(function, kind, params, results) => {
                self.function(function);
                self.push("TJ");
                self.push(pick(&["f", "r", "d", "p", "Vf", "Vr"], *kind));
                self.subset(params);
                self.push("p");
                self.subset(results);
                self.push("r");
            }
            Global::SubsetThunk(function, kind, params, results, to) => {
                self.function(function);
                self.push("TJS");
                self.push(pick(&["f", "r", "d", "p"], *kind));
                self.subset(params);
                self.push("p");
                self.subset(results);
                self.push("r");
                self.subset(to);
                self.push("P");
            }
            Global::Specialized(types, function, kind, pass) => {
                self.function(function);
                for (index, ty) in types.iter().enumerate() {
                    self.ty(ty);
                    self.push(if index == 0 { "_" } else { "" });
                }
                if types.is_empty() {
                    self.push("Si_");
                }
                self.push("T");
                self.push(pick(&["g", "G", "B", "s", "i"], *kind));
                self.push(pick(&["", "q", "r"], pass / 10));
                self.push(&(pass % 10).to_string());
            }
        }
    }

    fn thunk(&mut self, thunk: &Thunk) {
        match thunk {
            Thunk::Plain(kind) => {
                let kinds = [
                    "To", "TO", "TD", "Td", "TA", "Ta", "Tu", "TX", "Tx", "TI", "TE", "TF", "Tj",
                    "Tq", "Twb", "TwB", "TwS", "Twc", "TY0_", "TQ1_",
                ];
                self.push(pick(&kinds, *kind));
            }
            Thunk::Merged => self.push("Tm"),
            Thunk::Suffix(number) => self.push(&format!("Tv{number}_")),
        }
    }

    fn subset(&mut self, subset: &Subset) {
        self.push("S");
        for used in &subset.marks {
            self.push(if *used { "S" } else { "U" });
        }
        self.out
            .extend(std::iter::repeat_n('S', usize::from(subset.more) % 20_000));
    }

    fn function(&mut self, function: &Function) {
        self.context(&function.context);
        self.ident(&function.name);
        // No labels.
        self.push("y");
        self.signature(&function.signature);
        if let Some(generic) = &function.generic {
            for (protocol, param) in &generic.requirements {
                self.protocol(protocol);
                self.push("R");
                self.push(pick(&["z", "_"], *param));
            }
            match generic.more {
                0..128 => self.push("l"),
                more => self.push(&format!("r{}_l", more - 128)),
            }
        }
        self.push("F");
        if function.is_static {
            self.push("Z");
        }
    }

    fn signature(&mut self, signature: &Signature) {
        self.ty(&signature.result);
        match &signature.params {
            Params::None => self.push("y"),
            Params::One(ty) => self.ty(ty),
            Params::Many(first, rest) => {
                self.ty(first);
                self.push("_");
                rest.iter().for_each(|ty| self.ty(ty));
                self.push("t");
            }
        }
        if signature.is_async {
            self.push("Ya");
        }
        if signature.throws {
            self.push("K");
        }
    }

    fn context(&mut self, context: &Context) {
        match context {
            Context::Module(name) => match name {
                Ident::Operator(_) | Ident::Private(..) => self.ident(&Ident::Word(0)),
                _ => self.ident(name),
            },
            Context::Swift => self.push("s"),
            Context::Nominal(nominal) => self.nominal(nominal),
            Context::Extension(nominal, module) => {
                self.nominal(nominal);
                self.context(&Context::Module(Ident::Word(match module {
                    Ident::Word(word) => *word,
                    _ => 0,
                })));
                self.push("E");
            }
            Context::Function(function) => self.function(function),
        }
    }

    fn nominal(&mut self, nominal: &Nominal) {
        self.named(nominal, pick(&["V", "C", "O", "a"], nominal.kind));
    }

    fn named(&mut self, nominal: &Nominal, operator: &str) {
        self.context(&nominal.context);
        self.ident(&nominal.name);
        self.push(operator);
        self.substitutions.push(true);
    }

    /// A protocol where the grammar takes one without its operator.
    fn protocol(&mut self, nominal: &Nominal) {
        match nominal.kind {
            0..64 => self.push("SH"),
            64..128 => self.push("SQ"),
            _ => {
                self.context(&nominal.context);
                self.ident(&nominal.name);
            }
        }
    }

    fn ident(&mut self, ident: &Ident) {
        match ident {
            Ident::Word(word) => {
                let word = pick(&WORDS, *word);
                self.push(&format!("{}{word}", word.len()));
                self.words += 1;
            }
            Ident::Words(words, text) => {
                let Some((last, first)) = words.split_last().filter(|_| self.words > 0) else {
                    return self.ident(&Ident::Word(text.unwrap_or(0)));
                };
                let known = self.words.min(26);
                let letter = |base: u8, word: u8| char::from(base + word % known as u8);
                self.push("0");
                for word in first {
                    self.out.push(letter(b'a', *word));
                }
                self.out.push(letter(b'A', *last));
                match text {
                    Some(text) => {
                        let word = pick(&WORDS, *text);
                        self.push(&format!("{}{word}", word.len()));
                    }
                    None => self.push("0"),
                }
            }
            Ident::Punycode(digits) => {
                let text: String = digits
                    .iter()
                    .map(|digit| match digit % 36 {
                        digit @ 0..26 => char::from(b'a' + digit),
                        digit => char::from(b'A' + digit - 26),
                    })
                    .collect();
                if text.is_empty() {
                    return self.ident(&Ident::Word(0));
                }
                self.push(&format!("00{}{text}", text.len()));
            }
            Ident::Operator(operator) => {
                let operator = pick(&["p", "ee", "l", "ase", "zzg"], *operator);
                self.push(&format!("{}{operator}o", operator.len()));
                self.push(pick(&["i", "p", "P"], operator.len() as u8));
            }
            Ident::Private(name, file) => {
                match **name {
                    Ident::Private(..) => self.ident(&Ident::Word(1)),
                    ref name => self.ident(name),
                }
                self.push(&format!("33_{:032X}LL", u128::from(*file)));
            }
        }
        self.substitutions.push(false);
    }

    fn ty(&mut self, ty: &Type) {
        if self.depth > 24 {
            return self.push("Si");
        }
        self.depth += 1;
        self.type_body(ty);
        self.depth -= 1;
    }

    fn type_body(&mut self, ty: &Type) {
        match ty {
            Type::Standard(choice) => {
                let types = ["Si", "SS", "Sb", "Sd", "Su", "Sf", "SV", "Sv", "SJ", "ScP"];
                self.push(pick(&types, *choice));
            }
            Type::Nominal(nominal) => self.nominal(nominal),
            Type::Bound(nominal, first, rest) => {
                self.nominal(nominal);
                self.push("y");
                self.ty(first);
                rest.iter().for_each(|ty| self.ty(ty));
                self.push("G");
                self.substitutions.push(true);
            }
            Type::Optional(ty) => {
                self.ty(ty);
                self.push("Sg");
                self.substitutions.push(true);
            }
            Type::Array(ty) => {
                self.push("Say");
                self.ty(ty);
                self.push("G");
                self.substitutions.push(true);
            }
            Type::Tuple(first, rest) => {
                self.ty(first);
                self.push("_");
                for (ty, label) in rest {
                    self.ty(ty);
                    if let Some(Ident::Word(word)) = label {
                        self.ident(&Ident::Word(*word));
                    }
                }
                self.push("t");
                self.substitutions.push(true);
            }
            Type::Empty => self.push("yt"),
            Type::Function(signature, kind) => {
                self.signature(signature);
                self.push(pick(&["c", "XB", "XC", "XE", "XK"], *kind));
                self.substitutions.push(true);
            }
            Type::Metatype(ty) => {
                self.ty(ty);
                self.push("m");
                self.substitutions.push(true);
            }
            Type::Wrapped(ty, kind) => {
                self.ty(ty);
                self.push(pick(
                    &["z", "h", "n", "XSa", "Xw", "Xo", "Xu", "XMt", "XMT"],
                    *kind,
                ));
                self.substitutions.push(true);
            }
            Type::Existential(protocols, kind) => {
                let mut protocols = protocols.iter();
                match protocols.next() {
                    None => self.push("y"),
                    Some(first) => {
                        self.protocol(first);
                        self.push("_");
                        protocols.for_each(|protocol| self.protocol(protocol));
                    }
                }
                self.push(pick(&["p", "Xl"], *kind));
                self.substitutions.push(true);
            }
            Type::Param(depth, index) => match (depth % 4, index) {
                (0, 0) => self.push("x"),
                (0, 1) => self.push("q_"),
                (0, index) => self.push(&format!("q{}_", index - 2)),
                (1, _) => self.push("qd__"),
                (depth, index) => self.push(&format!("qd{}_{index}_", depth - 2)),
            },
            Type::Member(name, base) => {
                match name {
                    Ident::Word(_) | Ident::Words(..) => self.ident(name),
                    _ => self.ident(&Ident::Word(5)),
                }
                self.push(pick(&["Qz", "Qy_", "Qy0_"], *base));
                self.substitutions.push(true);
            }
            Type::Builtin(choice) => {
                self.push(pick(
                    &["Bi32_", "Bf64_", "Bw", "Bo", "Bp", "Bi8_Bv16_", "BB"],
                    *choice,
                ));
            }
            Type::Substitution(choice, repeat) => {
                let types = self.substitutions.iter().filter(|is_type| **is_type);
                let Some(nth) = usize::from(*choice).checked_rem(types.count()) else {
                    return self.push("Si");
                };
                let mut types = self.substitutions.iter().enumerate();
                let index = types
                    .by_ref()
                    .filter(|(_, is_type)| **is_type)
                    .nth(nth)
                    .map_or(0, |(index, _)| index);
                self.push("A");
                // Repeated operands are seldom what the operator after them takes.
                if let Some(count) = repeat.filter(|count| *count < 8) {
                    self.push(&(count + 2).to_string());
                }
                match u8::try_from(index) {
                    Ok(index @ 0..26) => self.out.push(char::from(b'A' + index)),
                    _ if index == 26 => self.push("_"),
                    _ => self.push(&format!("{}_", index - 27)),
                }
            }
        }
    }
}
