//! Writing TOML (`dumps`) and editing a document in place (`patch`), for the playlists and profiles.

use crate::pytext::{float_repr, py_eq, splitlines};
use crate::Error;
use indexmap::IndexMap;
use serde_json::{Map, Value};

/// The longest inline table written on one line in an array.
const INLINE_WIDTH: usize = 100;
/// Lists of tables under these keys are always written as `[[...]]`.
const ALWAYS_TABLES: [&str; 1] = ["park"];

fn bare_key(k: &str) -> bool {
    // Python's `$` also matches before one trailing newline.
    let k = k.strip_suffix('\n').unwrap_or(k);
    !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn key(k: &str) -> String {
    if bare_key(k) {
        k.to_string()
    } else {
        string(k)
    }
}

fn string(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn value(v: &Value) -> Result<String, Error> {
    Ok(match v {
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Value::Number(n) => {
            if let Some(f) = n.as_f64().filter(|_| n.is_f64()) {
                let text = float_repr(f);
                if text.contains(['.', 'e', 'E']) {
                    text
                } else {
                    text + ".0"
                }
            } else {
                n.to_string()
            }
        }
        Value::String(s) => string(s),
        Value::Object(m) if m.is_empty() => "{}".to_string(),
        Value::Object(m) => {
            let items: Result<Vec<String>, Error> =
                m.iter().map(|(k, x)| Ok(format!("{} = {}", key(k), value(x)?))).collect();
            format!("{{{}}}", items?.join(", "))
        }
        Value::Array(a) => {
            let items: Result<Vec<String>, Error> = a.iter().map(value).collect();
            format!("[{}]", items?.join(", "))
        }
        Value::Null => return Err(Error::Data("can't write None as TOML".into())),
    })
}

fn flat(d: &Map<String, Value>) -> bool {
    d.values().all(|x| match x {
        Value::Object(_) => false,
        Value::Array(a) => !a.iter().any(Value::is_object),
        _ => true,
    })
}

fn table_list(v: &Value) -> bool {
    matches!(v, Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_object))
}

fn inline_list(items: &[Value], k: Option<&str>) -> Result<bool, Error> {
    if k.is_some_and(|k| ALWAYS_TABLES.contains(&k)) {
        return Ok(false);
    }
    for x in items {
        let Value::Object(m) = x else { return Ok(false) };
        if !flat(m) || value(x)?.chars().count() > INLINE_WIDTH {
            return Ok(false);
        }
    }
    Ok(true)
}

fn written_inline(k: &str, v: &Value) -> Result<bool, Error> {
    match v {
        Value::Array(items) if table_list(v) => inline_list(items, Some(k)),
        _ => Ok(true),
    }
}

fn table(lines: &mut Vec<String>, path: &[String], data: &Map<String, Value>) -> Result<(), Error> {
    let mut plain = Vec::new();
    let mut tables = Vec::new();
    for (k, v) in data {
        if !v.is_object() && written_inline(k, v)? {
            plain.push((k, v));
        } else {
            tables.push((k, v));
        }
    }
    for (k, v) in plain {
        match v {
            Value::Array(items) if table_list(v) => {
                lines.push(format!("{} = [", key(k)));
                for x in items {
                    lines.push(format!("    {},", value(x)?));
                }
                lines.push("]".into());
            }
            _ => lines.push(format!("{} = {}", key(k), value(v)?)),
        }
    }
    for (k, v) in tables {
        let mut sub = path.to_vec();
        sub.push(key(k));
        match v {
            Value::Object(m) => {
                // A table holding only tables needs no header of its own.
                if m.values().any(|x| !x.is_object()) || m.is_empty() {
                    lines.push(String::new());
                    lines.push(format!("[{}]", sub.join(".")));
                }
                table(lines, &sub, m)?;
            }
            Value::Array(items) => {
                for item in items {
                    lines.push(String::new());
                    lines.push(format!("[[{}]]", sub.join(".")));
                    let Value::Object(m) = item else { return Err(Error::Data("not a table".into())) };
                    table(lines, &sub, m)?;
                }
            }
            _ => return Err(Error::Data("not a table".into())),
        }
    }
    Ok(())
}

fn root_table(data: &Value) -> Result<&Map<String, Value>, Error> {
    data.as_object().ok_or_else(|| Error::Data("a TOML document is a table".into()))
}

/// The text of a document that reads back as `data`; `header` becomes comment lines at the top.
pub fn dumps(data: &Value, header: &str) -> Result<String, Error> {
    let mut lines: Vec<String> =
        splitlines(header).into_iter().map(|l| if l.is_empty() { "#".to_string() } else { format!("# {l}") }).collect();
    if !lines.is_empty() {
        lines.push(String::new());
    }
    table(&mut lines, &[], root_table(data)?)?;
    let kept: Vec<&String> = lines
        .iter()
        .enumerate()
        .filter(|(i, l)| !l.is_empty() || (*i > 0 && !lines[i - 1].is_empty()))
        .map(|(_, l)| l)
        .collect();
    let start = kept.iter().position(|l| !l.is_empty()).unwrap_or(kept.len());
    let body: Vec<&str> = kept[start..].iter().map(|l| l.as_str()).collect();
    Ok(body.join("\n") + "\n")
}

/// A parsed TOML document as plain data; `strict` rejects dates, which this writer cannot write.
pub fn parse(text: &str, strict: bool) -> Result<Value, Error> {
    fn convert(v: toml::Value, strict: bool) -> Result<Value, Error> {
        Ok(match v {
            toml::Value::String(s) => Value::String(s),
            toml::Value::Integer(i) => Value::from(i),
            toml::Value::Float(f) => serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number),
            toml::Value::Boolean(b) => Value::Bool(b),
            toml::Value::Datetime(d) => {
                if strict {
                    return Err(Error::Data("can't write a date as TOML".into()));
                }
                let mut m = Map::new();
                m.insert("$datetime".into(), Value::String(d.to_string()));
                Value::Object(m)
            }
            toml::Value::Array(a) => {
                Value::Array(a.into_iter().map(|x| convert(x, strict)).collect::<Result<_, _>>()?)
            }
            toml::Value::Table(t) => {
                let mut m = Map::new();
                for (k, x) in t {
                    m.insert(k, convert(x, strict)?);
                }
                Value::Object(m)
            }
        })
    }
    let parsed: toml::Table = toml::from_str(text).map_err(|e| Error::Input(e.to_string()))?;
    convert(toml::Value::Table(parsed), strict)
}

