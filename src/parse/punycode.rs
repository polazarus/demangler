//! The digits of Punycode (RFC 3492), which Rust and Swift write their own way.

use alloc::vec::Vec;

const BASE: u64 = 36;
const SKEW: u64 = 38;
const MAX_THRESHOLD: u64 = 26;

/// Insert the code points that `digits` encode among the basic ones in `points`.
///
/// A digit is `None` when its byte is not one. `charge` is told how many code points
/// each insertion writes, those it moves included, and can stop the decoding: a name
/// has no limit of its own. The result is `false` for a malformed encoding, whose
/// `points` mean nothing.
pub fn decode_punycode<E>(
    points: &mut Vec<u32>,
    digits: impl IntoIterator<Item = Option<u32>>,
    mut charge: impl FnMut(usize) -> Result<(), E>,
) -> Result<bool, E> {
    let mut digits = digits.into_iter().peekable();
    let mut point = 0x80_u32;
    let mut at = 0_u64;
    let mut bias = 72;
    let mut damp = 700;
    while digits.peek().is_some() {
        let Some(delta) = read_delta(&mut digits, bias) else {
            return Ok(false);
        };
        let len = points.len() as u64 + 1;
        let Some(sum) = at.checked_add(delta) else {
            return Ok(false);
        };
        let next = u32::try_from(sum / len).ok();
        let Some(next) = next.and_then(|step| point.checked_add(step)) else {
            return Ok(false);
        };
        point = next;
        at = sum % len;
        bias = adapt(delta / damp, len);
        damp = 2;
        // Below `len`, which is one more than a length.
        let index = usize::try_from(at).unwrap_or(points.len());
        charge(points.len() - index + 1)?;
        points.insert(index, point);
        at += 1;
    }
    Ok(true)
}

/// One number of variable length.
fn read_delta(digits: &mut impl Iterator<Item = Option<u32>>, bias: u64) -> Option<u64> {
    let mut delta = 0_u64;
    let mut weight = 1_u64;
    let mut position = 0;
    loop {
        position += BASE;
        let threshold = position.saturating_sub(bias).clamp(1, MAX_THRESHOLD);
        let digit = u64::from(digits.next()??);
        delta = delta.checked_add(digit.checked_mul(weight)?)?;
        if digit < threshold {
            return Some(delta);
        }
        weight = weight.checked_mul(BASE - threshold)?;
    }
}

/// The bias for the next number, after a damped `delta` in a name of `len`.
const fn adapt(delta: u64, len: u64) -> u64 {
    let mut delta = delta + delta / len;
    let mut position = 0;
    while delta > (BASE - 1) * MAX_THRESHOLD / 2 {
        delta /= BASE - 1;
        position += BASE;
    }
    position + BASE * delta / (delta + SKEW)
}
