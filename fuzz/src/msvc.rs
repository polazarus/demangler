//! Microsoft C++ names, as `MicrosoftDemangle.cpp` of LLVM reads them.

use crate::pick;
use arbitrary::Arbitrary;
use std::fmt;

/// `? <name> <encoding>`, or a name that the compiler makes.
#[derive(Arbitrary, Debug)]
pub struct Symbol {
    shape: Shape,
    suffix: u8,
}

#[derive(Arbitrary, Debug)]
enum Shape {
    Plain(Entity),
    Member(Entity),
    Table(u8, Scope, u8, Vec<TypeName>),
    VcallThunk(Scope, u8, u8),
    Guard(u8, Scope, u8),
    Text(bool, Vec<u8>),
    TypeDescriptor(Type),
    TypeName(Type),
    BaseDescriptor([Number; 4], Scope),
    Hierarchy(bool, Scope),
    Initializer(bool, Entity),
    StaticInitializer(Name, Scope, Type, bool, Signature),
    ThreadSafeGuard(u8, Scope),
    Md5,
    Exception(u8, u8, Entity),
    Throw(u8, u8, Type),
}

#[derive(Arbitrary, Debug)]
struct Entity {
    name: Name,
    scope: Scope,
    encoding: Encoding,
}

#[derive(Arbitrary, Debug)]
enum Encoding {
    Variable(u8, Type, u8),
    Function(u8, [Number; 4], Signature),
    Bare,
}

#[derive(Arbitrary, Debug)]
struct Signature {
    this: This,
    convention: u8,
    result: Option<Box<Type>>,
    params: Vec<Param>,
    variadic: bool,
    noexcept: bool,
}

#[derive(Arbitrary, Debug)]
struct This {
    extension: u8,
    reference: u8,
    quals: u8,
}

#[derive(Arbitrary, Debug)]
enum Param {
    Type(Type),
    Back(u8),
}

#[derive(Arbitrary, Debug)]
enum Name {
    Plain(Word),
    Operator(u8),
    Conversion,
    Literal(u8),
    Template(Box<Template>),
}

#[derive(Arbitrary, Debug)]
enum Word {
    New(u8),
    Back(u8),
}

#[derive(Arbitrary, Debug)]
struct Template {
    name: u8,
    operator: Option<u8>,
    args: Vec<Arg>,
}

#[derive(Arbitrary, Debug)]
struct Scope(Vec<Piece>);

#[derive(Arbitrary, Debug)]
enum Piece {
    Word(Word),
    Template(Template),
    Anonymous(bool),
    Local(u8, Box<Entity>),
}

#[derive(Arbitrary, Debug)]
struct TypeName {
    template: Option<Box<Template>>,
    word: Word,
    scope: Scope,
}

#[derive(Arbitrary, Debug)]
enum Arg {
    Type(Type),
    Qualified(u8, Type),
    Alias(TypeName),
    Integer(Number),
    Auto(Type, Number),
    Symbol(u8, Box<Entity>, [Number; 3]),
    Offsets(bool, [Number; 3]),
    Empty(u8),
}

#[derive(Arbitrary, Debug)]
enum Number {
    Small(u8),
    Large(bool, u32),
}

#[derive(Arbitrary, Debug)]
enum Type {
    Builtin(u8),
    Tagged(u8, TypeName),
    Pointer {
        kind: u8,
        extension: u8,
        auth: bool,
        quals: u8,
        to: Box<Type>,
    },
    Function(u8, Signature),
    Member(u8, TypeName, Signature),
    Field(u8, u8, TypeName, Box<Type>),
    Array {
        kind: u8,
        quals: u8,
        dimensions: Vec<Number>,
        element_quals: Option<u8>,
        of: Box<Type>,
    },
    Bare(Signature),
    Custom(Word),
}

const WORDS: [&str; 10] = [
    "a",
    "foo",
    "Bar",
    "x1",
    "_y",
    "vector",
    "std",
    "<lambda_1>",
    "<unnamed-type-u>",
    "allocator",
];
const QUALS: [&str; 5] = ["A", "A", "B", "C", "D"];
const EXTENSIONS: [&str; 6] = ["", "E", "E", "EI", "EF", "EIF"];

