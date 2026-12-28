use super::*;
use std::io::Cursor;

fn invoke(args: &[&str], input: &str) -> String {
    let args = std::iter::once(&"dfilt").chain(args).map(OsString::from);
    let command: Command = options::parse(args).unwrap();
    let reader = Reader::new(&command.options).unwrap();
    let mut out = Vec::new();
    run(&command, &reader, &mut Cursor::new(input), &mut out, false).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn the_command_line_is_consistent() {
    use clap::CommandFactory;
    Command::command().debug_assert();
}

#[test]
fn a_text_is_filtered() {
    assert_eq!(invoke(&[], "a <_Z1fi+0x1> b"), "a <f(int)+0x1> b");
    assert_eq!(invoke(&["-p"], "a _Z1fi b\n"), "a f b\n");
    let backtrace = "at _ZN1a1b17h0123456789abcdefE+0x1 _Z1fi";
    assert_eq!(invoke(&["--no-hash"], backtrace), "at a::b+0x1 f(int)");
    assert_eq!(invoke(&["-_"], "__Z1fi _Z1fi"), "f(int) _Z1fi");
    assert_eq!(invoke(&["-s", "rust"], "_Z1fi _RNvC1a1b"), "_Z1fi a::b");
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
        assert_eq!(invoke(args, ""), expected, "{args:?}");
    }
}
