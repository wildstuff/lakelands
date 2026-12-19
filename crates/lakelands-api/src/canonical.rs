//! Canonical JSON bytes, as RFC 8785 (the JSON Canonicalization Scheme)
//! defines them.
//!
//! Every hash Lakelands computes over JSON — an event's hash, the schema
//! hash, the preimage of a content-derived event id, the input digest of a
//! recorded seam output — is taken over these bytes, so that any
//! implementation in any language computes the same digest
//! (`docs/log-format.md` §1.2, `docs/decisions/020-events-are-hash-chained-over-canonical-bytes.md`).
//!
//! The rules: object members sorted by the UTF-16 code units of their
//! names; no whitespace; strings with only the escapes JSON requires
//! (`\"`, `\\`, the short forms `\b \t \n \f \r`, and `\u00xx` in lower
//! case for the other control characters); numbers in the ECMAScript
//! shortest round-trip form. Integers stored exactly by `serde_json` are
//! printed as their digits; through the store's doors Lakelands keeps
//! every integer it hashes within 2^53 − 1, where the two forms agree.

use serde_json::Value;
use sha2::{Digest as _, Sha256};

/// The canonical bytes of a JSON value.
pub fn to_vec(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write(value, &mut out);
    out
}

/// A decimal's canonical form, as a JSON number says it, the one rule the
/// borrow and a uniqueness's judge both read: no leading zero before the
/// point, no trailing zero after it, no point without a
/// fraction, and no sign on zero. `12450.00` and `12450` are both
/// `12450`.
pub fn decimal(text: &str) -> String {
    let (minus, unsigned) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (int, frac) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let int = match int.trim_start_matches('0') {
        "" => "0",
        int => int,
    };
    let frac = frac.trim_end_matches('0');
    let sign = if minus && (int != "0" || !frac.is_empty()) {
        "-"
    } else {
        ""
    };
    let point = if frac.is_empty() { "" } else { "." };
    format!("{sign}{int}{point}{frac}")
}

/// The canonical bytes of an object of `members`, each a name and its
/// value's canonical bytes, given in any order and each name once: an
/// object written from members a caller holds borrowed, without building
/// the map they would be in.
pub fn object_of(mut members: Vec<(&str, Vec<u8>)>) -> Vec<u8> {
    members.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
    let size = members.iter().map(|(n, v)| n.len() + v.len() + 4);
    let mut out = Vec::with_capacity(size.sum::<usize>() + 2);
    out.push(b'{');
    for (i, (name, bytes)) in members.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        string(name, &mut out);
        out.push(b':');
        out.extend_from_slice(bytes);
    }
    out.push(b'}');
    out
}

/// The canonical bytes of any serialisable value.
///
/// A non-finite float has no JSON form and `serde_json` turns it into
/// `null`; no contract type carries a float that can be non-finite (every
/// number the store hashes arrived as JSON, which cannot hold one), so
/// this never meets one in practice.
///
/// # Panics
///
/// If `value` does not serialise to JSON at all (a map with non-string
/// keys). No contract type does.
pub fn of<T: serde::Serialize>(value: &T) -> Vec<u8> {
    to_vec(&serde_json::to_value(value).expect("contract types serialise to JSON"))
}

/// The largest integer the canonical form keeps exact, 2^53 − 1: every
/// reader reads an integer within ±this bound as it was written, and
/// [`integer_too_large`] refuses one beyond it.
pub const MAX_EXACT_INTEGER: u64 = (1 << 53) - 1;

/// The first number anywhere in `value` that its canonical bytes write as
/// an integer beyond ±(2^53 − 1) (`docs/log-format.md` §1.2). A number is
/// judged as it is written, not as it arrived: a double of 2^53 or more is
/// integer-valued, and below 10^21 the canonical form writes it as its
/// plain digits, so `1e16` is the integer `10000000000000000`. From 10^21
/// on a number is written with an exponent, which every reader reads as
/// the same double.
pub fn integer_too_large(value: &Value) -> Option<&serde_json::Number> {
    const MAX: f64 = MAX_EXACT_INTEGER as f64;
    match value {
        Value::Number(n) => {
            let size = n.as_f64().map_or(0.0, f64::abs);
            (size > MAX && size < 1e21).then_some(n)
        }
        Value::Array(items) => items.iter().find_map(integer_too_large),
        Value::Object(m) => m.values().find_map(integer_too_large),
        _ => None,
    }
}

/// [`integer_too_large`], with where the number stands in `value`: the
/// path of its member (`config.limits[0]`), empty for `value` itself.
pub fn integer_too_large_at(value: &Value) -> Option<(String, &serde_json::Number)> {
    found_at(value, &|v| integer_too_large(v))
}