#[derive(Default)]
struct Writer {
    out: String,
    /// The names that a digit can stand for, in order.
    names: Vec<String>,
    /// How many types of parameters a digit can stand for.
    types: usize,
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut writer = Writer::default();
        writer.shape(&self.shape);
        f.write_str(&writer.out)?;
        f.write_str(pick(&["", "", "", ".cold", ".1"], self.suffix))
    }
}

impl Writer {
    fn push(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn remember(&mut self, name: &str) {
        if self.names.len() < 10 && !self.names.iter().any(|known| known == name) {
            self.names.push(name.to_owned());
        }
    }

    fn number(&mut self, number: &Number) {
        match *number {
            Number::Small(value) => self.push(&(value % 10).to_string()),
            Number::Large(negative, value) => {
                self.push(if negative { "?" } else { "" });
                self.unsigned(value);
            }
        }
    }

    /// Hexadecimal digits from `A` to `P`, then `@`.
    fn unsigned(&mut self, value: u32) {
        for digit in format!("{value:x}").chars() {
            let digit = digit
                .to_digit(16)
                .and_then(|digit| u8::try_from(digit).ok());
            self.out.push(char::from(b'A' + digit.unwrap_or(0)));
        }
        self.push("@");
    }

    fn shape(&mut self, shape: &Shape) {
        match shape {
            Shape::Plain(entity) | Shape::Member(entity) => self.entity(entity),
            Shape::Table(kind, scope, quals, targets) => {
                self.push(pick(&["??_7", "??_8", "??_S", "??_R4"], *kind));
                self.scope(scope);
                self.push("6");
                self.push(pick(&QUALS, *quals));
                targets.iter().for_each(|target| self.type_name(target));
                self.push("@");
            }
            Shape::VcallThunk(scope, offset, convention) => {
                self.push("??_9");
                self.scope(scope);
                self.push("$B");
                self.unsigned((*offset).into());
                self.push("A");
                self.convention(*convention);
            }
            Shape::Guard(kind, scope, index) => {
                self.push(pick(&["??_B", "??__J"], *kind));
                self.scope(scope);
                self.push("5");
                self.unsigned((*index).into());
            }
            Shape::Text(wide, text) => self.text(*wide, text),
            Shape::TypeDescriptor(ty) => {
                self.push("??_R0");
                self.ty(ty);
                self.push("@8");
            }
            Shape::TypeName(ty) => {
                self.push(".?A");
                self.ty(ty);
            }
            Shape::BaseDescriptor(numbers, scope) => {
                self.push("??_R1");
                for (index, number) in numbers.iter().enumerate() {
                    match *number {
                        Number::Large(_, value) if index != 1 => self.unsigned(value),
                        _ => self.number(number),
                    }
                }
                self.scope(scope);
                self.push("8");
            }
            Shape::Hierarchy(array, scope) => {
                self.push(if *array { "??_R2" } else { "??_R3" });
                self.scope(scope);
                self.push("8");
            }
            Shape::Initializer(exit, entity) => {
                self.push(if *exit { "??__F" } else { "??__E" });
                self.name(&entity.name);
                self.scope(&entity.scope);
                self.push("YAXXZ");
            }
            Shape::StaticInitializer(name, scope, ty, member, signature) => {
                self.push(if *member { "??__E?" } else { "??__E" });
                self.name(name);
                self.scope(scope);
                self.variable(2, ty, 0);
                self.push(if *member { "@@" } else { "@" });
                self.push("Y");
                self.signature(signature, false);
            }
            Shape::ThreadSafeGuard(index, scope) => {
                self.push(&format!("?$TSS{index}@"));
                self.remember(&format!("$TSS{index}"));
                if scope.0.is_empty() {
                    self.word(&Word::New(1));
                }
                self.scope(scope);
                self.push("4HA");
            }
            Shape::Md5 => self.push("??@0123456789abcdef0123456789abcdef@"),
            Shape::Exception(kind, number, entity) => {
                let kinds = [
                    "$unwind$",
                    "$pdata$",
                    "$chain$",
                    "$cppxdata$",
                    "$ip2state$",
                    "$tryMap$",
                    "__ehhandler$",
                    "__ehfuncinfo$",
                    "__sehtable$",
                    "__catchsym$",
                    "__unwindfunclet$",
                ];
                let kind = pick(&kinds, *kind);
                self.push(kind);
                if matches!(kind, "$chain$" | "$ip2state$") {
                    self.push(&format!("{number}$"));
                }
                self.entity(entity);
                if matches!(kind, "__catchsym$" | "__unwindfunclet$") {
                    self.push(&format!("${number}"));
                }
            }
            Shape::Throw(kind, count, ty) => {
                let kind = pick(&["_TI", "_TIC", "_CTA", "_CT??_R0"], *kind);
                self.push(kind);
                let descriptor = kind.ends_with("R0");
                if !descriptor {
                    self.push(&count.to_string());
                }
                self.push("?A");
                self.ty(ty);
                if descriptor {
                    self.push(&format!("@8{count}"));
                }
            }
        }
    }

    fn text(&mut self, wide: bool, text: &[u8]) {
        let text = &text[..text.len().min(16)];
        self.push(if wide { "??_C@_1" } else { "??_C@_0" });
        let units = u32::try_from(text.len()).unwrap_or(0) + 1;
        self.unsigned(if wide { 2 * units } else { units });
        self.push("GFHDHEDB@");
        for &byte in text.iter().chain(&[0]) {
            if wide {
                self.push("?$AA");
            }
            match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' => self.out.push(char::from(byte)),
                0xc1..=0xda => self.push(&format!("?{}", char::from(byte - 0xc1 + b'A'))),
                0xe1..=0xfa => self.push(&format!("?{}", char::from(byte - 0xe1 + b'a'))),
                0x01..=0x0a => self.push(&format!("?{}", byte - 1)),
                _ => {
                    let digit = |digit| char::from(b'A' + digit);
                    self.push("?$");
                    self.out.push(digit(byte >> 4));
                    self.out.push(digit(byte & 15));
                }
            }
        }
        self.push("@");
    }