/// Whether `dumps(data)` reads back as `data`.
pub fn round_trips(data: &Value) -> Result<bool, Error> {
    let again = parse(&dumps(data, "")?, false)?;
    Ok(py_eq(&again, data))
}

// --- editing in place ---

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Seg {
    Key(String),
    Index(usize),
}

type Path = Vec<Seg>;
type Parsed<T> = Result<T, ()>;

struct TableInfo {
    header: Option<(usize, usize)>,
    last: Option<usize>,
}

/// Where each key's value and each table header sits in a document (byte offsets).
struct Doc<'a> {
    text: &'a [u8],
    /// key path -> (line start, value start, value end, line end after its newline)
    keys: IndexMap<Path, (usize, usize, usize, usize)>,
    tables: IndexMap<Path, TableInfo>,
    /// each array of tables -> its entries so far
    arrays: IndexMap<Path, usize>,
    first_header: Option<usize>,
}

impl<'a> Doc<'a> {
    fn new(text: &'a str) -> Parsed<Self> {
        let mut doc = Doc {
            text: text.as_bytes(),
            keys: IndexMap::new(),
            tables: IndexMap::new(),
            arrays: IndexMap::new(),
            first_header: None,
        };
        doc.tables.insert(Vec::new(), TableInfo { header: None, last: None });
        doc.parse()?;
        Ok(doc)
    }

    fn at(&self, i: usize) -> Parsed<u8> {
        self.text.get(i).copied().ok_or(())
    }

    fn eol(&self, i: usize) -> usize {
        let from = i.min(self.text.len());
        self.text[from..].iter().position(|&b| b == b'\n').map_or(self.text.len(), |p| from + p)
    }

    fn after_line(&self, i: usize) -> usize {
        (self.eol(i) + 1).min(self.text.len())
    }

    fn skip_string(&self, i: usize) -> Parsed<usize> {
        let t = self.text;
        for q in [&b"\"\"\""[..], &b"'''"[..]] {
            if t[i..].starts_with(q) {
                let mut j = i + 3;
                while !t[j.min(t.len())..].starts_with(q) {
                    if j >= t.len() {
                        return Err(());
                    }
                    j += if q[0] == b'"' && t[j] == b'\\' { 2 } else { 1 };
                }
                j += 3;
                while j < t.len() && t[j] == q[0] {
                    j += 1;
                }
                return Ok(j);
            }
        }
        let q = t[i];
        let mut j = i + 1;
        while self.at(j)? != q {
            if t[j] == b'\n' {
                return Err(());
            }
            j += if q == b'"' && t[j] == b'\\' { 2 } else { 1 };
        }
        Ok(j + 1)
    }

