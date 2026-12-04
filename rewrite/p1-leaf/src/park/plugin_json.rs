//! Plugin storage is JSON text; the report keeps only how long each top-level value is when
//! serialized with Python's defaults (", " and ": " separators, every non-ASCII unit escaped).

use std::collections::HashMap;

const MAX_DEPTH: usize = 900;
const MAX_INT_DIGITS: usize = 4300;

struct Parser<'a> {
    source: &'a str,
    text: &'a [u8],
    pos: usize,
}

/// One string as UTF-16 units, so that keys compare as Python compares them.
type Units = Vec<u16>;

fn escaped_len(units: &[u16]) -> usize {
    2 + units
        .iter()
        .map(|&u| match u {
            0x22 | 0x5c | 0x08 | 0x0c | 0x0a | 0x0d | 0x09 => 2,
            0x20..=0x7e => 1,
            _ => 6,
        })
        .sum::<usize>()
}

fn float_repr_len(value: f64) -> usize {
    if value.is_nan() {
        return 3;
    }
    if value.is_infinite() {
        return if value < 0.0 { 9 } else { 8 };
    }
    let sign = usize::from(value.is_sign_negative());
    let sci = format!("{:e}", value.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits = mantissa.replace('.', "");
    let point = exp + 1;
    let n = digits.len() as i32;
    let body = if -4 < point && point <= 16 {
        if point <= 0 {
            2 + (-point) + n
        } else if point >= n {
            point + 2
        } else {
            n + 1
        }
    } else {
        let exp_digits = exp.unsigned_abs().to_string().len().max(2) as i32;
        n + i32::from(n > 1) + 2 + exp_digits
    };
    sign + body as usize
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.get(self.pos).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn eat(&mut self, literal: &str) -> bool {
        let hit = self.text[self.pos..].starts_with(literal.as_bytes());
        if hit {
            self.pos += literal.len();
        }
        hit
    }

    fn hex4(&mut self) -> Option<u16> {
        let digits = self.text.get(self.pos..self.pos + 4)?;
        let text = std::str::from_utf8(digits).ok()?;
        if !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        self.pos += 4;
        u16::from_str_radix(text, 16).ok()
    }

    fn string(&mut self) -> Option<Units> {
        self.pos += 1; // opening quote
        let mut units = Units::new();
        loop {
            let byte = self.peek()?;
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Some(units);
                }
                b'\\' => {
                    self.pos += 1;
                    let esc = self.peek()?;
                    self.pos += 1;
                    units.push(match esc {
                        b'"' => 0x22,
                        b'\\' => 0x5c,
                        b'/' => 0x2f,
                        b'b' => 8,
                        b'f' => 12,
                        b'n' => 10,
                        b'r' => 13,
                        b't' => 9,
                        b'u' => self.hex4()?,
                        _ => return None,
                    });
                }
                0..=0x1f => return None, // control characters are refused inside strings
                _ => {
                    let c = self.source.get(self.pos..)?.chars().next()?;
                    let mut buf = [0u16; 2];
                    units.extend_from_slice(c.encode_utf16(&mut buf));
                    self.pos += c.len_utf8();
                }
            }
        }
    }

    fn number(&mut self) -> Option<usize> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
            if self.eat("Infinity") {
                return Some(9);
            }
        }
        let int_start = self.pos;
        match self.peek()? {
            b'0' => self.pos += 1,
            b'1'..=b'9' => self.skip_digits(),
            _ => return None,
        }
        let int_end = self.pos;
        let mut is_float = false;
        if self.peek() == Some(b'.') && self.text.get(self.pos + 1).is_some_and(u8::is_ascii_digit) {
            self.pos += 1;
            self.skip_digits();
            is_float = true;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let mut at = self.pos + 1;
            if matches!(self.text.get(at), Some(b'+' | b'-')) {
                at += 1;
            }
            if self.text.get(at).is_some_and(u8::is_ascii_digit) {
                self.pos = at;
                self.skip_digits();
                is_float = true;
            }
        }
        if is_float {
            let value: f64 = std::str::from_utf8(&self.text[start..self.pos]).ok()?.parse().ok()?;
            return Some(float_repr_len(value));
        }
        let digits = int_end - int_start;
        if digits > MAX_INT_DIGITS {
            return None;
        }
        let negative = self.text[start] == b'-' && &self.text[int_start..int_end] != b"0";
        Some(digits + usize::from(negative))
    }

    fn skip_digits(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Option<usize> {
        if depth > MAX_DEPTH {
            return None;
        }
        match self.peek()? {
            b'"' => self.string().map(|s| escaped_len(&s)),
            b'{' => {
                let members = self.object(depth)?;
                Some(object_len(&members))
            }
            b'[' => self.array(depth),
            b'-' | b'0'..=b'9' => self.number(),
            _ if self.eat("null") || self.eat("true") => Some(4),
            _ if self.eat("false") => Some(5),
            _ if self.eat("NaN") => Some(3),
            _ if self.eat("Infinity") => Some(8),
            _ => None,
        }
    }

    fn array(&mut self, depth: usize) -> Option<usize> {
        self.pos += 1;
        self.skip_space();
        if self.peek()? == b']' {
            self.pos += 1;
            return Some(2);
        }
        let mut total = 2;
        let mut first = true;
        loop {
            self.skip_space();
            total += self.value(depth + 1)? + if first { 0 } else { 2 };
            first = false;
            self.skip_space();
            match self.peek()? {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    return Some(total);
                }
                _ => return None,
            }
        }
    }

    /// Members as key to serialized value length; a repeated key keeps its last value.
    fn object(&mut self, depth: usize) -> Option<Members> {
        self.pos += 1;
        self.skip_space();
        let mut members = Members::default();
        if self.peek()? == b'}' {
            self.pos += 1;
            return Some(members);
        }
        loop {
            self.skip_space();
            if self.peek()? != b'"' {
                return None;
            }
            let key = self.string()?;
            self.skip_space();
            if self.peek()? != b':' {
                return None;
            }
            self.pos += 1;
            self.skip_space();
            let len = self.value(depth + 1)?;
            members.insert(key, len);
            self.skip_space();
            match self.peek()? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Some(members);
                }
                _ => return None,
            }
        }
    }
}