    fn entity(&mut self, entity: &Entity) {
        self.push("?");
        self.name(&entity.name);
        self.scope(&entity.scope);
        match &entity.encoding {
            Encoding::Variable(storage, ty, quals) => self.variable(*storage, ty, *quals),
            Encoding::Function(class, numbers, signature) => {
                self.function(*class, numbers, signature);
            }
            Encoding::Bare => self.push("9"),
        }
    }

    fn variable(&mut self, storage: u8, ty: &Type, quals: u8) {
        self.push(pick(&["0", "1", "2", "3", "4"], storage));
        self.ty(ty);
        // A pointer has the qualifiers of what it points to once more.
        match ty {
            Type::Pointer { extension, .. }
            | Type::Array {
                kind: extension, ..
            } => {
                self.push(pick(&EXTENSIONS, *extension));
                self.push(pick(&QUALS, quals));
            }
            Type::Member(_, class, _) | Type::Field(_, _, class, _) => {
                self.push("EQ");
                self.type_name(class);
            }
            _ => self.push(pick(&QUALS, quals)),
        }
    }

    fn function(&mut self, class: u8, numbers: &[Number; 4], signature: &Signature) {
        let classes = [
            "Y", "Y", "Q", "Q", "A", "C", "E", "I", "K", "M", "S", "U", "G", "O", "W", "Z", "X",
            "$4", "$0", "$R4", "$$J0Y",
        ];
        let class = pick(&classes, class);
        self.push(class);
        let adjustments = match class {
            "G" | "O" | "W" | "X" => 1,
            "$4" | "$0" => 2,
            "$R4" => 4,
            _ => 0,
        };
        for number in &numbers[..adjustments] {
            self.number(number);
        }
        let has_this = !matches!(class, "Y" | "Z" | "C" | "K" | "S" | "$$J0Y");
        self.signature(signature, has_this);
    }