    /// A dotted key starting at `i`, up to the `stop` byte: (parts, index of the stop).
    fn key_path(&self, mut i: usize, stop: u8) -> Parsed<(Vec<String>, usize)> {
        let mut parts = Vec::new();
        loop {
            while matches!(self.at(i)?, b' ' | b'\t') {
                i += 1;
            }
            let j;
            if matches!(self.at(i)?, b'"' | b'\'') {
                j = self.skip_string(i)?;
                let quoted = std::str::from_utf8(&self.text[i..j]).map_err(|_| ())?;
                let doc: toml::Table = toml::from_str(&format!("k = {quoted}")).map_err(|_| ())?;
                match doc.get("k") {
                    Some(toml::Value::String(s)) => parts.push(s.clone()),
                    _ => return Err(()),
                }
            } else {
                let mut e = i;
                while e < self.text.len() && (self.text[e].is_ascii_alphanumeric() || matches!(self.text[e], b'_' | b'-')) {
                    e += 1;
                }
                if e == i {
                    return Err(());
                }
                j = e;
                parts.push(String::from_utf8_lossy(&self.text[i..j]).into_owned());
            }
            i = j;
            while matches!(self.at(i)?, b' ' | b'\t') {
                i += 1;
            }
            if self.at(i)? == b'.' {
                i += 1;
                continue;
            }
            if self.at(i)? == stop {
                return Ok((parts, i));
            }
            return Err(());
        }
    }

    fn value_end(&self, mut i: usize) -> Parsed<usize> {
        let t = self.text;
        let mut depth = 0i64;
        while i < t.len() {
            match t[i] {
                b'"' | b'\'' => i = self.skip_string(i)?,
                b'[' | b'{' => {
                    depth += 1;
                    i += 1;
                }
                b']' | b'}' => {
                    depth -= 1;
                    i += 1;
                }
                b'#' => {
                    if depth == 0 {
                        break;
                    }
                    i = self.eol(i);
                }
                b'\n' if depth == 0 => break,
                _ => i += 1,
            }
        }
        while i > 0 && matches!(t[i - 1], b' ' | b'\t' | b'\r') {
            i -= 1;
        }
        Ok(i)
    }

    fn parse(&mut self) -> Parsed<()> {
        let n = self.text.len();
        let mut i = 0;
        let mut table: Path = Vec::new();
        while i < n {
            let line = i;
            while i < n && matches!(self.text[i], b' ' | b'\t' | b'\r') {
                i += 1;
            }
            if i >= n {
                break;
            }
            if matches!(self.text[i], b'#' | b'\n') {
                i = self.after_line(i);
                continue;
            }
            if self.text[i] == b'[' {
                let array = self.text[i..].starts_with(b"[[");
                let (parts, j) = self.key_path(i + if array { 2 } else { 1 }, b']')?;
                let end = self.after_line(j);
                if self.first_header.is_none() {
                    self.first_header = Some(line);
                }
                let mut path: Path = parts.into_iter().map(Seg::Key).collect();
                // Inside an array of tables ([[park]] then [park.views]): under the latest entry.
                let upto = path.len() - usize::from(array);
                for k in (1..=upto).rev() {
                    if let Some(&count) = self.arrays.get(&path[..k]) {
                        path.insert(k, Seg::Index(count - 1));
                        break;
                    }
                }
                if array {
                    let count = self.arrays.entry(path.clone()).or_insert(0);
                    *count += 1;
                    path.push(Seg::Index(*count - 1));
                }
                table = path.clone();
                self.tables.insert(path, TableInfo { header: Some((line, end)), last: Some(end) });
                i = end;
                continue;
            }
            let (parts, j) = self.key_path(i, b'=')?;
            let mut start = j + 1;
            while matches!(self.at(start)?, b' ' | b'\t') {
                start += 1;
            }
            let end = self.value_end(start)?;
            let mut after = self.after_line(end);
            if self.text[end..after].contains(&b'#') {
                after = self.after_comments(after);
            }
            let mut full = table.clone();
            full.extend(parts.into_iter().map(Seg::Key));
            self.keys.insert(full, (line, start, end, after));
            if let Some(t) = self.tables.get_mut(&table) {
                t.last = Some(after);
            }
            i = after;
        }
        Ok(())
    }

