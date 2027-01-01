use core::fmt::Write as _;
use std::string::String;

use super::cursor::{Cursor, Limits, State};
use super::error::{Fail, FailKind, FailMode};
use super::escape::{Escape, write_escaped};
use super::output_tests::LimitedWriter;
use super::search::{find, has_byte, rfind};
use super::span::Span;

fn make_state(work: u32) -> State {
    State::new(Limits {
        input: 1024,
        depth: 8,
        work,
    })
}

#[test]
fn tag_matches_a_whole_literal_and_consumes_it() {
    let mut state = make_state(100);
    let mut cursor = Cursor::new(b"abc", 0, &mut state).unwrap();
    assert_eq!(cursor.tag(b"ab").unwrap(), Span::new(0, 2));
    assert_eq!(cursor.pos(), 2);
    assert!(cursor.tag(b"a").is_err());
    assert_eq!(cursor.pos(), 2, "a failed tag leaves the cursor alone");
}

#[test]
fn decimal_rejects_empty_input_and_overflow() {
    let mut state = make_state(100);
    let mut cursor = Cursor::new(b"12x", 0, &mut state).unwrap();
    assert_eq!(cursor.decimal().unwrap(), 12);
    assert_eq!(cursor.pos(), 2);

    let mut state = make_state(100);
    let mut cursor = Cursor::new(b"x", 0, &mut state).unwrap();
    let fail = cursor.decimal().unwrap_err();
    assert_eq!(fail.mode, FailMode::Backtrack);

    let mut state = make_state(100);
    let mut cursor = Cursor::new(b"99999999999999999999999999", 0, &mut state).unwrap();
    let fail = cursor.decimal().unwrap_err();
    assert_eq!(fail.mode, FailMode::Cut);
    assert_eq!(fail.kind, FailKind::Invalid);
}

#[test]
fn cursor_reads_bytes_without_consuming_them() {
    let mut state = make_state(100);
    let mut cursor = Cursor::new(b"abcd", 0, &mut state).unwrap();
    assert_eq!(cursor.remaining(), b"abcd");
    assert_eq!(cursor.peek(), Some(b'a'));
    assert_eq!(cursor.peek_at(1), Some(b'b'));
    assert_eq!(cursor.peek_at(4), None);
    assert!(cursor.starts_with(b"ab"));
    assert!(!cursor.starts_with(b"b"));

    assert_eq!(cursor.advance(2).unwrap(), b"ab");
    assert_eq!(cursor.remaining(), b"cd");
    assert_eq!(cursor.bytes_between(1, 3).unwrap(), b"bc");
    assert_eq!(cursor.bytes_between(2, 5), None);

    // A checkpoint restores position and depth; consumed work is not
    // refunded.
    let checkpoint = cursor.checkpoint();
    cursor.enter().unwrap();
    cursor.leave();
    cursor.reset(checkpoint);
    assert_eq!(cursor.pos(), 2);
}

#[test]
fn spans_and_offsets_include_the_cursor_base() {
    let mut state = make_state(100);
    let mut cursor = Cursor::new(b"ab", 7, &mut state).unwrap();
    assert_eq!(cursor.offset(), 7);
    assert_eq!(cursor.tag(b"a").unwrap(), Span::new(7, 8));
    assert_eq!(cursor.offset(), 8);
}

#[test]
fn input_and_depth_budgets_are_enforced() {
    let mut state = make_state(100);
    let fail = Cursor::new(&[0_u8; 1025], 0, &mut state).unwrap_err();
    assert_eq!(fail.mode, FailMode::Cut);
    assert_eq!(fail.kind, FailKind::InputBudget);

    let mut state = make_state(100);
    let mut cursor = Cursor::new(b"", 0, &mut state).unwrap();
    for _ in 0..8 {
        cursor.enter().unwrap();
    }
    let fail = cursor.enter().unwrap_err();
    assert_eq!(fail.mode, FailMode::Cut);
    assert_eq!(fail.kind, FailKind::Depth);
}

#[test]
fn work_budget_is_enforced() {
    let mut state = make_state(1);
    let mut cursor = Cursor::new(b"abc", 0, &mut state).unwrap();
    let fail = cursor.advance(3).unwrap_err();
    assert_eq!(fail.kind, FailKind::Work);
    assert_eq!(fail.offset, 0);
}

