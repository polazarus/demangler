//! C++ names from before the Itanium ABI: GNU v2, ARM, EDG and HP aCC.

use crate::pick;
use arbitrary::Arbitrary;
use std::fmt;

/// `<name>__<class><types>`, or a special name of one of the dialects.
#[derive(Arbitrary, Debug)]
pub struct Symbol {
    dialect: Dialect,
    shape: Shape,
    suffix: u8,
}

#[derive(Arbitrary, Clone, Copy, Debug, PartialEq, Eq)]
enum Dialect {
    Gnu,
    Arm,
    Edg,
    Hp,
}

#[derive(Arbitrary, Debug)]
enum Shape {
    Function(Name, Params),
    Method(Name, u8, Class, Params),
    Structor(bool, Class, Params),
    Data(u8, Class),
    Table(Vec<Class>),
    TypeInfo(bool, Type),
    Thunk(u8, Box<Shape>),
    Keyed(bool, Box<Shape>),
    Parameterized(u8, u8, Vec<Type>),
    Template(u8, Vec<HpArg>, Params),
}

#[derive(Arbitrary, Debug)]
enum Name {
    Plain(u8),
    Operator(u8),
    Conversion(Type),
}

#[derive(Arbitrary, Debug)]
struct Params {
    types: Vec<Param>,
    variadic: bool,
    result: Option<Type>,
}

#[derive(Arbitrary, Debug)]
enum Param {
    Type(Type),
    Back(u8),
    Repeat(u8, u8),
}

#[derive(Arbitrary, Debug)]
enum Class {
    Plain(u8),
    Qualified(Box<Class>, Vec<Class>),
    Template(u8, Vec<Arg>),
    HpTemplate(u8, Vec<HpArg>),
}

#[derive(Arbitrary, Debug)]
enum Arg {
    Type(Type),
    Integer(u8, bool, u16),
}

#[derive(Arbitrary, Debug)]
enum HpArg {
    Type(Type),
    Integer(bool, u8, u16),
    Literal(Box<Shape>),
    Name(u8),
}

#[derive(Arbitrary, Debug)]
enum Type {
    Builtin(u8, u8),
    Class(Box<Class>),
    Marked(Box<Class>),
    Pointer(u8, Box<Type>),
    Qualified(u8, Box<Type>),
    Array(Option<u8>, Box<Type>),
    Function(Box<Params>),
    Member(Box<Class>, u8, Box<Params>),
    Back(u8),
}

const WORDS: [&str; 8] = ["a", "foo", "Bar", "x1", "my_name", "vector", "T", "ostream"];

struct Writer {
    out: String,
    dialect: Dialect,
    /// How many types a back reference can name.
    types: usize,
    /// True in the parameters of a parameter, which no reference can name.
    nested: bool,
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut writer = Writer {
            out: String::new(),
            dialect: self.dialect,
            types: 0,
            nested: false,
        };
        writer.shape(&self.shape);
        f.write_str(&writer.out)?;
        f.write_str(pick(&["", "", "", "", ".cold", ".isra.0"], self.suffix))
    }
}

