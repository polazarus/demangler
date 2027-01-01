//! Swift names from before the stable ABI: `_T`, in prefix order.

use crate::pick;
use arbitrary::Arbitrary;
use std::fmt;

/// `_T <global>`, with attributes before it.
#[derive(Arbitrary, Debug)]
pub struct Symbol {
    specializations: Vec<Specialization>,
    attribute: u8,
    global: Global,
    suffix: u8,
}

#[derive(Arbitrary, Debug)]
enum Specialization {
    Generic(bool, bool, Vec<(Type, Vec<Conformance>)>),
    Function(bool, Vec<Param>),
}

#[derive(Arbitrary, Debug)]
enum Param {
    Flags(u8),
    Constant(u8, Ident),
    Closure(Ident, Vec<Type>),
    Payload(u8, Box<Entity>),
}

#[derive(Arbitrary, Debug)]
enum Global {
    Entity(Entity),
    Metadata(u8, Type),
    Protocol(Nominal),
    Partial(bool, Option<Box<Global>>),
    Mangling(Type),
    ValueWitness(u8, Type),
    FieldOffset(bool, Entity),
    Witness(u8, Conformance),
    LazyWitness(bool, Type, Conformance),
    Associated(Conformance, Ident, Option<Nominal>),
    Thunk(bool, Option<Generics>, Type, Type),
    WitnessThunk(Conformance, Entity),
}

#[derive(Arbitrary, Debug)]
struct Conformance(Type, Nominal, Context);

#[derive(Arbitrary, Debug)]
struct Entity {
    is_static: bool,
    context: Context,
    kind: EntityKind,
}

#[derive(Arbitrary, Debug)]
enum EntityKind {
    Function(Ident, Type),
    Variable(Ident, Type),
    Subscript(Ident, Type),
    Accessor(u8, Ident, Type),
    Structor(u8),
    Constructor(bool, Type),
    Closure(bool, u8, Type),
    DefaultArgument(u8),
    Initializer(Ident),
}

#[derive(Arbitrary, Debug)]
enum Context {
    Swift,
    ObjC,
    Module(u8),
    Nominal(u8, Box<Nominal>),
    Entity(Box<Entity>),
    Extension(u8, Option<Generics>, Box<Nominal>),
    Substitution(u8),
}

#[derive(Arbitrary, Debug)]
struct Nominal {
    context: Box<Context>,
    name: Ident,
}

#[derive(Arbitrary, Debug)]
enum Ident {
    Word(u8),
    Operator(u8, u8),
    Local(u8, u8),
    Private(u8),
}

#[derive(Arbitrary, Debug)]
struct Generics {
    counts: Vec<u8>,
    requirements: Vec<(Constrained, Requirement)>,
}

#[derive(Arbitrary, Debug)]
enum Constrained {
    Param(Index),
    Member(Index, Member),
    Members(Index, Vec<Member>),
}

#[derive(Arbitrary, Debug)]
enum Index {
    First,
    Next(u8),
    Deep(u8, u8),
}

#[derive(Arbitrary, Debug)]
struct Member(Option<Nominal>, u8);

#[derive(Arbitrary, Debug)]
enum Requirement {
    Same(Type),
    Layout(u8),
    Class(Nominal),
    Protocol(Nominal),
}

#[derive(Arbitrary, Debug)]
enum Type {
    Standard(u8),
    Builtin(u8),
    Nominal(u8, Nominal),
    Generic(u8, u8, Ident, Vec<Type>),
    Function(u8, u8, Box<Type>, Box<Type>),
    Wrapper(u8, Box<Type>),
    Protocols(Vec<Nominal>),
    Tuple(bool, Vec<(Option<u8>, Type)>),
    Param(Index),
    Member(Index, Member),
    Members(Index, Vec<Member>),
    Dependent(Generics, Box<Type>),
    Lowered(Lowered),
    Substitution(u8),
    Error,
    Opaque(Option<u8>),
}

