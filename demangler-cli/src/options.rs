//! What the two commands have in common: their options, and how they demangle.

use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use clap::{Args, Parser, ValueEnum};
use demangler::{Demangled, Demangler, Language, Scheme, Selector};

/// The options of both commands.
#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a switch of the command line"
)]
pub struct Options {
    /// Demangle only names of these languages or schemes
    #[arg(
        short = 's',
        long = "scheme",
        visible_alias = "format",
        value_name = "SCHEME",
        value_delimiter = ',',
        num_args = 1,
        action = clap::ArgAction::Set,
        default_value = "auto",
        hide_possible_values = true,
        hide_default_value = true
    )]
    pub schemes: Vec<Format>,

    /// Print functions without parameters, result and qualifiers
    #[arg(short = 'p', long = "no-params")]
    pub no_params: bool,

    /// Omit the hash of Rust names
    #[arg(long)]
    pub no_hash: bool,

    /// Ignore one leading underscore
    #[arg(
        short = '_',
        long = "strip-underscore",
        overrides_with = "no_strip_underscore"
    )]
    pub strip_underscore: bool,

    /// Do not ignore a leading underscore (the default)
    #[arg(short = 'n', long = "no-strip-underscore")]
    pub no_strip_underscore: bool,

    /// Use colors: `auto` (in a terminal), `always` or `never`
    #[arg(
        long,
        value_enum,
        value_name = "WHEN",
        num_args = 0..=1,
        require_equals = true,
        default_value = "auto",
        default_missing_value = "always",
        hide_possible_values = true,
        hide_default_value = true
    )]
    pub color: When,

    // `-v` is what `c++filt` has.
    /// Print the version
    #[arg(short = 'V', long, visible_short_alias = 'v', action = clap::ArgAction::Version)]
    version: Option<bool>,
}

/// When to use colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum When {
    /// In a terminal, unless `NO_COLOR` is set.
    Auto,
    /// Always.
    Always,
    /// Never.
    Never,
}

/// The values of `--scheme`, for the help of both commands.
pub const SCHEMES: &str = "\
Schemes, separated by commas and tried in this order:
  auto                  any, if the name is clearly mangled (default)
  none                  no name
  c++ (cpp)             all of: itanium (gnu-v3), msvc, gnu-v2 (gnu), arm, edg, hp
  rust                  all of: rust-v0, rust-legacy
  swift                 all of: swift-stable, swift-legacy
  ada (gnat), d (dlang), delphi, fortran, go, java (jni), kotlin, objc, ocaml";

/// A value of `--scheme`: a language, or one of its schemes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Auto,
    None,
    #[value(name = "c++", alias = "cpp")]
    Cpp,
    #[value(alias = "gnu-v3")]
    Itanium,
    Msvc,
    #[value(alias = "gnu")]
    GnuV2,
    Arm,
    Edg,
    Hp,
    Rust,
    RustV0,
    RustLegacy,
    Swift,
    SwiftStable,
    SwiftLegacy,
    #[value(alias = "gnat")]
    Ada,
    #[value(alias = "dlang")]
    D,
    Delphi,
    Fortran,
    Go,
    #[value(alias = "jni")]
    Java,
    Kotlin,
    Objc,
    Ocaml,
}

impl Format {
    /// The names it stands for. None for `auto` and `none`.
    fn selector(self) -> Option<Selector> {
        Some(match self {
            Self::Auto | Self::None => return None,
            Self::Cpp => Language::Cpp.into(),
            Self::Itanium => Scheme::CppItanium.into(),
            Self::Msvc => Scheme::CppMsvc.into(),
            Self::GnuV2 => Scheme::CppGnuV2.into(),
            Self::Arm => Scheme::CppArm.into(),
            Self::Edg => Scheme::CppEdg.into(),
            Self::Hp => Scheme::CppHp.into(),
            Self::Rust => Language::Rust.into(),
            Self::RustV0 => Scheme::RustV0.into(),
            Self::RustLegacy => Scheme::RustLegacy.into(),
            Self::Swift => Language::Swift.into(),
            Self::SwiftStable => Scheme::SwiftStable.into(),
            Self::SwiftLegacy => Scheme::SwiftLegacy.into(),
            Self::Ada => Language::Ada.into(),
            Self::D => Language::D.into(),
            Self::Delphi => Language::Delphi.into(),
            Self::Fortran => Language::Fortran.into(),
            Self::Go => Language::Go.into(),
            Self::Java => Language::Java.into(),
            Self::Kotlin => Language::KotlinNative.into(),
            Self::Objc => Language::ObjC.into(),
            Self::Ocaml => Language::OCaml.into(),
        })
    }
}