#[test]
fn every_cursor_failure_carries_its_kind() {
    // The cursor builds each failure from the constructor that names the bound
    // it tripped, so a backend maps a kind instead of matching a label.
    let mut state = make_state(100);
    let mut cursor = Cursor::new(b"ab", 0, &mut state).unwrap();
    let fail = cursor.advance(3).unwrap_err();
    assert_eq!(fail.kind, FailKind::EndOfInput);
    assert_eq!(fail.mode, FailMode::Backtrack);

    // A committed grammar failure is `Invalid`; only the budget
    // constructors introduce another kind.
    let fail = cursor.tag(b"z").unwrap_err();
    assert_eq!(fail.kind, FailKind::Invalid);
    assert_eq!(cursor.decimal().unwrap_err().kind, FailKind::Invalid);
    assert_eq!(Fail::backtrack(0).kind, FailKind::Invalid);
    assert_eq!(Fail::cut(0).kind, FailKind::Invalid);
}

#[test]
fn find_and_rfind_report_the_first_and_last_occurrence() {
    assert_eq!(find(b"a.b.c", b"."), Some(1));
    assert_eq!(rfind(b"a.b.c", b"."), Some(3));
    assert_eq!(find(b"abcabc", b"abc"), Some(0));
    assert_eq!(rfind(b"abcabc", b"abc"), Some(3));
    assert_eq!(find(b"abc", b"bc"), Some(1));
    // A repeated first byte restarts the match at the next candidate.
    assert_eq!(find(b"aaab", b"aab"), Some(1));
    assert_eq!(find(b"xa", b"ab"), None);
    assert_eq!(rfind(b"abc", b"bc"), Some(1));
    assert_eq!(find(b"abc", b"abcd"), None);
    assert_eq!(rfind(b"abc", b"abcd"), None);
    assert_eq!(find(b"", b"a"), None);

    // An empty needle has no offset: rejecting it also keeps a zero-width
    // `windows` call out of the callers.
    assert_eq!(find(b"abc", b""), None);
    assert_eq!(rfind(b"abc", b""), None);
    assert_eq!(find(b"", b""), None);
}

#[test]
fn limited_writer_enforces_the_cap_exactly() {
    let mut out = String::new();
    {
        let mut writer = LimitedWriter::new(&mut out, 4);
        writer.write_str("abc").unwrap();
        // A write that lands exactly on the cap is accepted.
        writer.write_str("d").unwrap();
        // One byte past the cap is rejected and not forwarded.
        assert!(writer.write_str("e").is_err());
    }
    assert_eq!(out, "abcd");

    // An over-cap write is rejected whole: no partial text reaches the sink.
    let mut out = String::new();
    {
        let mut writer = LimitedWriter::new(&mut out, 3);
        assert!(writer.write_str("abcd").is_err());
    }
    assert_eq!(out, "");
}

#[test]
fn limited_writer_guards_the_byte_count_overflow() {
    let mut out = String::new();
    {
        let mut writer = LimitedWriter::with_written(&mut out, usize::MAX, usize::MAX);
        assert!(writer.write_str("a").is_err());
    }
    assert_eq!(out, "");
}

#[test]
fn escape_policies_render_bytes_reversibly() {
    let mut identifier = String::new();
    write_escaped(&mut identifier, b"a\\b\xffc", Escape::Identifier).unwrap();
    assert_eq!(identifier, "a\\\\b\\xffc");

    // Payload spelling keeps a literal backslash and only escapes invalid
    // bytes.
    let mut verbatim = String::new();
    write_escaped(&mut verbatim, b"a\\b\xffc", Escape::Verbatim).unwrap();
    assert_eq!(verbatim, "a\\b\\xffc");

    // Valid multi-byte UTF-8 is passed through untouched by both policies.
    let mut utf8 = String::new();
    write_escaped(&mut utf8, "é".as_bytes(), Escape::Identifier).unwrap();
    assert_eq!(utf8, "é");
}

#[cfg(any(
    feature = "_cpp",
    feature = "swift",
    feature = "go",
    feature = "objc",
    feature = "kotlin-native"
))]
#[test]
fn text_borrows_only_when_the_policy_rewrites_nothing() {
    use std::borrow::Cow;

    use super::text::{owned, text};

    // An identifier borrows the input when it holds no backslash and no
    // control character; those are rebuilt as owned, reversible text.
    assert!(matches!(
        text(b"Foo", Escape::Identifier),
        Cow::Borrowed("Foo")
    ));
    assert_eq!(text(b"a\\b", Escape::Identifier), "a\\\\b");
    assert_eq!(text(b"a\tb", Escape::Identifier), "a\\x09b");

    // A payload keeps every valid byte, so its spelling is owned only when the
    // bytes are not valid UTF-8.
    assert!(matches!(
        text(b"a\\b", Escape::Verbatim),
        Cow::Borrowed("a\\b")
    ));
    assert_eq!(text(b"a\xffb", Escape::Verbatim), "a\\xffb");
    assert_eq!(text(b"a\xffb", Escape::Identifier), "a\\xffb");

    // Reconstructed text is always owned.
    assert_eq!(owned(b"Foo", Escape::Identifier), "Foo");
    assert_eq!(owned(b"a\\b", Escape::Identifier), "a\\\\b");
    assert_eq!(owned(b"a\\b", Escape::Verbatim), "a\\b");
}