#[derive(Arbitrary, Debug)]
struct Lowered {
    callee: u8,
    attributes: u8,
    generics: Option<Box<Generics>>,
    params: Vec<(u8, Type)>,
    results: Vec<(bool, u8, Type)>,
}

/// What a substitution can name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Known {
    Module,
    Type,
    Protocol,
    Other,
}

const WORDS: [&str; 9] = [
    "a",
    "foo",
    "Bar",
    "x1",
    "_y",
    "main",
    "subscript",
    "Element",
    "caf\u{e9}",
];

#[derive(Default)]
struct Writer {
    out: String,
    substitutions: Vec<Known>,
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut writer = Writer::default();
        for specialization in &self.specializations {
            writer.push("_TTS");
            writer.specialization(specialization);
            writer.substitutions.clear();
        }
        writer.push("_T");
        if self.specializations.is_empty() {
            writer.push(pick(
                &["", "", "", "To", "TO", "TD", "Td", "TV"],
                self.attribute,
            ));
        }
        writer.global(&self.global);
        f.write_str(&writer.out)?;
        f.write_str(pick(&["", "", "", "", "_merged"], self.suffix))
    }
}

impl Writer {
    fn push(&mut self, text: &str) {
        self.out.push_str(text);
    }

    /// `_`, `0_`, `1_`, ...
    fn index(&mut self, value: u8) {
        if let Some(value) = value.checked_sub(1) {
            self.push(&value.to_string());
        }
        self.push("_");
    }

    /// Name something of the kind `known`; false when there is none.
    fn substitution(&mut self, known: Known, choice: u8) -> bool {
        let of_kind = |kind: &&Known| **kind == known;
        let count = self.substitutions.iter().filter(of_kind).count();
        let Some(nth) = usize::from(choice).checked_rem(count) else {
            return false;
        };
        let index = self
            .substitutions
            .iter()
            .enumerate()
            .filter(|(_, kind)| **kind == known)
            .nth(nth)
            .map_or(0, |(index, _)| index);
        self.push("S");
        if let Some(index) = index.checked_sub(1) {
            self.push(&index.to_string());
        }
        self.push("_");
        true
    }

    fn specialization(&mut self, specialization: &Specialization) {
        match specialization {
            Specialization::Generic(same, serialized, params) => {
                self.push(if *same { "r" } else { "g" });
                self.push(if *serialized { "q5" } else { "5" });
                for (ty, conformances) in params {
                    self.ty(ty);
                    conformances
                        .iter()
                        .for_each(|conformance| self.conformance(conformance));
                    self.push("_");
                }
                self.push("_");
            }
            Specialization::Function(serialized, params) => {
                self.push(if *serialized { "fq4" } else { "f4" });
                for param in params {
                    match param {
                        Param::Flags(choice) => self.push(pick(
                            &["n_", "d_", "g_", "s_", "dgos_", "i_", "k_", "r_"],
                            *choice,
                        )),
                        Param::Constant(kind, name) => {
                            match pick(&["cpfr", "cpg", "cpi", "cpfl", "cpse0v"], *kind) {
                                number @ ("cpi" | "cpfl") => {
                                    self.push(number);
                                    self.push("42");
                                }
                                named => {
                                    self.push(named);
                                    self.plain(name);
                                }
                            }
                            self.push("_");
                        }
                        Param::Closure(name, types) => {
                            self.push("cl");
                            self.plain(name);
                            types.iter().for_each(|ty| self.ty(ty));
                            self.push("_");
                        }
                        Param::Payload(kind, entity) => {
                            let mut payload = Self::default();
                            payload.push("_T");
                            payload.entity(entity);
                            self.push(pick(&["cpfr", "cpg"], *kind));
                            self.push(&format!("{}{}_", payload.out.len(), payload.out));
                        }
                    }
                }
                self.push("_");
            }
        }
    }

