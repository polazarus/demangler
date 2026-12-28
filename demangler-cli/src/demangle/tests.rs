use super::*;
use std::io::Cursor;

fn parse(args: &[&str]) -> Result<Command, clap::Error> {
    let args = std::iter::once(&"demangle").chain(args).map(OsString::from);
    options::parse(args)
}

fn invoke(args: &[&str], input: &[u8]) -> String {
    let command = parse(args).unwrap();
    let reader = Reader::new(&command.options).unwrap();
    let style = explain::Style {
        color: command.options.color == options::When::Always,
        width: 80,
    };
    let mut out = Vec::new();
    run(&command, &reader, &mut Cursor::new(input), &mut out, style).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn the_command_line_is_consistent() {
    use clap::CommandFactory;
    Command::command().debug_assert();
}

#[test]
fn names_are_demangled_or_printed_as_they_are() {
    let names = ["main", "_ZN3Foo3barEv", "_Z", "-", "$sSiD"];
    let expected = "main\nFoo::bar()\n_Z\n-\nSwift.Int\n";
    assert_eq!(invoke(&names, b"ignored\n"), expected);
}

#[test]
fn names_are_read_one_per_line() {
    let input = b"main\r\n_Z1fv\n\xff\xfe\nplain";
    for args in [&[][..], &["-"]] {
        assert_eq!(invoke(args, input), "main\nf()\n\\xff\\xfe\nplain\n");
    }
}

#[test]
fn options_are_applied() {
    for (args, expected) in [
        (&["-p", "_Z1fi"][..], "f\n"),
        (&["--no-params", "_Z1fi"], "f\n"),
        (&["_RNvCs1234_1a1b"], "a[3c1c0]::b\n"),
        (&["--no-hash", "_RNvCs1234_1a1b"], "a::b\n"),
        (
            &["--no-hash", "--color", "_RNvCs1234_1a1b"],
            "\x1b[36ma\x1b[0m::\x1b[1;33mb\x1b[0m\n",
        ),
        (&["-_", "__Z1fi", "_Z1fi"], "f(int)\n_Z1fi\n"),
        (&["-_", "-n", "_Z1fi"], "f(int)\n"),
        (&["-n", "-_", "_Z1fi"], "_Z1fi\n"),
        (&["--scheme", "rust", "_Z1fi", "_RNvC1a1b"], "_Z1fi\na::b\n"),
        (
            &["--format=gnu-v3,rust", "_Z1fi", "_RNvC1a1b"],
            "f(int)\na::b\n",
        ),
        (&["-s", "gnat", "a__b"], "a.b\n"),
        (&["-s", "auto", "-s", "rust", "_Z1fi"], "_Z1fi\n"),
        (&["-snone", "_Z1fi"], "_Z1fi\n"),
        (&["_Z1fv", "--color"], "\x1b[1;33mf\x1b[0m()\n"),
        (&["--color=always", "--color=never", "_Z1fv"], "f()\n"),
        (&["--", "--help", "-x"], "--help\n-x\n"),
        // An Objective-C method is not an option.
        (&["-p", "-[Foo bar]", "_Z1fi"], "-[Foo bar]\nf\n"),
        (&["--", "-[Foo bar]"], "-[Foo bar]\n"),
    ] {
        // A repeated option is the last one.
        assert_eq!(invoke(args, b""), expected, "{args:?}");
    }
}

#[test]
fn every_scheme_can_be_chosen() {
    use clap::ValueEnum;
    for format in options::Format::value_variants() {
        let value = format.to_possible_value().unwrap();
        for name in value.get_name_and_aliases() {
            assert!(SCHEMES.contains(name), "{name}");
            let _ = invoke(&["-s", name, "main"], b"");
        }
    }
}

#[test]
fn an_empty_line_separates_explanations() {
    let expected = "  a\n  not a mangled name\n\n  b\n  not a mangled name\n";
    assert_eq!(invoke(&["-e", "a", "b"], b""), expected);
    assert_eq!(invoke(&["--explain"], b"a\nb\n"), expected);
    let none = invoke(&["-e", "-s", "none", "_Z1fv"], b"");
    assert_eq!(none, "  _Z1fv\n  not demangled\n");
}

#[test]
fn a_wrong_command_line_is_an_error() {
    for args in [
        &["--colour"][..],
        &["--color=blue"],
        &["--stream"],
        &["-x"],
        &["-s", "bogus"],
    ] {
        assert_eq!(parse(args).unwrap_err().exit_code(), 2, "{args:?}");
    }
    let command = parse(&["-s", "auto,rust"]).unwrap();
    assert!(Reader::new(&command.options).is_none());
    // `--help` and `--version` are not errors.
    for args in [["-h"], ["--help"], ["-V"], ["-v"], ["--version"]] {
        assert_eq!(parse(&args).unwrap_err().exit_code(), 0, "{args:?}");
    }
}