    /// Past the indented comment lines that continue a key's own end-of-line comment.
    fn after_comments(&self, mut i: usize) -> usize {
        while i < self.text.len() {
            let mut j = i;
            while j < self.text.len() && matches!(self.text[j], b' ' | b'\t') {
                j += 1;
            }
            if j == i || j >= self.text.len() || self.text[j] != b'#' {
                break;
            }
            i = self.after_line(j);
        }
        i
    }
}

/// Why `walk` stopped: the change cannot be made in place, or the data cannot be written at all.
enum Bail {
    Unsupported,
    Fail(Error),
}

impl From<Error> for Bail {
    fn from(e: Error) -> Self {
        Bail::Fail(e)
    }
}

fn nest(path: &[&String], v: Value) -> Value {
    let mut v = v;
    for k in path.iter().rev() {
        let mut m = Map::new();
        m.insert((*k).clone(), v);
        v = Value::Object(m);
    }
    v
}

fn under(prefix: &[Seg], path: &[Seg]) -> bool {
    path.len() >= prefix.len() && &path[..prefix.len()] == prefix
}

struct Patcher<'a> {
    doc: Doc<'a>,
    edits: Vec<(usize, usize, String)>,
    appended: Vec<String>,
}

impl Patcher<'_> {
    fn new_table(&mut self, p: &[Seg], v: &Value) -> Result<(), Bail> {
        let names: Vec<&String> = p.iter().filter_map(|s| if let Seg::Key(k) = s { Some(k) } else { None }).collect();
        let mut lines = Vec::new();
        let nested = nest(&names, v.clone());
        table(&mut lines, &[], root_table(&nested)?)?;
        match p.iter().rposition(|s| matches!(s, Seg::Index(_))) {
            Some(last) => {
                let at = self.doc.tables.get(&p[..=last]).and_then(|t| t.last).ok_or(Bail::Unsupported)?;
                self.edits.push((at, at, lines.join("\n") + "\n\n"));
            }
            None => self.appended.push(lines.join("\n")),
        }
        Ok(())
    }

    fn remove(&mut self, path: &[Seg]) -> Result<(), Bail> {
        if self.doc.arrays.keys().any(|a| under(path, a)) {
            return Err(Bail::Unsupported);
        }
        for (p, &(line, _, _, after)) in &self.doc.keys {
            if under(path, p) {
                self.edits.push((line, after, String::new()));
            }
        }
        for (p, t) in &self.doc.tables {
            if let (false, true, Some((s, e))) = (p.is_empty(), under(path, p), t.header) {
                self.edits.push((s, e, String::new()));
            }
        }
        Ok(())
    }

    fn insert(&mut self, path: &[Seg], k: &str, v: &Value) -> Result<(), Bail> {
        let line = format!("{} = {}", key(k), value(v)?);
        let info = self.doc.tables.get(path);
        let missing = match info {
            None => true,
            Some(t) => path.is_empty() && t.last.is_none() && self.doc.first_header.is_some(),
        };
        if missing {
            if path.is_empty() {
                let at = self.doc.first_header.unwrap_or(0);
                self.edits.push((at, at, line + "\n\n"));
                return Ok(());
            }
            let mut m = Map::new();
            m.insert(k.to_string(), v.clone());
            return self.new_table(path, &Value::Object(m));
        }
        let at = info.and_then(|t| t.last).unwrap_or(0);
        self.edits.push((at, at, line + "\n"));
        Ok(())
    }

    /// The same entries in the same order, so comments stay with theirs.
    fn same_entries(a: &[Value], b: &[Value]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            let (Value::Object(x), Value::Object(y)) = (x, y) else { return false };
            if let Some(first) = x.keys().next() {
                let (p, q) = (x.get(first), y.get(first));
                let same = match (p, q) {
                    (Some(p), Some(q)) => py_eq(p, q),
                    (None, None) => true,
                    _ => false,
                };
                if !same {
                    return false;
                }
            }
            if !py_eq(&Value::Object(x.clone()), &Value::Object(y.clone()))
                && a.iter().enumerate().any(|(j, z)| j != i && py_eq(&Value::Object(y.clone()), z))
            {
                return false;
            }
        }
        true
    }

    fn walk(&mut self, path: &[Seg], a: &Map<String, Value>, b: &Map<String, Value>) -> Result<(), Bail> {
        for k in a.keys() {
            if !b.contains_key(k) {
                let mut p = path.to_vec();
                p.push(Seg::Key(k.clone()));
                self.remove(&p)?;
            }
        }
        for (k, v) in b {
            let mut p = path.to_vec();
            p.push(Seg::Key(k.clone()));
            if let Some(old) = a.get(k) {
                if py_eq(old, v) {
                    continue;
                }
                if let Some(&(_, start, end, _)) = self.doc.keys.get(&p) {
                    self.edits.push((start, end, value(v)?));
                } else if let (Value::Object(x), Value::Object(y)) = (old, v) {
                    self.walk(&p, x, y)?;
                } else if let (true, Value::Array(x), Value::Array(y)) = (self.doc.arrays.contains_key(&p), old, v) {
                    if !(table_list(v) && Self::same_entries(x, y)) {
                        return Err(Bail::Unsupported);
                    }
                    for (i, (x, y)) in x.iter().zip(y).enumerate() {
                        let (Value::Object(x), Value::Object(y)) = (x, y) else { return Err(Bail::Unsupported) };
                        let mut q = p.clone();
                        q.push(Seg::Index(i));
                        self.walk(&q, x, y)?;
                    }
                } else {
                    return Err(Bail::Unsupported);
                }
            } else if let Value::Object(m) = v {
                if !self.doc.keys.contains_key(&p) && !self.doc.keys.keys().any(|q| under(&p, q)) && !m.is_empty() {
                    self.new_table(&p, v)?;
                } else if self.doc.keys.contains_key(&p) || self.doc.keys.keys().any(|q| under(&p, q)) {
                    self.insert(path, k, v)?;
                }
            } else if let (true, Value::Array(items)) = (table_list(v), v) {
                if !inline_list(items, Some(k))? {
                    return Err(Bail::Unsupported);
                }
                self.insert(path, k, v)?;
            } else {
                self.insert(path, k, v)?;
            }
        }
        Ok(())
    }
}