    fn global(&mut self, global: &Global) {
        match global {
            Global::Entity(entity) => self.entity(entity),
            Global::Metadata(kind, ty) => {
                self.push(pick(&["M", "MP", "Ma", "ML", "Mm", "Mn", "Mf"], *kind));
                self.ty(ty);
            }
            Global::Protocol(name) => {
                self.push("Mp");
                self.protocol(name);
            }
            Global::Partial(objc, inner) => {
                self.push(if *objc { "PAo" } else { "PA" });
                if let Some(inner) = inner {
                    self.push("__T");
                    self.global(inner);
                }
            }
            Global::Mangling(ty) => {
                self.push("t");
                self.ty(ty);
            }
            Global::ValueWitness(kind, ty) => {
                let kinds = ["al", "ca", "xx", "XX", "CP", "Tk", "pr", "xs", "ug", "st"];
                self.push("w");
                self.push(pick(&kinds, *kind));
                self.ty(ty);
            }
            Global::FieldOffset(indirect, entity) => {
                self.push(if *indirect { "Wvi" } else { "Wvd" });
                self.entity(entity);
            }
            Global::Witness(kind, conformance) => {
                self.push(pick(&["WP", "WG", "WI", "Wa"], *kind));
                self.conformance(conformance);
            }
            Global::LazyWitness(cache, ty, conformance) => {
                self.push(if *cache { "WL" } else { "Wl" });
                self.ty(ty);
                self.conformance(conformance);
            }
            Global::Associated(conformance, name, protocol) => {
                self.push(if protocol.is_some() { "WT" } else { "Wt" });
                self.conformance(conformance);
                self.ident(name);
                if let Some(protocol) = protocol {
                    self.protocol(protocol);
                }
            }
            Global::Thunk(helper, generics, from, to) => {
                self.push(if *helper { "TR" } else { "Tr" });
                if let Some(generics) = generics {
                    self.push("G");
                    self.generics(generics);
                }
                self.ty(from);
                self.ty(to);
            }
            Global::WitnessThunk(conformance, entity) => {
                self.push("TW");
                self.conformance(conformance);
                self.entity(entity);
            }
        }
    }

    fn conformance(&mut self, Conformance(ty, protocol, context): &Conformance) {
        self.ty(ty);
        self.protocol(protocol);
        self.context(context);
    }

    fn entity(&mut self, entity: &Entity) {
        self.push(if entity.is_static { "Z" } else { "" });
        self.push(match entity.kind {
            EntityKind::Variable(..) => "v",
            EntityKind::Subscript(..) => "i",
            EntityKind::DefaultArgument(_) | EntityKind::Initializer(_) => "I",
            _ => "F",
        });
        if let EntityKind::Initializer(name) = &entity.kind {
            // The initial value of a variable: the variable is its context.
            self.push("v");
            self.context(&entity.context);
            self.ident(name);
            self.push("Sii");
            return;
        }
        self.context(&entity.context);
        match &entity.kind {
            EntityKind::Function(name, ty)
            | EntityKind::Variable(name, ty)
            | EntityKind::Subscript(name, ty) => {
                self.ident(name);
                self.ty(ty);
            }
            EntityKind::Accessor(kind, name, ty) => {
                let kinds = [
                    "g", "G", "s", "m", "w", "W", "r", "M", "aO", "au", "lo", "lu",
                ];
                self.push(pick(&kinds, *kind));
                self.ident(name);
                self.ty(ty);
            }
            EntityKind::Structor(kind) => self.push(pick(&["d", "D", "Z", "e", "E"], *kind)),
            EntityKind::Constructor(allocates, ty) => {
                self.push(if *allocates { "C" } else { "c" });
                self.ty(ty);
            }
            EntityKind::Closure(explicit, index, ty) => {
                self.push(if *explicit { "U" } else { "u" });
                self.index(*index);
                self.ty(ty);
            }
            EntityKind::DefaultArgument(index) => {
                self.push("A");
                self.index(*index);
            }
            EntityKind::Initializer(_) => {}
        }
    }

    fn module(&mut self, word: u8) {
        if word >= 200 && self.substitution(Known::Module, word) {
            return;
        }
        self.word(word);
        self.substitutions.push(Known::Module);
    }