/// The first member of `value` that is no list and no object and that
/// `leaf` answers for, with its path (`config.limits[0]`), empty for
/// `value` itself.
pub fn found_at<'v, T>(
    value: &'v Value,
    leaf: &dyn Fn(&'v Value) -> Option<T>,
) -> Option<(String, T)> {
    fn at<'v, T>(v: &'v Value, leaf: &dyn Fn(&'v Value) -> Option<T>) -> Option<(String, T)> {
        match v {
            Value::Array(items) => items.iter().enumerate().find_map(|(i, item)| {
                let (rest, found) = at(item, leaf)?;
                Some((format!("[{i}]{rest}"), found))
            }),
            Value::Object(m) => m.iter().find_map(|(name, member)| {
                let (rest, found) = at(member, leaf)?;
                Some((format!(".{name}{rest}"), found))
            }),
            _ => leaf(v).map(|found| (String::new(), found)),
        }
    }
    let (path, found) = at(value, leaf)?;
    Some((path.trim_start_matches('.').to_owned(), found))
}

/// SHA-256 of a value's canonical bytes, as 64 lower-case hex digits.
pub fn sha256_hex(value: &Value) -> String {
    hex(&Sha256::digest(to_vec(value)))
}

/// An object's canonical bytes with the member `name` holding the SHA-256
/// (64 lower-case hex digits) of its canonical bytes without it, and that
/// digest: each member is written once, and `name` is placed where it
/// sorts among them, as an event's `hash` is.
pub fn sealed(members: &serde_json::Map<String, Value>, name: &str) -> (String, Vec<u8>) {
    let mut sorted: Vec<(&String, &Value)> = members.iter().filter(|(k, _)| *k != name).collect();
    if !in_order(members) {
        sorted.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
    }
    let (mut out, mut at) = (vec![b'{'], None);
    for (i, (key, member)) in sorted.iter().enumerate() {
        if at.is_none() && name.encode_utf16().lt(key.encode_utf16()) {
            at = Some(out.len());
        }
        if i > 0 {
            out.push(b',');
        }
        string(key, &mut out);
        out.push(b':');
        write(member, &mut out);
    }
    let end = out.len();
    out.push(b'}');
    let digest = hex(&Sha256::digest(&out));
    let mut member = Vec::new();
    string(name, &mut member);
    member.push(b':');
    string(&digest, &mut member);
    // Before the member it sorts ahead of, or last.
    let piece = match at {
        Some(1) => [member, vec![b',']].concat(),
        None if sorted.is_empty() => member,
        _ => [vec![b','], member].concat(),
    };
    let at = at.unwrap_or(end);
    out.splice(at..at, piece);
    (digest, out)
}

/// Lower-case hexadecimal.
pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[usize::from(b >> 4)] as char);
        s.push(HEX[usize::from(b & 0xf)] as char);
    }
    s
}

/// The lower-case hexadecimal digits.
const HEX: &[u8; 16] = b"0123456789abcdef";

fn write(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(true) => out.extend_from_slice(b"true"),
        Value::Bool(false) => out.extend_from_slice(b"false"),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if i < 0 {
                    out.push(b'-');
                }
                integer(i.unsigned_abs(), out);
            } else if let Some(u) = n.as_u64() {
                integer(u, out);
            } else {
                let f = n.as_f64().expect("a JSON number is an integer or a float");
                number_into(f, out);
            }
        }
        Value::String(s) => string(s, out),
        Value::Array(items) => {
            out.push(b'[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write(item, out);
            }
            out.push(b']');
        }
        Value::Object(members) if in_order(members) => object(members, out),
        Value::Object(members) => {
            let mut sorted: Vec<(&String, &Value)> = members.iter().collect();
            sorted.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
            object(sorted, out);
        }
    }
}

/// Writes an object of `members`, given in their canonical order.
fn object<'a>(members: impl IntoIterator<Item = (&'a String, &'a Value)>, out: &mut Vec<u8>) {
    out.push(b'{');
    for (i, (name, member)) in members.into_iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        string(name, out);
        out.push(b':');
        write(member, out);
    }
    out.push(b'}');
}

/// Whether `members` iterate in their canonical order already, so that
/// they need no sorting. A map iterates its names in the order of their
/// UTF-8 bytes, which is the order of their code points; that is the order
/// of their UTF-16 code units unless a name holds a character from U+E000
/// on, which a byte of 0xEE or more leads: a character past U+FFFF is a
/// surrogate pair in UTF-16, and sorts there before U+E000 to U+FFFF.
fn in_order(members: &serde_json::Map<String, Value>) -> bool {
    let mut last: Option<&String> = None;
    for name in members.keys() {
        if last.is_some_and(|l| l >= name) || name.bytes().any(|b| b >= 0xEE) {
            return false;
        }
        last = Some(name);
    }
    true
}

/// A string, its bytes copied as they are between the few that JSON
/// requires escaped: every byte of a character past U+007F is 0x80 or
/// more, so none of them is ever one of those.
fn string(s: &str, out: &mut Vec<u8>) {
    out.push(b'"');
    let bytes = s.as_bytes();
    let mut from = 0;
    for (at, &b) in bytes.iter().enumerate() {
        let escaped: &[u8] = match b {
            b'"' => b"\\\"",
            b'\\' => b"\\\\",
            0x08 => b"\\b",
            b'\t' => b"\\t",
            b'\n' => b"\\n",
            0x0c => b"\\f",
            b'\r' => b"\\r",
            b if b < 0x20 => {
                out.extend_from_slice(&bytes[from..at]);
                out.extend_from_slice(b"\\u00");
                out.extend_from_slice(&[HEX[usize::from(b >> 4)], HEX[usize::from(b & 0xf)]]);
                from = at + 1;
                continue;
            }
            _ => continue,
        };
        out.extend_from_slice(&bytes[from..at]);
        out.extend_from_slice(escaped);
        from = at + 1;
    }
    out.extend_from_slice(&bytes[from..]);
    out.push(b'"');
}

