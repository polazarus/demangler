use super::*;
use std::io::Cursor;

fn try_parse(args: &[&str]) -> Result<(Mode, Options, Reader), clap::Error> {
    parse(
        std::iter::once(&"demangler")
            .chain(args)
            .map(OsString::from),
    )
}

fn invoke(args: &[&str], input: &[u8]) -> String {
    let (mode, options, reader) = try_parse(args).unwrap();
    let style = explain::Style {
        color: options.color == When::Always,
        width: 80,
    };
    let mut out = Vec::new();
    run(&mode, &reader, &mut Cursor::new(input), &mut out, style).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn the_command_line_is_consistent() {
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
    assert_eq!(invoke(&["explain", "a", "b"], b""), expected);
    assert_eq!(invoke(&["explain"], b"a\nb\n"), expected);
    let none = invoke(&["explain", "-s", "none", "_Z1fv"], b"");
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
        &["-s", "auto,rust"],
        &["-e", "_Z1fv"],
        &["filter", "-t"],
    ] {
        assert_eq!(try_parse(args).unwrap_err().exit_code(), 2, "{args:?}");
    }
    // `--help` and `--version` are not errors.
    for args in [
        &["-h"][..],
        &["--help"],
        &["-V"],
        &["-v"],
        &["--version"],
        &["filter", "--help"],
        &["filter", "--version"],
        &["explain", "-h"],
    ] {
        assert_eq!(try_parse(args).unwrap_err().exit_code(), 0, "{args:?}");
    }
}

/// Only the first word is a subcommand, so that the others can be any symbol.
#[test]
fn a_subcommand_comes_first() {
    for args in [
        &["main", "filter", "explain"][..],
        &["--", "main", "filter", "explain"],
    ] {
        assert_eq!(invoke(args, b""), "main\nfilter\nexplain\n");
    }
    assert_eq!(invoke(&["--", "filter"], b""), "filter\n");
    assert_eq!(invoke(&["-p", "--", "explain"], b""), "explain\n");
    assert_eq!(invoke(&["filter", "filter"], b""), "filter\n");
    assert_eq!(invoke(&["help"], b""), "help\n");
    assert_eq!(invoke(&["filt"], b""), "filt\n");
    assert_eq!(invoke(&["-p", "main", "filter"], b""), "main\nfilter\n");
    assert_eq!(invoke(&["-p", "-[A b]", "filter"], b""), "-[A b]\nfilter\n");
    let error = try_parse(&["main", "-p", "filter"]).unwrap_err();
    assert_eq!(error.exit_code(), 2);
    assert!(error.to_string().contains("after a symbol"));
}

#[test]
fn demangle_is_the_default() {
    for args in [&["-p", "_Z1fi", "main"][..], &["-p"], &["-p", "-"]] {
        let named: Vec<_> = std::iter::once(&"demangle").chain(args).copied().collect();
        let input = b"_Z1fi\nmain\n";
        assert_eq!(invoke(args, input), "f\nmain\n", "{args:?}");
        assert_eq!(invoke(&named, input), "f\nmain\n", "{args:?}");
    }
    // Its symbols can have the name of a subcommand.
    assert_eq!(invoke(&["demangle", "filter"], b""), "filter\n");
    assert_eq!(invoke(&["--", "demangle"], b""), "demangle\n");
}

#[test]
fn names_can_end_with_nul() {
    // An empty name counts, the last NUL can be missing, and no byte is dropped.
    let input = b"_Z1fv\0\0a\nb\r\0\xff\0_Z1gv";
    for args in [
        &["-0"][..],
        &["--null", "-"],
        &["demangle", "-0"],
        &["-0", "demangle"],
    ] {
        let expected = "f()\0\0a\nb\r\0\\xff\0g()\0";
        assert_eq!(invoke(args, input), expected, "{args:?}");
    }
    assert_eq!(invoke(&["-0"], b""), "");
    assert_eq!(invoke(&["-0"], b"\0\0"), "\0\0");
    assert_eq!(invoke(&["-0p", "_Z1fi", "main"], b""), "f\0main\0");
    // Without it, NUL is a byte like others.
    assert_eq!(invoke(&[], b"a\0b\n").lines().count(), 1);

    let lines = invoke(&["explain"], b"_Z1fv\na\n");
    assert_eq!(invoke(&["explain", "-0"], b"_Z1fv\0a\0"), lines);
    assert_eq!(invoke(&["-0", "explain"], b"_Z1fv\0a"), lines);
    assert!(try_parse(&["filter", "-0"]).is_err());
    assert!(try_parse(&["-0", "filter"]).is_err());
    assert_eq!(invoke(&["filter"], b"_Z1fv\0_Z1gv\0"), "f()\0g()\0");
}