    fn context(&mut self, context: &Context) {
        match context {
            Context::Swift => self.push("s"),
            Context::ObjC => self.push("So"),
            Context::Module(word) => self.module(*word),
            Context::Nominal(kind, name) => {
                self.push(pick(&["C", "V", "O"], *kind));
                self.nominal(name, Known::Type);
            }
            Context::Entity(entity) => match entity.kind {
                EntityKind::Initializer(_) => self.push("s"),
                _ => self.entity(entity),
            },
            Context::Extension(module, generics, name) => {
                self.push(if generics.is_some() { "e" } else { "E" });
                self.module(*module);
                if let Some(generics) = generics {
                    self.generics(generics);
                }
                self.push("V");
                self.nominal(name, Known::Type);
            }
            Context::Substitution(choice) => {
                if !self.substitution(Known::Type, *choice) {
                    self.push("s");
                }
            }
        }
    }

    fn nominal(&mut self, name: &Nominal, known: Known) {
        self.context(&name.context);
        self.ident(&name.name);
        self.substitutions.push(known);
    }

    fn protocol(&mut self, name: &Nominal) {
        match &*name.context {
            Context::Substitution(choice) if self.substitution(Known::Protocol, *choice) => {}
            _ => self.nominal(name, Known::Protocol),
        }
    }

    fn word(&mut self, word: u8) {
        let word = pick(&WORDS, word);
        self.push(&format!("{}{word}", word.len()));
    }

    /// An identifier with no discriminator.
    fn plain(&mut self, name: &Ident) {
        match name {
            Ident::Word(word) | Ident::Local(_, word) | Ident::Private(word) => self.word(*word),
            Ident::Operator(..) => self.ident(name),
        }
    }

    fn ident(&mut self, name: &Ident) {
        match name {
            Ident::Word(word) => self.word(*word),
            Ident::Operator(kind, name) => {
                self.push(pick(&["op", "oP", "oi"], *kind));
                self.push(pick(&["1p", "2ee", "3aal", "1s"], *name));
            }
            Ident::Local(index, word) => {
                self.push("L");
                self.index(*index);
                self.word(*word);
            }
            Ident::Private(word) => {
                self.push("P33_0123456789ABCDEF0123456789ABCDEF");
                self.word(*word);
            }
        }
    }

    fn generics(&mut self, generics: &Generics) {
        for count in &generics.counts {
            match count {
                0 => self.push("z"),
                count => self.index(count % 8),
            }
        }
        if generics.requirements.is_empty() {
            return self.push("r");
        }
        self.push("R");
        for (constrained, requirement) in &generics.requirements {
            match constrained {
                Constrained::Param(index) => self.param(index),
                Constrained::Member(index, member) => {
                    self.push("w");
                    self.param(index);
                    self.member(member);
                }
                Constrained::Members(index, members) => {
                    self.push("W");
                    self.members(index, members);
                }
            }
            match requirement {
                Requirement::Same(ty) => {
                    self.push("z");
                    self.ty(ty);
                }
                Requirement::Layout(kind) => {
                    let kinds = ["U", "R", "N", "T", "B", "E64_16", "M8_8", "e32", "m16"];
                    self.push("l");
                    self.push(pick(&kinds, *kind));
                }
                Requirement::Class(name) => {
                    self.push("C");
                    self.nominal(name, Known::Type);
                }
                Requirement::Protocol(name) => self.protocol(name),
            }
        }
        self.push("r");
    }

    fn param(&mut self, index: &Index) {
        match index {
            Index::First => self.push("x"),
            Index::Next(index) => self.index(*index),
            Index::Deep(depth, index) => {
                self.push("d");
                self.index(*depth);
                self.index(*index);
            }
        }
    }

    fn member(&mut self, Member(protocol, word): &Member) {
        if let Some(protocol) = protocol {
            self.push("P");
            self.protocol(protocol);
        }
        self.word(*word);
        self.substitutions.push(Known::Other);
    }