/// `text` edited to read back as `data`, keeping comments and layout; `None` when that cannot be done in
/// place (the caller then writes the document anew with [`dumps`]).
pub fn patch(text: &str, data: &Value) -> Result<Option<String>, Error> {
    let mut text = text.to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let Ok(doc) = Doc::new(&text) else { return Ok(None) };
    let Ok(old) = parse(&text, false) else { return Ok(None) };
    let (Some(old_map), Some(new_map)) = (old.as_object(), data.as_object()) else {
        return Err(Error::Data("a TOML document is a table".into()));
    };
    let mut patcher = Patcher { doc, edits: Vec::new(), appended: Vec::new() };
    match patcher.walk(&[], old_map, new_map) {
        Ok(()) => {}
        Err(Bail::Unsupported) => return Ok(None),
        Err(Bail::Fail(e)) => return Err(e),
    }
    let Patcher { edits, appended, .. } = patcher;
    let mut order: Vec<usize> = (0..edits.len()).collect();
    // Back to front; at one place the later edit goes first, so the earlier one ends up in front of it.
    order.sort_by(|&x, &y| (edits[y].0, edits[y].1, y).cmp(&(edits[x].0, edits[x].1, x)));
    let mut out = text.into_bytes();
    for i in order {
        let (start, end, new) = &edits[i];
        let start = (*start).min(out.len());
        let end = (*end).clamp(start, out.len());
        out.splice(start..end, new.bytes());
    }
    let Ok(mut out) = String::from_utf8(out) else { return Ok(None) };
    if !appended.is_empty() {
        out = out.trim_end_matches('\n').to_string() + "\n" + &appended.join("\n") + "\n";
    }
    let out = collapse_blank_lines(&out);
    Ok(match parse(&out, false) {
        Ok(back) if py_eq(&back, data) => Some(out),
        _ => None,
    })
}

/// `re.sub(r"\n{3,}", "\n\n", text)`.
fn collapse_blank_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = 0;
    for c in text.chars() {
        if c == '\n' {
            run += 1;
            if run <= 2 {
                out.push(c);
            }
        } else {
            run = 0;
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dumps_puts_plain_keys_before_tables() {
        let data = json!({"views": {"pan": 0.5}, "name": "x", "park": [{"file": "a"}]});
        let text = dumps(&data, "hi").unwrap();
        assert_eq!(text, "# hi\n\nname = \"x\"\n\n[views]\npan = 0.5\n\n[[park]]\nfile = \"a\"\n");
        assert!(round_trips(&data).unwrap());
    }

    #[test]
    fn patch_keeps_comments() {
        let out = patch("# c\na = 1 # note\n", &json!({"a": 2, "b": true})).unwrap().unwrap();
        assert_eq!(out, "# c\na = 2 # note\nb = true\n");
    }
}
