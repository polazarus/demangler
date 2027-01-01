//! D names, as in <https://dlang.org/spec/abi.html#name_mangling>.

use crate::pick;
use arbitrary::Arbitrary;
use std::fmt;

/// `_D <qualified name> <type>`.
#[derive(Arbitrary, Debug)]
pub struct Symbol {
    prefix: u8,
    name: Qualified,
    tail: Tail,
}

#[derive(Arbitrary, Debug)]
enum Tail {
    Function(u8, Function),
    Variable(Type),
    Internal(u8),
}

#[derive(Arbitrary, Debug)]
struct Qualified {
    first: Ident,
    /// Each with the signature of the function that encloses it.
    rest: Vec<(Option<(u8, Function)>, Ident)>,
}

#[derive(Arbitrary, Debug)]
enum Ident {
    Name(u8),
    Back(u8),
    Anonymous(u8),
    Parent(u8, u8),
    Template(bool, bool, u8, Vec<Arg>),
}

#[derive(Arbitrary, Debug)]
enum Arg {
    Type(Type),
    Symbol(Qualified),
    Mangled(Qualified, Type),
    External(u8),
    Integer(u8, bool, u32),
    Real(u8),
    Complex(u8, u8),
    Text(u8, Vec<u8>),
    Value(Type, Value),
    Specialised(Box<Arg>),
}

#[derive(Arbitrary, Debug)]
enum Value {
    Null,
    Integer(bool, u32),
    Real(u8),
    Text(u8, Vec<u8>),
    Array(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Struct(Vec<Value>),
    Function(Box<Qualified>, Box<Function>),
}

#[derive(Arbitrary, Debug)]
struct Function {
    convention: u8,
    attributes: Vec<u8>,
    params: Vec<Param>,
    variadic: u8,
    result: Box<Type>,
}

#[derive(Arbitrary, Debug)]
struct Param {
    prefix: u8,
    storage: u8,
    ty: Type,
}

#[derive(Arbitrary, Debug)]
enum Type {
    Primitive(u8),
    Wrapper(u8, Box<Type>),
    StaticArray(u16, Box<Type>),
    Map(Box<Type>, Box<Type>),
    Named(u8, Box<Qualified>),
    Pointer(Function),
    Function(Function),
    Delegate(u8, Function),
    Tuple(Vec<Type>),
    Back(u8),
}

const WORDS: [&str; 10] = [
    "a",
    "foo",
    "Bar",
    "x1",
    "_y",
    "core",
    "std",
    "__ctor",
    "opCall",
    "__dgliteral7",
];
const REALS: [&str; 6] = ["NAN", "INF", "NINF", "8P1", "N8CP2", "A78PN3"];
const MODIFIERS: [&str; 7] = ["", "", "x", "y", "O", "Ng", "ONgx"];

#[derive(Default)]
struct Writer {
    out: String,
    /// Where the plain names and the types start, for back references.
    names: Vec<usize>,
    types: Vec<usize>,
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut writer = Writer::default();
        writer.out.push_str("_D");
        writer.qualified(&self.name);
        match &self.tail {
            Tail::Function(modifiers, function) => {
                writer.method(*modifiers);
                writer.function(function);
            }
            Tail::Variable(ty) => writer.ty(ty),
            Tail::Internal(choice) => writer.push(pick(
                &[
                    "6__initZ",
                    "6__vtblZ",
                    "7__ClassZ",
                    "11__InterfaceZ",
                    "12__ModuleInfoZ",
                    "Z",
                ],
                *choice,
            )),
        }
        let name = &writer.out;
        match self.prefix % 8 {
            // As Mach-O has it, then the two sorts of thunks.
            0 => write!(f, "_{name}"),
            1 => write!(f, "_DThn16_{}", &name[2..]),
            2 => write!(f, "_DTi8{name}"),
            _ => f.write_str(name),
        }
    }
}

impl Writer {
    fn push(&mut self, text: &str) {
        self.out.push_str(text);
    }

    /// `Q` and the distance to `target`, in base 26 with a lower case last digit.
    fn back(&mut self, target: usize) {
        let mut distance = self.out.len() - target;
        self.push("Q");
        let digit =
            |base: u8, distance: usize| char::from(base + u8::try_from(distance % 26).unwrap_or(0));
        let mut digits = vec![digit(b'a', distance)];
        distance /= 26;
        while distance > 0 {
            digits.push(digit(b'A', distance));
            distance /= 26;
        }
        self.out.extend(digits.iter().rev());
    }

    fn word(&mut self, word: u8) {
        let word = pick(&WORDS, word);
        self.names.push(self.out.len());
        self.push(&format!("{}{word}", word.len()));
    }

    fn qualified(&mut self, name: &Qualified) {
        self.ident(&name.first);
        for (function, ident) in &name.rest {
            if let Some((modifiers, function)) = function {
                self.method(*modifiers);
                self.signature(function);
            }
            self.ident(ident);
        }
    }

    fn ident(&mut self, ident: &Ident) {
        match ident {
            Ident::Name(word) => self.word(*word),
            Ident::Back(choice) => match usize::from(*choice).checked_rem(self.names.len()) {
                Some(index) => self.back(self.names[index]),
                None => self.word(*choice),
            },
            Ident::Anonymous(word) => {
                self.push("0");
                self.word(*word);
            }
            Ident::Parent(number, word) => {
                let parent = format!("__S{number}");
                self.push(&format!("{}{parent}", parent.len()));
                self.word(*word);
            }
            Ident::Template(constrained, sized, word, args) => {
                let start = self.out.len();
                let (names, types) = (self.names.clone(), self.types.clone());
                if *sized {
                    // The length would move what a back reference points to.
                    self.names.clear();
                    self.types.clear();
                }
                self.push(if *constrained { "__U" } else { "__T" });
                self.word(*word);
                args.iter().for_each(|arg| self.arg(arg));
                self.push("Z");
                if *sized {
                    let length = self.out.len() - start;
                    self.out.insert_str(start, &length.to_string());
                    (self.names, self.types) = (names, types);
                }
            }
        }
    }

