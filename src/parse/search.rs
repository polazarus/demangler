//! Byte-substring search shared by the byte-native backends.
//!
//! A symbol is a byte string, so a backend that needs a marker position asks
//! these helpers instead of growing its own `windows` loop. An empty needle
//! has no useful offset and is reported as absent; that also keeps a
//! zero-width `slice::windows` call, which panics, out of every caller.

/// True when `byte` is in `haystack`, which is likely not.
///
/// A loop that does not stop early is one that the compiler turns into vector
/// instructions, so a miss costs a fraction of a search.
#[expect(
    clippy::needless_bitwise_bool,
    reason = "a lazy operator would be a branch for each byte"
)]
pub fn has_byte(haystack: &[u8], byte: u8) -> bool {
    haystack.iter().fold(false, |found, b| found | (*b == byte))
}

/// Byte offset of the first occurrence of `needle` in `haystack`.
///
/// Returns `None` for an empty needle or one longer than `haystack`.
pub fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let (first, rest) = needle.split_first()?;
    // Only a byte equal to the needle's first one can start a match, so the
    // common miss is a plain byte scan rather than a comparison per window.
    let starts = haystack.len().checked_sub(rest.len())?;
    haystack
        .get(..starts)?
        .iter()
        .enumerate()
        .filter(|(_, byte)| *byte == first)
        .map(|(index, _)| index)
        .find(|index| {
            haystack
                .get(index + 1..)
                .is_some_and(|tail| tail.starts_with(rest))
        })
}

/// Byte offset of the last occurrence of `needle` in `haystack`.
///
/// Returns `None` for an empty needle or one longer than `haystack`.
pub fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .rposition(|window| window == needle)
}
