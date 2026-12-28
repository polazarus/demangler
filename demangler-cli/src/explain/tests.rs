use super::*;
use demangler::Demangler;

const REFS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../refs/");

fn explain(symbol: &[u8], width: usize) -> String {
    let style = Style {
        color: false,
        width,
    };
    let mut out = Vec::new();
    run(&mut out, &Reader::test("auto"), style, symbol).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn a_short_name_is_a_staircase() {
    let expected = "  app::Cache::find(std::string const&, app::Cache*) const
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
";
    assert_eq!(explain(b"_ZNK3app5Cache4findERKSsPS0_", 80), expected);
}

#[test]
fn a_microsoft_name_is_a_staircase() {
    let expected =
        "  public: class app::Cache * __cdecl app::Cache::find(class app::Key const &) const
  C++ (MSVC), function

  ?find@Cache@app@@QEBAPEAV12@AEBVKey@2@@Z
  ?                                         C++ name
   find@                                    find
        Cache@                              Cache
              app@                          app
                  @                         end of the qualified name
                   QEBA                     public: __cdecl const
                       PEA                  returns: pointer to
                          V                 class
                           12@              app::Cache (seen at 6)
                              AEB           1st parameter: reference to const
                                 V          class
                                  Key@      Key
                                      2@    app (seen at 12)
                                        @   end of the parameters
                                         Z  end
";
    let found = explain(b"?find@Cache@app@@QEBAPEAV12@AEBVKey@2@@Z", 80);
    assert_eq!(found, expected);
}

#[test]
fn a_rust_name_is_a_staircase() {
    let expected = "  <mycrate[3c1c0]::Foo>::bar
  Rust (v0)

  _RNvMs_Cs1234_7mycrateNtB4_3Foo3bar
  _R                                   Rust name
    Nv                                 function or value in
      Ms_                              impl, written in
         Cs1234_7mycrate               crate mycrate
                        Nt             type or module in
                          B4_          mycrate (seen at 7)
                             3Foo      Foo
                                 3bar  bar
";
    assert_eq!(
        explain(b"_RNvMs_Cs1234_7mycrateNtB4_3Foo3bar", 80),
        expected
    );
}

#[test]
fn a_wide_name_is_a_table() {
    let expected = "  std::vector<int, std::allocator<int>>::push_back(int const&)
  C++ (Itanium), function

    0  _Z          C++ name
    2  N           qualified name
    3    St        std
    5    6vector   vector
   12  I           template arguments
   13    i         int
   14    Sa        std::allocator
   16    I         template arguments
   17      i       int
   18    E         end of the template arguments
   19  E           end of the template arguments
   20  9push_back  push_back
   30  E           end of the qualified name
   31  R           1st parameter: reference to
   32    K         const
   33      i       int
";
    assert_eq!(explain(b"_ZNSt6vectorIiSaIiEE9push_backERKi", 60), expected);
}

#[test]
fn a_failure_points_at_the_byte() {
    let expected = "  _ZN3foo3barEQ
              ^ invalid C++ symbol: invalid mangling at byte 12
";
    assert_eq!(explain(b"_ZN3foo3barEQ", 80), expected);
}

#[test]
fn a_name_that_is_not_mangled_says_so() {
    assert_eq!(explain(b"main", 80), "  main\n  not a mangled name\n");
}

#[test]
fn other_languages_have_a_tree() {
    let expected = "  Stdlib__List.map
  OCaml

  camlStdlib__List.map_569
  value
    unit: Stdlib__List
    name: map
";
    assert_eq!(explain(b"camlStdlib__List.map_569", 80), expected);
}

#[test]
fn what_the_linker_adds_is_apart() {
    let found = explain(b"__imp_?f@@YAXXZ", 80);
    assert!(
        found.contains("\n  __imp_           import from a DLL\n"),
        "{found}"
    );
    let found = explain(b"_Z1fv.llvm.12@@V1", 80);
    assert!(
        found.contains(" .llvm.12      added by ThinLTO\n"),
        "{found}"
    );
    assert!(found.contains("@@V1  symbol version"), "{found}");
}

#[test]
fn ordinals() {
    let numbers = [1, 2, 3, 4, 11, 12, 13, 21, 102, 111].map(ordinal);
    let expected = [
        "1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "102nd", "111th",
    ];
    assert_eq!(numbers, expected);
}

/// The pieces of every real name are all of its bytes, and most have a meaning.
#[test]
fn the_pieces_are_the_whole_name() {
    let demangler = Demangler::new();
    let (mut names, mut total, mut vague) = (0, 0, 0);
    for file in [
        "field/names.tsv",
        "cpp/msvc/real-torch-2.5.1-cpu-win64-fbgemm.txt",
        "cpp/msvc/exception-tables.tsv",
    ] {
        let Ok(text) = std::fs::read_to_string(format!("{REFS}{file}")) else {
            return;
        };
        for word in text.lines().flat_map(|line| line.split('\t')) {
            let Ok(result) = demangler.demangle(word) else {
                continue;
            };
            let Some(AstRef::Cpp(_) | AstRef::Rust(_)) = result.ast() else {
                continue;
            };
            let Some(pieces) = pieces(word.as_bytes(), &result) else {
                continue;
            };
            let mut at = 0;
            for piece in &pieces {
                assert_eq!(piece.start, at, "{word}");
                assert!(piece.end > at, "{word}");
                at = piece.end;
                vague += usize::from(piece.meaning.is_empty() || piece.meaning.contains("part of"));
            }
            assert_eq!(at, word.len(), "{word}");
            names += 1;
            total += pieces.len();
        }
    }
    assert!(names >= 3_700, "{names}");
    // One in a hundred.
    assert!(vague * 100 <= total, "{vague} of {total}");
}

/// No name makes the command stop, write bytes a terminal acts on, or take long.
#[test]
fn hostile_names_are_explained_in_bounds() {
    let mut names: Vec<Vec<u8>> = vec![
        b"_Z1f\x1b[31m\x07\n".to_vec(),
        b"_ZN4\x1b[2Jv".to_vec(),
        b"_ZN3f\xff\xfeEv".to_vec(),
        "_ZN6\u{e9}\u{e9}\u{e9}Ev".into(),
        b"?\x1b[2J@@YAXXZ".to_vec(),
        b"\x1b]0;x\x07".to_vec(),
        b"_RNvC3foo3\x1b[m".to_vec(),
        b"_Z999999999999999999999f".to_vec(),
        b"".to_vec(),
        b"@".to_vec(),
    ];
    for count in [10, 1_000, 20_000] {
        names.push([b"_Z1f".as_slice(), &b"P".repeat(count), b"i"].concat());
        names.push([b"_Z1f".as_slice(), &b"i".repeat(count)].concat());
        names.push([b"?f@@YAX".as_slice(), &b"PEA".repeat(count), b"H@Z"].concat());
        names.push([b"_RINvC1a1b".as_slice(), &b"R".repeat(count), b"hE"].concat());
        names.push([b"_ZN".as_slice(), &b"1a".repeat(count), b"Ev"].concat());
        names.push([b"$s4main1a".as_slice(), &b"Sg".repeat(count), b"D"].concat());
    }
    // Each parameter refers to the one before twice, so the tree doubles.
    let mut doubling = b"_Z1f1AIiiE".to_vec();
    for _ in 0..200 {
        doubling.extend_from_slice(b"1AIS_S_E");
    }
    names.push(doubling);
    names.push(b"_Z1fSt4pairIiiES_IS0_S0_ES_IS1_S1_ES_IS2_S2_ES_IS3_S3_ES_IS4_S4_E".to_vec());
    for name in &names {
        for width in [0, 80, usize::MAX] {
            let text = explain(name, width);
            let safe = text.chars().all(|ch| ch == '\n' || !ch.is_control());
            assert!(safe, "{:?}", String::from_utf8_lossy(name));
        }
    }
    // Every cut of a name with all kinds of parts.
    let whole =
        b"_ZNSt4pairIN3app5CacheIiJcdEEEZN1a1bEvEUliE_E3getILi5EEEDTclL_Z1cEfp_EERKS1_PFvS2_Ez";
    for end in 0..whole.len() {
        let _ = explain(&whole[..end], 80);
    }
}