impl Writer {
    fn push(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn is_gnu(&self) -> bool {
        self.dialect == Dialect::Gnu
    }

    /// One digit, or more with a `_` after them.
    fn count(&mut self, count: usize) {
        self.push(&count.to_string());
        if count > 9 {
            self.push("_");
        }
    }

    fn word(&mut self, word: u8) {
        let word = pick(&WORDS, word);
        self.push(&format!("{}{word}", word.len()));
    }

    fn shape(&mut self, shape: &Shape) {
        match (shape, self.dialect) {
            (Shape::Function(name, params), _) => {
                self.name(name);
                self.push("__");
                self.params(params, true);
            }
            (Shape::Method(name, modifiers, class, params), _) => {
                self.name(name);
                self.push("__");
                self.push(pick(&["", "", "C", "S", "V", "CV"], *modifiers));
                self.class(class);
                self.types += 1;
                self.params(params, !self.is_gnu());
            }
            (Shape::Structor(destroys, class, params), Dialect::Gnu) => {
                self.push(if *destroys { "_$_" } else { "__" });
                self.class(class);
                self.types += 1;
                if !destroys {
                    self.params(params, false);
                }
            }
            (Shape::Structor(destroys, class, params), _) => {
                self.push(if *destroys { "__dt__" } else { "__ct__" });
                self.class(class);
                self.params(params, true);
            }
            (Shape::Data(word, class), Dialect::Gnu) => {
                self.push("_");
                self.class(class);
                self.push("$");
                self.push(pick(&WORDS, *word));
            }
            (Shape::Data(word, class), _) => {
                self.push(pick(&WORDS, *word));
                self.push("__");
                self.class(class);
            }
            (Shape::Table(classes), Dialect::Gnu) => {
                self.push("_vt");
                for class in classes {
                    self.push("$");
                    self.class(class);
                }
                if classes.is_empty() {
                    self.push("$foo");
                }
            }
            (Shape::Table(classes), _) => {
                self.push("__vtbl");
                for class in classes {
                    self.push("__");
                    match class {
                        Class::Qualified(..) | Class::Template(..) => self.word(1),
                        class => self.class(class),
                    }
                }
                if classes.is_empty() {
                    self.push("__3foo");
                }
            }
            (Shape::TypeInfo(function, ty), _) => {
                self.push(if *function { "__tf" } else { "__ti" });
                self.ty(ty);
            }
            (Shape::Thunk(delta, of), _) => {
                self.push(&format!("__thunk_{delta}_"));
                self.shape(of);
            }
            (Shape::Keyed(destroys, of), Dialect::Gnu) => {
                self.push(if *destroys {
                    "_GLOBAL_$D$"
                } else {
                    "_GLOBAL_$I$"
                });
                self.shape(of);
            }
            (Shape::Keyed(destroys, of), _) => {
                self.push(if *destroys { "__std__" } else { "__sti__" });
                self.shape(of);
            }
            (Shape::Parameterized(word, marker, types), _) => {
                self.push(pick(&WORDS, *word));
                self.push(pick(&["__pt__", "__tm__", "__ps__"], *marker));
                let start = self.out.len();
                self.push("_");
                types.iter().for_each(|ty| self.ty(ty));
                let length = self.out.len() - start;
                self.out.insert_str(start, &length.to_string());
            }
            (Shape::Template(word, args, params), _) => {
                self.push(pick(&WORDS, *word));
                self.push("__");
                self.hp_args(args);
                self.params(params, true);
            }
        }
    }

    fn name(&mut self, name: &Name) {
        match name {
            Name::Plain(word) => self.push(pick(&WORDS, *word)),
            Name::Operator(choice) => {
                let operators = [
                    "__pl", "__as", "__eq", "__nw", "__dl", "__vn", "__vd", "__cl", "__vc", "__rf",
                    "__apl", "__ls", "__cm", "__cn", "op$plus",
                ];
                self.push(pick(&operators, *choice));
            }
            Name::Conversion(ty) => {
                self.push("__op");
                self.ty(ty);
            }
        }
    }

    fn params(&mut self, params: &Params, marked: bool) {
        if marked {
            self.push("F");
            if !self.is_gnu() {
                self.types = 0;
            }
        }
        // The dialects made from cfront count from one.
        let base = usize::from(!self.is_gnu());
        for param in &params.types {
            let added = match param {
                Param::Type(ty) => {
                    self.ty(ty);
                    1
                }
                Param::Back(_) | Param::Repeat(..) if self.types == 0 => {
                    self.push("i");
                    1
                }
                Param::Back(index) => {
                    self.push("T");
                    self.count(usize::from(*index) % self.types + base);
                    1
                }
                Param::Repeat(count, index) => {
                    let count = usize::from(*count) % 12;
                    self.push("N");
                    self.count(count);
                    self.count(usize::from(*index) % self.types + base);
                    count
                }
            };
            if !self.nested {
                self.types += added;
            }
        }
        if params.variadic {
            self.push("e");
        } else if params.types.is_empty() {
            self.push("v");
        }
        if let Some(ty) = &params.result
            && !self.nested
            && marked
            && self.dialect == Dialect::Edg
        {
            self.push("_");
            self.ty(ty);
        }
    }

    fn class(&mut self, class: &Class) {
        match class {
            Class::Plain(word) => self.word(*word),
            Class::Qualified(first, rest) => {
                let count = rest.len() + 1;
                if count > 9 {
                    self.push(&format!("Q_{count}_"));
                } else {
                    self.push(&format!("Q{count}"));
                }
                self.class(first);
                rest.iter().for_each(|class| self.class(class));
            }
            Class::HpTemplate(word, args) if self.dialect == Dialect::Hp => {
                self.word(*word);
                self.hp_args(args);
            }
            Class::HpTemplate(word, _) => self.word(*word),
            Class::Template(word, args) => {
                self.push("t");
                self.word(*word);
                self.count(args.len());
                for arg in args {
                    match arg {
                        Arg::Type(ty) => {
                            self.push("Z");
                            self.ty(ty);
                        }
                        Arg::Integer(ty, negative, value) => {
                            self.push(pick(&["i", "b", "c", "Ui", "l", "Sc"], *ty));
                            self.push(if *negative { "-" } else { "" });
                            self.push(&value.to_string());
                        }
                    }
                }
            }
        }
    }

    fn hp_args(&mut self, args: &[HpArg]) {
        self.push("X");
        for arg in args {
            match arg {
                HpArg::Type(ty) => {
                    self.push("T");
                    self.ty(ty);
                }
                HpArg::Integer(unsigned, sign, value) => {
                    self.push(if *unsigned { "U" } else { "S" });
                    match pick(&["P", "N", "M"], *sign) {
                        "M" => self.push("M"),
                        sign => self.push(&format!("{sign}{value}")),
                    }
                }
                HpArg::Literal(shape) => {
                    let mut literal = Self {
                        out: String::new(),
                        dialect: self.dialect,
                        types: 0,
                        nested: false,
                    };
                    literal.shape(shape);
                    self.push(&format!("A{}", literal.out.len()));
                    // The name must not start with a digit.
                    self.push(&literal.out);
                }
                HpArg::Name(word) => {
                    self.push("A");
                    self.word(*word);
                }
            }
        }
        // Without it, a type after the arguments could be one more.
        self.push("_");
    }

    /// A type that cannot name another: one in the parameters of a parameter.
    fn nested(&mut self, params: &Params) {
        let nested = std::mem::replace(&mut self.nested, true);
        // Types of a parameter are not counted, but those before it are.
        self.push("F");
        let types = self.types;
        for param in &params.types {
            match param {
                Param::Type(ty) => self.ty(ty),
                _ => self.push("c"),
            }
        }
        self.push(match (params.variadic, params.types.is_empty()) {
            (true, _) => "e",
            (false, true) => "v",
            (false, false) => "",
        });
        self.push("_");
        match &params.result {
            Some(ty) => self.ty(ty),
            None => self.push("v"),
        }
        self.types = types;
        self.nested = nested;
    }

    fn ty(&mut self, ty: &Type) {
        match ty {
            Type::Builtin(sign, choice) => {
                let signs = ["", "", "U", "S", "C", "CU", "V", "u", "J"];
                let types = [
                    "i", "v", "x", "l", "s", "b", "c", "w", "r", "d", "f", "I20_",
                ];
                self.push(pick(&signs, *sign));
                self.push(pick(&types, *choice));
            }
            Type::Class(class) => self.class(class),
            Type::Marked(class) => {
                self.push("G");
                self.class(class);
            }
            Type::Pointer(kind, to) => {
                self.push(pick(&["P", "P", "R", "O"], *kind));
                self.ty(to);
            }
            Type::Qualified(kind, of) => {
                self.push(pick(&["C", "V", "u"], *kind));
                self.ty(of);
            }
            Type::Array(length, of) => {
                self.push("A");
                if let Some(length) = length {
                    self.push(&length.to_string());
                }
                self.push("_");
                self.ty(of);
            }
            Type::Function(params) => self.nested(params),
            Type::Member(class, quals, params) => {
                self.push("M");
                self.class(class);
                self.push(pick(&["", "", "C", "V"], *quals));
                self.nested(params);
            }
            // In a type, all dialects count from zero.
            Type::Back(index) => match usize::from(*index).checked_rem(self.types) {
                Some(index) => {
                    self.push("PT");
                    self.count(index);
                }
                None => self.push("i"),
            },
        }
    }
}