    fn arg(&mut self, arg: &Arg) {
        match arg {
            Arg::Type(ty) => {
                self.push("T");
                self.ty(ty);
            }
            Arg::Symbol(name) => {
                self.push("S");
                self.qualified(name);
            }
            Arg::Mangled(name, ty) => {
                self.push("S_D");
                self.qualified(name);
                self.ty(ty);
            }
            Arg::External(word) => {
                let word = pick(&WORDS, *word);
                self.push(&format!("X{}{word}", word.len()));
            }
            Arg::Integer(ty, negative, value) => {
                self.push("V");
                let types = ["i", "k", "l", "m", "h", "t", "a", "u", "w", "b"];
                self.push(pick(&types, *ty));
                self.value(&Value::Integer(*negative, *value));
            }
            Arg::Real(value) => {
                self.push("Vd");
                self.value(&Value::Real(*value));
            }
            Arg::Complex(re, im) => {
                self.push("Vrc");
                self.push(pick(&REALS, *re));
                self.push("c");
                self.push(pick(&REALS, *im));
            }
            Arg::Text(width, text) => {
                self.push("VAya");
                self.value(&Value::Text(*width, text.clone()));
            }
            Arg::Value(ty, value) => {
                self.push("V");
                self.ty(ty);
                self.value(value);
            }
            Arg::Specialised(arg) => {
                self.push("H");
                match **arg {
                    Arg::Specialised(_) => self.push("Ti"),
                    ref arg => self.arg(arg),
                }
            }
        }
    }

    fn value(&mut self, value: &Value) {
        match value {
            Value::Null => self.push("n"),
            Value::Integer(negative, value) => {
                self.push(&format!("{}{value}", if *negative { "N" } else { "i" }));
            }
            Value::Real(value) => {
                self.push("e");
                self.push(pick(&REALS, *value));
            }
            Value::Text(width, text) => {
                self.push(pick(&["a", "w", "d"], *width));
                self.push(&format!("{}_", text.len()));
                for byte in text {
                    self.push(&format!("{byte:02x}"));
                }
            }
            Value::Array(values) => {
                self.push(&format!("A{}", values.len()));
                values.iter().for_each(|value| self.value(value));
            }
            Value::Map(values) => {
                self.push(&format!("A{}", values.len()));
                for (key, value) in values {
                    self.value(key);
                    self.value(value);
                }
            }
            Value::Struct(values) => {
                self.push(&format!("S{}", values.len()));
                values.iter().for_each(|value| self.value(value));
            }
            Value::Function(name, function) => {
                self.push("f_D");
                self.qualified(name);
                self.function(function);
            }
        }
    }

    /// The `this` of a method, with its modifiers.
    fn method(&mut self, modifiers: u8) {
        if modifiers.is_multiple_of(2) {
            self.push("M");
            self.push(pick(&MODIFIERS, modifiers / 2));
        }
    }

    fn function(&mut self, function: &Function) {
        self.signature(function);
        self.ty(&function.result);
    }

    fn signature(&mut self, function: &Function) {
        self.push(pick(
            &["F", "F", "F", "U", "W", "V", "R", "Y"],
            function.convention,
        ));
        for attribute in &function.attributes {
            let attributes = ["Na", "Nb", "Nc", "Nd", "Ne", "Nf", "Ni", "Nj", "Nl", "Nm"];
            self.push(pick(&attributes, *attribute));
        }
        for param in &function.params {
            self.push(pick(&["", "", "M", "Nk", "MNk", "NkM"], param.prefix));
            self.push(pick(&["", "", "I", "IK", "J", "K", "L"], param.storage));
            self.ty(&param.ty);
        }
        self.push(pick(&["Z", "Z", "X", "Y"], function.variadic));
    }

    fn ty(&mut self, ty: &Type) {
        let start = self.out.len();
        match ty {
            Type::Back(choice) => {
                return match usize::from(*choice).checked_rem(self.types.len()) {
                    Some(index) => self.back(self.types[index]),
                    None => self.push("v"),
                };
            }
            Type::Primitive(choice) => {
                let types = [
                    "v", "g", "h", "s", "t", "i", "k", "l", "m", "f", "d", "e", "o", "p", "j", "q",
                    "r", "c", "b", "a", "u", "w", "zi", "zk", "n", "Nn",
                ];
                return self.push(pick(&types, *choice));
            }
            Type::Wrapper(kind, of) => {
                self.push(pick(&["O", "x", "y", "Ng", "Nh", "A", "P"], *kind));
                self.ty(of);
            }
            Type::StaticArray(length, of) => {
                self.push(&format!("G{length}"));
                self.ty(of);
            }
            Type::Map(key, value) => {
                self.push("H");
                self.ty(key);
                self.ty(value);
            }
            Type::Named(kind, name) => {
                self.push(pick(&["C", "S", "E", "T", "I"], *kind));
                self.qualified(name);
            }
            Type::Pointer(function) => {
                self.push("P");
                self.function(function);
            }
            Type::Function(function) => self.function(function),
            Type::Delegate(modifiers, function) => {
                self.push("D");
                self.push(pick(&MODIFIERS, *modifiers));
                self.function(function);
            }
            Type::Tuple(types) => {
                self.push(&format!("B{}", types.len()));
                types.iter().for_each(|ty| self.ty(ty));
            }
        }
        // Only a type that is complete: others would hold themselves.
        self.types.push(start);
    }
}
