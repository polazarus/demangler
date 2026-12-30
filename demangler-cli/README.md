# demangler-cli

[![crates.io](https://img.shields.io/crates/v/demangler-cli)](https://crates.io/crates/demangler-cli)

The `demangler` command makes symbol names of C++, Rust, Swift, Go, D and more
readable. It is the command line of the [`demangler`](https://crates.io/crates/demangler)
library, in pure Rust.

```sh
cargo install demangler-cli
```

Programs ready to run on Linux, macOS and Windows are attached to the
[releases](https://github.com/polazarus/demangler/releases), and
`cargo binstall demangler-cli` installs them without compiling.

The releases have packages for Linux too, on x86-64 and ARM64. They have no repository, so
that a new version is another download:

```sh
sudo apt install ./demangler_*.deb                # Debian, Ubuntu
sudo dnf install ./demangler-*.rpm                # Fedora
sudo apk add --allow-untrusted ./demangler_*.apk  # Alpine
```

Neither programs nor packages are signed: compare them with `SHA256SUMS`. macOS and Windows
may warn about a program that a browser downloaded.

## Demangle names

```sh
$ demangler _ZN3Foo3barEv '?f@@YAXXZ'
Foo::bar()
void __cdecl f(void)
```

Without names, it reads them from standard input, one per line. A name that is not
mangled, or cannot be demangled, is printed as it is. This is
`demangler demangle`, the default subcommand: write it, or `--`, before a symbol named
`demangle`, `filter` or `explain`.

With `-0` (`--null`), names end with NUL instead of a newline, on standard input and in
the output, so that a name can have any byte. `explain -0` only reads them so.

## Demangle a text

`demangler filter` copies standard input and replaces the names in it, like `c++filt`:

```sh
$ nm app | demangler filter
0000000000001139 T Foo::bar()
$ objdump -d app | demangler filter | less
```

A symbol version stays (`foo()@plt`). Plain Go names are left alone: they are written as
in the source, like any `file.name`.

It takes the options of `c++filt`, with these differences:

- `--format` also takes a list, and the schemes below. `java` is for JNI names.
- `-t` is not supported. `-i`, `-r` and `-R` are accepted and change nothing.
- `auto` finds the names of every language, not only of C++, Rust and D.

Names of old C++ compilers, such as GCC 2, have no mark, so that `auto` would take ordinary
words such as `a__b` for them. In a text, they are only replaced with a scheme that you name.

## Options

Every subcommand has these. They can be before or after its name:

| Option | Meaning |
|---|---|
| `-s`, `--scheme`, `--format` | Demangle only these languages or schemes |
| `-p`, `--no-params` | Print functions without parameters, result and qualifiers |
| `--no-hash` | Omit the hash of Rust names: `a::b`, not `a[3c1c0]::b` |
| `-_`, `--strip-underscore` | Ignore one leading underscore |
| `-n`, `--no-strip-underscore` | Do not (the default) |
| `--color[=WHEN]` | Use colors: `auto`, `always` or `never` |

`--scheme` takes one or more of these, separated by commas and tried in that order:

| Scheme | Names |
|---|---|
| `auto` | Any, if clearly mangled (the default) |
| `none` | None |
| `c++` (`cpp`) | `itanium` (`gnu-v3`), `msvc`, `gnu-v2` (`gnu`), `arm`, `edg`, `hp` |
| `rust` | `rust-v0`, `rust-legacy` |
| `swift` | `swift-stable`, `swift-legacy` |
| `ada` (`gnat`), `d` (`dlang`), `delphi`, `fortran`, `go`, `java` (`jni`), `kotlin`, `objc`, `ocaml` | That language |

A scheme that you name is trusted: `demangler filter -s c++` reads `foo__Fi` as `foo(int)`, but also
`a__b`, as `a(bool)`.

## Explain a name

`demangler explain` shows what each piece of a name means:

```text
$ demangler explain _ZNK3app5Cache4findERKSsPS0_
  app::Cache::find(std::string const&, app::Cache*) const
  C++ (Itanium), function

  _ZNK3app5Cache4findERKSsPS0_
  _Z                            C++ name
    N                           qualified name
     K                          const member function
      3app                      app
          5Cache                Cache
                4find           find
                     E          end of the qualified name
                      R         1st parameter: reference to
                       K        const
                        Ss      std::string
                          P     2nd parameter: pointer to
                           S0_  app::Cache (seen at 4)
```

A name that is too wide for the terminal (`COLUMNS`, or 80) is shown as a table, with
the position of each piece. For languages other than C++ and Rust, the parts of the
name are shown without their positions. A name that cannot be demangled is shown with
the place where it goes wrong.

## Colors

In a terminal, each part of a name has a color. It is the same in the mangled name, the
demangled one and the explanation.

| Part | Color |
|---|---|
| Name of the function or variable | bold yellow |
| Namespace, class, module | cyan |
| Type | green |
| Qualifier, pointer, calling convention | magenta |
| Reference to an earlier part | blue, underlined |
| Prefix, end mark, length | dim |
| Added by the compiler or linker | red |

`--color=always` and `--color=never` override this, and `NO_COLOR` turns colors off.

## Completion

The Linux packages set up completion for bash (with `bash-completion`), zsh and fish.
Otherwise, `demangler --completions SHELL` prints the completion script for `bash`, `zsh`,
`fish`, `powershell` or `elvish`:

```sh
demangler --completions bash > ~/.local/share/bash-completion/completions/demangler
demangler --completions zsh > ~/.zfunc/_demangler  # a directory of your `fpath`
demangler --completions fish > ~/.config/fish/completions/demangler.fish
```

Do it again after an upgrade. Those of PowerShell and Elvish do not offer the values of
options, such as the schemes. The archives of the releases have the scripts in `complete/`.

## License

Licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