fn object_len(members: &Members) -> usize {
    let pairs: usize = members.entries.iter().map(|(key, len)| escaped_len(key) + 2 + len).sum();
    2 + pairs + 2 * members.entries.len().saturating_sub(1)
}

/// Members of an object in order of first appearance, a repeated key keeping its last value.
#[derive(Default)]
struct Members {
    entries: Vec<(Units, usize)>,
    index: HashMap<Units, usize>,
}

impl Members {
    fn insert(&mut self, key: Units, len: usize) {
        match self.index.get(&key) {
            Some(&at) => self.entries[at].1 = len,
            None => {
                self.index.insert(key.clone(), self.entries.len());
                self.entries.push((key, len));
            }
        }
    }
}

/// Serialized length of each top-level member of a JSON object, or `None` when the text is not
/// JSON or not an object.
pub fn member_lengths(text: &str) -> Option<Vec<(String, usize)>> {
    let mut parser = Parser { source: text, text: text.as_bytes(), pos: 0 };
    parser.skip_space();
    if parser.peek()? != b'{' {
        return None;
    }
    let members = parser.object(0)?;
    parser.skip_space();
    if parser.pos != parser.text.len() {
        return None;
    }
    Some(members.entries.into_iter().map(|(key, len)| (String::from_utf16_lossy(&key), len)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lengths(text: &str) -> Vec<(String, usize)> {
        let mut v = member_lengths(text).unwrap();
        v.sort();
        v
    }

    #[test]
    fn matches_python_dumps() {
        // json.dumps results: '{"a": [1, 2.5e-07, "\\u00e9"]}' has length 31 for the member value part
        let got = lengths(r#"{"k": {"a": [1, 2.5e-7, "é"], "a": "x"}, "n": -0, "f": 1e16, "g": 123456789012345680.0}"#);
        assert_eq!(got, vec![("f".into(), 5), ("g".into(), 22), ("k".into(), 10), ("n".into(), 1)]);
    }

    #[test]
    fn rejects_non_objects_and_extra_data() {
        assert!(member_lengths("[1]").is_none());
        assert!(member_lengths("{} x").is_none());
        assert!(member_lengths("").is_none());
    }
}