    fn members(&mut self, index: &Index, members: &[Member]) {
        self.param(index);
        members.iter().for_each(|member| self.member(member));
        self.push("_");
    }

    fn ty(&mut self, ty: &Type) {
        match ty {
            Type::Standard(choice) => {
                let types = [
                    "Si", "Sb", "Sd", "Sf", "Sc", "SV", "Sv", "SS", "Su", "T_", "P_",
                ];
                self.push(pick(&types, *choice));
            }
            Type::Builtin(choice) => {
                let types = [
                    "Bb", "BB", "Bf64_", "Bi32_", "Bv4Bi8_", "Bv2Bp", "BO", "Bo", "Bp", "Bt", "Bw",
                ];
                self.push(pick(&types, *choice));
            }
            Type::Nominal(kind, name) => {
                let kind = pick(&["C", "V", "O", "a"], *kind);
                self.push(kind);
                // An alias is not a type that can hold others.
                let known = if kind == "a" {
                    Known::Other
                } else {
                    Known::Type
                };
                self.nominal(name, known);
            }
            Type::Generic(kind, module, name, args) => {
                self.push(pick(&["GC", "GV", "GO"], *kind));
                match args.is_empty() {
                    true => self.push("s"),
                    false => self.module(*module),
                }
                self.ident(name);
                self.substitutions.push(Known::Type);
                args.iter().for_each(|ty| self.ty(ty));
                self.push("_");
            }
            Type::Function(kind, effects, params, result) => {
                self.push(pick(&["F", "F", "f", "b", "c", "K", "Xf"], *kind));
                self.push(pick(&["", "", "z", "y", "Z", "zyZ"], *effects));
                self.ty(params);
                self.ty(result);
            }
            Type::Wrapper(kind, of) => {
                self.push(pick(&["M", "D", "PM", "R", "k", "Xo", "Xw"], *kind));
                self.ty(of);
            }
            Type::Protocols(names) => {
                self.push("P");
                names.iter().for_each(|name| self.protocol(name));
                self.push("_");
            }
            Type::Tuple(variadic, elements) => {
                self.push(if *variadic { "t" } else { "T" });
                for (label, ty) in elements {
                    if let Some(label) = label {
                        self.word(*label);
                    }
                    self.ty(ty);
                }
                self.push("_");
            }
            Type::Param(Index::First) => self.push("x"),
            Type::Param(index) => {
                self.push("q");
                self.param(index);
            }
            Type::Member(index, member) => {
                self.push("w");
                self.param(index);
                self.member(member);
            }
            Type::Members(index, members) => {
                self.push("W");
                self.members(index, members);
            }
            Type::Dependent(generics, ty) => {
                self.push("u");
                self.generics(generics);
                self.ty(ty);
            }
            Type::Lowered(lowered) => self.lowered(lowered),
            Type::Substitution(choice) => {
                if !self.substitution(Known::Type, *choice) {
                    self.push("Si");
                }
            }
            Type::Error => self.push("ERR"),
            Type::Opaque(None) => self.push("Qu"),
            Type::Opaque(Some(index)) => {
                self.push("QU");
                self.index(*index);
            }
        }
    }

    fn lowered(&mut self, lowered: &Lowered) {
        self.push("XF");
        self.push(pick(&["t", "d", "g", "o"], lowered.callee));
        self.push(pick(
            &["", "", "Cb", "Cc", "Cm", "CO", "Cw", "h", "H", "hH"],
            lowered.attributes,
        ));
        if let Some(generics) = &lowered.generics {
            self.push("G");
            self.generics(generics);
        }
        self.push("_");
        for (convention, ty) in &lowered.params {
            self.push(pick(&["d", "g", "e", "i", "l", "o"], *convention));
            self.ty(ty);
        }
        self.push("_");
        for (error, convention, ty) in &lowered.results {
            self.push(if *error { "z" } else { "" });
            self.push(pick(&["a", "d", "D", "g", "i", "o"], *convention));
            self.ty(ty);
        }
        self.push("_");
    }
}