#[test]
fn options_are_before_or_after_the_subcommand() {
    for args in [
        &["filter", "-p", "-s", "rust,c++"][..],
        &["-p", "filter", "-s", "rust,c++"],
        &["-ps", "rust,c++", "filter"],
        &["-s", "go", "filter", "-p", "--format=rust,c++"],
    ] {
        assert_eq!(invoke(args, b"<_Z1fi> _RNvC1a1b"), "<f> a::b", "{args:?}");
    }
    let explained = invoke(&["explain", "--no-hash", "_RNvCs1234_1a1b"], b"");
    let before = invoke(&["--no-hash", "explain", "_RNvCs1234_1a1b"], b"");
    assert_eq!(before, explained);
    // What only `filter` has is after it.
    assert_eq!(invoke(&["-p", "filter", "-r"], b"_Z1fi"), "f");
    assert!(try_parse(&["-r", "filter"]).is_err());
}

fn filter(args: &[&str], input: &str) -> String {
    let args: Vec<_> = std::iter::once(&"filter").chain(args).copied().collect();
    invoke(&args, input.as_bytes())
}

#[test]
fn a_text_is_filtered() {
    assert_eq!(filter(&[], "a <_Z1fi+0x1> b"), "a <f(int)+0x1> b");
    assert_eq!(filter(&["-p"], "a _Z1fi b\n"), "a f b\n");
    let backtrace = "at _ZN1a1b17h0123456789abcdefE+0x1 _Z1fi";
    assert_eq!(filter(&["--no-hash"], backtrace), "at a::b+0x1 f(int)");
    assert_eq!(filter(&["-_"], "__Z1fi _Z1fi"), "f(int) _Z1fi");
    assert_eq!(filter(&["-s", "rust"], "_Z1fi _RNvC1a1b"), "_Z1fi a::b");
}

/// What GNU c++filt 2.44 prints for the same command line.
#[test]
fn it_is_like_cxxfilt() {
    for (args, expected) in [
        (&["_Z1fv", "junk"][..], "f()\njunk\n"),
        (&["-p", "_ZNK3foo3barEi"], "foo::bar\n"),
        (&["-np", "_Z1fv"], "f\n"),
        (&["-_", "__Z1fv", "_Z1fv"], "f()\n_Z1fv\n"),
        (&["-s", "none", "_Z1fv"], "_Z1fv\n"),
        (&["--format=gnu-v3", "_Z1fv", "_D3fooZ"], "f()\n_D3fooZ\n"),
        (&["--form=dlang", "_D3foo3barFiZv"], "foo.bar(int)\n"),
        (&["-s", "gnat", "pkg__sub"], "pkg.sub\n"),
        (&["-r", "-i", "_Z1fv"], "f()\n"),
        (&["--no-recurse-limit", "-R", "_Z1fv"], "f()\n"),
        (&["._Z1fv"], ".f()\n"),
    ] {
        assert_eq!(filter(args, ""), expected, "{args:?}");
    }
}

#[test]
fn every_shell_has_completions() {
    use clap::ValueEnum;
    for shell in Shell::value_variants() {
        let script = invoke(&["--completions", &shell.to_string()], b"");
        for word in ["filter", "explain", "no-hash"] {
            assert!(script.contains(word), "{shell} has no {word}");
        }
    }
    // The schemes are offered too, though the help lists them in its own way.
    for shell in ["bash", "zsh", "fish"] {
        assert!(invoke(&["--completions", shell], b"").contains("rust-legacy"));
    }
}

#[test]
fn fish_accepts_the_short_names() {
    let script = invoke(&["--completions", "fish"], b"");
    let line = script.lines().find(|line| line.contains("string join"));
    let specs = line.expect("the options that `argparse` reads");
    assert!(specs.contains(" strip-underscore "));
    for spec in specs.split_whitespace() {
        if let Some((short, _)) = spec.split_once('/') {
            assert!(short.chars().all(char::is_alphanumeric), "{spec}");
        }
    }
}

#[test]
fn completions_are_asked_alone() {
    for args in [
        &["--completions", "bash", "_Z1fv"][..],
        &["--completions", "bash", "-p"],
        &["--completions", "bash", "filter"],
        &["filter", "--completions", "bash"],
        &["--completions", "tcsh"],
        &["--completions"],
    ] {
        assert!(try_parse(args).is_err(), "{args:?}");
    }
}