    fn convention(&mut self, convention: u8) {
        self.push(pick(&["A", "A", "E", "G", "I", "Q", "S", "W"], convention));
    }

    fn signature(&mut self, signature: &Signature, has_this: bool) {
        if has_this {
            self.push(pick(&EXTENSIONS, signature.this.extension));
            self.push(pick(&["", "", "G", "H"], signature.this.reference));
            self.push(pick(&QUALS, signature.this.quals));
        }
        self.convention(signature.convention);
        match &signature.result {
            Some(ty) => {
                if let Type::Tagged(quals, _) = **ty {
                    self.push("?");
                    self.push(pick(&QUALS, quals));
                }
                self.ty(ty);
            }
            None => self.push("@"),
        }
        for param in &signature.params {
            match param {
                Param::Back(index) if self.types > 0 => {
                    self.push(&(usize::from(*index) % self.types).to_string());
                }
                Param::Back(_) => self.push("H"),
                Param::Type(ty) => {
                    let start = self.out.len();
                    self.ty(ty);
                    if self.out.len() - start > 1 {
                        self.types = (self.types + 1).min(10);
                    }
                }
            }
        }
        self.push(match (signature.variadic, signature.params.is_empty()) {
            (true, _) => "Z",
            (false, true) => "X",
            (false, false) => "@",
        });
        self.push(if signature.noexcept { "_E" } else { "Z" });
    }

    fn word(&mut self, word: &Word) {
        match word {
            Word::Back(index) if !self.names.is_empty() => {
                self.push(&(usize::from(*index) % self.names.len()).to_string());
            }
            Word::New(word) | Word::Back(word) => {
                let word = pick(&WORDS, *word);
                self.push(word);
                self.push("@");
                self.remember(word);
            }
        }
    }

    fn name(&mut self, name: &Name) {
        match name {
            Name::Plain(word) => self.word(word),
            Name::Operator(choice) => {
                let operators = [
                    "0", "1", "2", "3", "4", "8", "A", "H", "R", "Z", "_0", "_6", "_D", "_E", "_F",
                    "_G", "_H", "_O", "_U", "_V", "__L", "__M", "__A",
                ];
                self.push("?");
                self.push(pick(&operators, *choice));
            }
            Name::Conversion => self.push("?B"),
            Name::Literal(word) => {
                self.push("?__K");
                self.push(pick(&WORDS, *word));
                self.push("@");
            }
            Name::Template(template) => self.template(template, true),
        }
    }

    /// The name of a function can be an operator, that of a type cannot.
    fn template(&mut self, template: &Template, function: bool) {
        let start = self.out.len();
        self.push("?$");
        let names = std::mem::take(&mut self.names);
        let types = std::mem::take(&mut self.types);
        match template.operator {
            Some(operator) if function => self.name(&Name::Operator(operator)),
            _ => self.word(&Word::New(template.name)),
        }
        template.args.iter().for_each(|arg| self.arg(arg));
        self.push("@");
        self.names = names;
        self.types = types;
        if !function {
            let name = self.out[start..].to_owned();
            self.remember(&name);
        }
    }

    fn arg(&mut self, arg: &Arg) {
        match arg {
            Arg::Type(ty) => self.ty(ty),
            Arg::Qualified(quals, ty) => {
                self.push("$$C");
                self.push(pick(&QUALS, *quals));
                self.ty(ty);
            }
            Arg::Alias(name) => {
                self.push("$$Y");
                self.type_name(name);
            }
            Arg::Integer(number) => {
                self.push("$0");
                self.number(number);
            }
            Arg::Auto(ty, number) => {
                self.push("$M");
                self.ty(ty);
                self.push("0");
                self.number(number);
            }
            Arg::Symbol(kind, entity, numbers) => {
                let kind = pick(&["$1", "$E", "$H", "$I", "$J"], *kind);
                self.push(kind);
                self.entity(entity);
                let count = match kind {
                    "$H" => 1,
                    "$I" => 2,
                    "$J" => 3,
                    _ => 0,
                };
                numbers[..count]
                    .iter()
                    .for_each(|number| self.number(number));
            }
            Arg::Offsets(three, numbers) => {
                self.push(if *three { "$G" } else { "$F" });
                let count = if *three { 3 } else { 2 };
                numbers[..count]
                    .iter()
                    .for_each(|number| self.number(number));
            }
            Arg::Empty(kind) => self.push(pick(&["$S", "$$V", "$$Z", "$$$V"], *kind)),
        }
    }