/// The digits of `u`, written into `out`.
fn integer(mut u: u64, out: &mut Vec<u8>) {
    let mut buf = [0u8; 20];
    let mut at = buf.len();
    loop {
        at -= 1;
        buf[at] = b'0' + (u % 10) as u8;
        u /= 10;
        if u == 0 {
            break;
        }
    }
    out.extend_from_slice(&buf[at..]);
}

/// [`number`], written into `out` with no allocation: the digits `ryu`
/// prints are read off its stack buffer and placed by the same rules.
fn number_into(f: f64, out: &mut Vec<u8>) {
    assert!(f.is_finite(), "canonical JSON has no NaN or infinity");
    if f == 0.0 {
        out.push(b'0'); // -0 prints as 0
        return;
    }
    if f < 0.0 {
        out.push(b'-');
    }
    let mut buf = ryu::Buffer::new();
    let printed = buf.format_finite(f.abs()).as_bytes();
    let (mantissa, exp) = match printed.iter().position(|&b| b == b'e') {
        Some(e) => {
            let text = std::str::from_utf8(&printed[e + 1..]).expect("ryu prints ASCII");
            (
                &printed[..e],
                text.parse::<i32>().expect("ryu prints an integer exponent"),
            )
        }
        None => (printed, 0),
    };
    // At most 17 significant digits, plus leading zeros of a `0.000ddd`.
    let mut digits = [0u8; 24];
    let mut k = 0;
    let mut int_len = mantissa.len();
    for (i, &b) in mantissa.iter().enumerate() {
        if b == b'.' {
            int_len = i;
        } else {
            digits[k] = b;
            k += 1;
        }
    }
    let leading = digits[..k].iter().take_while(|&&b| b == b'0').count();
    let mut n = int_len as i32 + exp - leading as i32;
    digits.copy_within(leading..k, 0);
    k -= leading;
    while digits[k - 1] == b'0' {
        k -= 1;
    }
    let digits = &digits[..k];
    let zeros =
        |out: &mut Vec<u8>, count: i32| out.extend(std::iter::repeat_n(b'0', count as usize));
    let k = k as i32;
    if k <= n && n <= 21 {
        out.extend_from_slice(digits);
        zeros(out, n - k);
    } else if 0 < n && n <= 21 {
        out.extend_from_slice(&digits[..n as usize]);
        out.push(b'.');
        out.extend_from_slice(&digits[n as usize..]);
    } else if -6 < n && n <= 0 {
        out.extend_from_slice(b"0.");
        zeros(out, -n);
        out.extend_from_slice(digits);
    } else {
        n -= 1;
        out.push(digits[0]);
        if k > 1 {
            out.push(b'.');
            out.extend_from_slice(&digits[1..]);
        }
        out.push(b'e');
        if n >= 0 {
            out.push(b'+');
        } else {
            out.push(b'-');
        }
        integer(u64::from(n.unsigned_abs()), out);
    }
}

/// A finite double in the ECMAScript `Number.prototype.toString` form, which
/// RFC 8785 adopts: the shortest digits that round-trip, placed by the
/// ECMAScript rules for plain and exponent notation.
pub fn number(f: f64) -> String {
    assert!(f.is_finite(), "canonical JSON has no NaN or infinity");
    if f == 0.0 {
        return "0".into(); // -0 prints as 0
    }
    let sign = if f < 0.0 { "-" } else { "" };
    let (digits, n) = shortest(f.abs());
    let k = digits.len() as i32;
    let body = if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let e = n - 1;
        let exp = if e >= 0 {
            format!("+{e}")
        } else {
            e.to_string()
        };
        if k == 1 {
            format!("{digits}e{exp}")
        } else {
            format!("{}.{}e{exp}", &digits[..1], &digits[1..])
        }
    };
    format!("{sign}{body}")
}

/// The shortest round-trip decimal digits of a positive finite double and
/// its decimal exponent `n`, such that the value is `0.digits × 10^n`.
fn shortest(f: f64) -> (String, i32) {
    let mut buf = ryu::Buffer::new();
    let printed = buf.format_finite(f);
    let (mantissa, exp) = match printed.split_once('e') {
        Some((m, e)) => (m, e.parse::<i32>().expect("ryu prints an integer exponent")),
        None => (printed, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut digits: String = format!("{int}{frac}");
    let mut n = int.len() as i32 + exp;
    let leading = digits.len() - digits.trim_start_matches('0').len();
    digits.drain(..leading);
    n -= leading as i32;
    let trimmed = digits.trim_end_matches('0').len();
    digits.truncate(trimmed);
    (digits, n)
}

#[cfg(test)]
mod tests;