#[test]
fn clone_suffixes_are_split_from_the_end() {
    use super::clone::{split_clone_suffix, write_clone_suffix};

    for (name, suffix) in [
        ("main", ".cold"),
        ("main", ".cold.1"),
        ("main", ".warm"),
        ("main", ".part.0"),
        ("main", ".constprop.0.isra.12.cold"),
        ("main", ".lto_priv.3"),
        ("main", ".localalias"),
        ("a.b", ".cold"),
        // These are not suffixes, or are malformed.
        ("main", ""),
        ("main.colder", ""),
        ("main.part", ""),
        ("main.part.", ""),
        ("main.part0", ""),
        ("main.part.x", ""),
        ("main.0", ""),
        ("main.eh", ""),
        ("maincold", ""),
        // A name is never empty.
        (".cold", ""),
        (".part.0", ""),
        (".cold", ".cold"),
        ("", ""),
        ("0", ""),
    ] {
        let symbol = std::format!("{name}{suffix}");
        assert_eq!(
            split_clone_suffix(symbol.as_bytes()),
            (name.as_bytes(), suffix),
            "{symbol}"
        );
    }

    let mut out = String::new();
    write_clone_suffix(&mut out, "").unwrap();
    write_clone_suffix(&mut out, ".cold").unwrap();
    assert_eq!(out, " (.cold)");
}

#[test]
fn bytes_are_found_at_every_offset() {
    for len in 0..70 {
        let mut text = std::vec![b'a'; len];
        assert!(!has_byte(&text, b'@'));
        for at in (0..len).rev() {
            text[at] = b'@';
            assert!(has_byte(&text, b'@'));
            assert_eq!(find(&text, b"@"), Some(at));
        }
    }
    assert_eq!(find(b"..ll.llvm.1", b".llvm."), Some(4));
    assert_eq!(find(b".llvm", b".llvm."), None);
}

#[cfg(any(feature = "rust", feature = "swift"))]
#[test]
fn punycode_is_bounded_by_its_charges() {
    use super::decode_punycode;
    use std::vec::Vec;

    let digit = |byte: u8| match byte {
        b'a'..=b'z' => Some(u32::from(byte - b'a')),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 26),
        _ => None,
    };
    let decode = |basic: &str, encoded: &str, limit: usize| {
        let mut points: Vec<u32> = basic.chars().map(u32::from).collect();
        let mut left = limit;
        let done = decode_punycode(&mut points, encoded.bytes().map(digit), |units| {
            left = left.checked_sub(units).ok_or("work")?;
            Ok(())
        });
        done.map(|valid| {
            valid.then(|| {
                let chars = points.into_iter().filter_map(char::from_u32);
                chars.collect::<String>()
            })
        })
    };
    // Written by Python's encoder.
    for (basic, encoded, text) in [
        ("bcher", "kva", "b\u{fc}cher"),
        (
            "",
            "ihqwcrb4cv8a8dqg056pqjye",
            "\u{4ed6}\u{4eec}\u{4e3a}\u{4ec0}\u{4e48}\u{4e0d}\u{8bf4}\u{4e2d}\u{6587}",
        ),
        (
            "Proprostnemluvesky",
            "uyb24dma41a",
            "Pro\u{10d}prost\u{11b}nemluv\u{ed}\u{10d}esky",
        ),
        ("", "tda", "\u{fc}"),
        (
            "abbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "b0c4a",
            "a\u{e9}bbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\u{e9}",
        ),
        ("a", "iv3sba", "\u{1f600}a\u{1f600}"),
        ("", "bckg9lpd", "\u{30d5}\u{30a1}\u{30a4}\u{30eb}"),
    ] {
        assert_eq!(decode(basic, encoded, 1000), Ok(Some(text.into())));
    }
    assert_eq!(decode("abc", "", 0), Ok(Some("abc".into())));
    // `\u{fc}` goes before four letters.
    assert_eq!(decode("bcher", "kva", 4), Err("work"));
    assert_eq!(decode("bcher", "kva", 5), Ok(Some("b\u{fc}cher".into())));
    for malformed in [
        "k",
        "kv!",
        "-",
        "9",
        "99999999999999999999999999",
        "zzzzzzzzzzzzzzzzzzzz",
    ] {
        assert_eq!(decode("bcher", malformed, 1000), Ok(None), "{malformed}");
    }
}