    fn scope(&mut self, scope: &Scope) {
        for piece in &scope.0 {
            match piece {
                Piece::Word(word) => self.word(word),
                Piece::Template(template) => self.template(template, false),
                Piece::Anonymous(keyed) => {
                    self.push(if *keyed { "?A0x1f2e3d4c@" } else { "?A@" });
                    if *keyed {
                        self.remember("`anonymous namespace'");
                    }
                }
                Piece::Local(index, entity) => {
                    self.push("?");
                    match index {
                        0..=9 => self.push(&index.to_string()),
                        index => self.unsigned((*index).into()),
                    }
                    self.push("?");
                    self.entity(entity);
                }
            }
        }
        self.push("@");
    }

    fn type_name(&mut self, name: &TypeName) {
        match &name.template {
            Some(template) => self.template(template, false),
            None => self.word(&name.word),
        }
        self.scope(&name.scope);
    }

    fn ty(&mut self, ty: &Type) {
        match ty {
            Type::Builtin(choice) => {
                let types = [
                    "H", "D", "C", "E", "F", "G", "I", "J", "K", "M", "N", "O", "_N", "_J", "_K",
                    "_W", "_Q", "_S", "_U", "_L", "_P", "_T", "$$T",
                ];
                self.push(pick(&types, *choice));
            }
            Type::Tagged(kind, name) => {
                self.push(pick(&["V", "U", "T", "W4"], *kind));
                self.type_name(name);
            }
            Type::Pointer {
                kind,
                extension,
                auth,
                quals,
                to,
            } => {
                self.push(pick(&["P", "A", "Q", "R", "S", "$$Q"], *kind));
                self.push(pick(&EXTENSIONS, *extension));
                if *auth {
                    self.push("__ptrauth012");
                }
                self.push(pick(&QUALS, *quals));
                match **to {
                    Type::Builtin(0) => self.push("X"),
                    ref to => self.ty(to),
                }
            }
            Type::Function(kind, signature) => {
                self.push(pick(&["P6", "A6", "Q6", "$$Q6"], *kind));
                self.signature(signature, false);
            }
            Type::Member(kind, class, signature) => {
                self.push(pick(&["P8", "Q8", "S8"], *kind));
                self.type_name(class);
                self.signature(signature, true);
            }
            Type::Field(kind, quals, class, ty) => {
                self.push(pick(&["P", "Q", "PE", "QE"], *kind));
                self.push(pick(&["Q", "R", "S", "T"], *quals));
                self.type_name(class);
                self.ty(ty);
            }
            Type::Array {
                kind,
                quals,
                dimensions,
                element_quals,
                of,
            } => {
                self.push(pick(&["P", "A", "Q"], *kind));
                self.push(pick(&EXTENSIONS, *kind));
                self.push(pick(&QUALS, *quals));
                self.push("Y");
                let dimensions = &dimensions[..dimensions.len().min(10)];
                match dimensions.len() {
                    0 => self.push("02"),
                    count => self.push(&(count - 1).to_string()),
                }
                for dimension in dimensions {
                    match *dimension {
                        Number::Small(_) => self.number(dimension),
                        Number::Large(_, value) => self.unsigned(value),
                    }
                }
                if let Some(quals) = element_quals {
                    self.push("$$C");
                    self.push(pick(&QUALS, *quals));
                }
                self.ty(of);
            }
            Type::Bare(signature) => {
                self.push("$$A6");
                self.signature(signature, false);
            }
            Type::Custom(word) => {
                self.push("?");
                self.word(word);
                self.push("@");
            }
        }
    }
}