/// Which names to demangle.
#[derive(Debug)]
enum Names {
    /// None.
    None,
    /// Those that are clearly mangled.
    Auto(Demangler),
    /// Those of the chosen schemes.
    Chosen(demangler::Selection),
}

/// Demangles names as the options say.
#[derive(Debug)]
pub struct Reader {
    names: Names,
    no_params: bool,
    no_hash: bool,
    strip_underscore: bool,
}

impl Reader {
    /// `None` when `auto` or `none` is among others.
    pub fn new(options: &Options) -> Option<Self> {
        let names = match options.schemes.as_slice() {
            [Format::Auto] => Names::Auto(Demangler::new()),
            [Format::None] => Names::None,
            formats => {
                let mut selection = Demangler::new().selection();
                for format in formats {
                    selection = selection.prefer(format.selector()?);
                }
                Names::Chosen(selection)
            }
        };
        Some(Self {
            names,
            no_params: options.no_params,
            no_hash: options.no_hash,
            strip_underscore: options.strip_underscore,
        })
    }

    /// True when the user did not say which names there are.
    pub const fn is_auto(&self) -> bool {
        matches!(self.names, Names::Auto(_))
    }

    /// The name without the underscore to ignore.
    pub fn stripped<'a>(&self, symbol: &'a [u8]) -> &'a [u8] {
        match symbol.strip_prefix(b"_") {
            Some(rest) if self.strip_underscore => rest,
            _ => symbol,
        }
    }

    /// Demangle `symbol`. `None` when no name is to be demangled.
    pub fn demangle<'a>(
        &self,
        symbol: &'a [u8],
    ) -> Option<Result<Demangled<'a>, demangler::Error>> {
        let symbol = self.stripped(symbol);
        let result = match &self.names {
            Names::None => return None,
            Names::Auto(demangler) => demangler.demangle_bytes(symbol),
            Names::Chosen(selection) => selection.demangle_bytes(symbol),
        };
        Some(result.map(|mut name| {
            if self.no_params {
                name = name.without_parameters();
            }
            if self.no_hash {
                name = name.without_hash();
            }
            name
        }))
    }
}

#[cfg(test)]
impl Reader {
    /// The reader of `--scheme=schemes`.
    pub fn test(schemes: &str) -> Self {
        #[derive(Debug, Parser)]
        #[command(version, disable_version_flag = true)]
        struct Command {
            #[command(flatten)]
            options: Options,
        }
        let args = ["test".into(), "--scheme".into(), schemes.into()];
        Self::new(&parse::<Command>(args).unwrap().options).unwrap()
    }
}

/// Read the command line.
///
/// An Objective-C method, `-[Foo bar]`, is a symbol and not options: it and what
/// follows it are taken as if after `--`.
pub fn parse<P: Parser>(args: impl IntoIterator<Item = OsString>) -> Result<P, clap::Error> {
    let mut args: Vec<OsString> = args.into_iter().collect();
    let first = args
        .iter()
        .position(|arg| arg == "--" || arg.as_encoded_bytes().starts_with(b"-["));
    if let Some(at) = first
        && args.get(at).is_some_and(|arg| arg != "--")
    {
        args.insert(at, "--".into());
    }
    P::try_parse_from(args)
}

/// The error of a list with `auto` or `none` and something else.
fn alone<P: Parser>() -> clap::Error {
    P::command().error(
        clap::error::ErrorKind::ArgumentConflict,
        "the schemes `auto` and `none` cannot be combined with others",
    )
}

/// Run a command, which `run` does with the parsed command line.
pub fn main<P: Parser>(
    options: impl Fn(&P) -> &Options,
    run: impl Fn(&P, &Reader, &mut dyn Write, bool) -> io::Result<()>,
) -> ExitCode {
    let parsed = parse::<P>(std::env::args_os()).and_then(|command| {
        Ok((
            Reader::new(options(&command)).ok_or_else(alone::<P>)?,
            command,
        ))
    });
    let (reader, command) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            // The help and the version are here too. Nothing is left if this fails.
            let _ = error.print();
            return ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(2));
        }
    };
    let stdout = io::stdout();
    let has_no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
    let color = match options(&command).color {
        When::Auto => stdout.is_terminal() && !has_no_color,
        When::Always => true,
        When::Never => false,
    };
    let mut out = io::BufWriter::new(stdout.lock());
    let result = run(&command, &reader, &mut out, color).and_then(|()| out.flush());
    if result.is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
