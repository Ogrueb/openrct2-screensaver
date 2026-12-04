//! Python's `os.path` on text, for both its flavours: `posix` (posixpath) and `nt` (ntpath), each a
//! port of CPython 3.13's. `host` is the one Python uses on this platform; the tools call that.

/// posixpath.
pub mod posix {
    pub const SEP: char = '/';

    pub fn isabs(p: &str) -> bool {
        p.starts_with('/')
    }

    pub fn split(p: &str) -> (String, String) {
        let i = p.rfind('/').map_or(0, |i| i + 1);
        let (head, tail) = p.split_at(i);
        let head = if !head.is_empty() && head != "/".repeat(head.len()) { head.trim_end_matches('/') } else { head };
        (head.to_owned(), tail.to_owned())
    }

    pub fn basename(p: &str) -> &str {
        p.rsplit('/').next().unwrap_or("")
    }

    pub fn dirname(p: &str) -> String {
        split(p).0
    }

    pub fn splitext(p: &str) -> (&str, &str) {
        super::splitext_with(p, &['/'])
    }

    pub fn normpath(path: &str) -> String {
        if path.is_empty() {
            return ".".into();
        }
        let initial = if path.starts_with("//") && !path.starts_with("///") {
            2
        } else {
            usize::from(path.starts_with('/'))
        };
        let mut out: Vec<&str> = Vec::new();
        for part in path.split('/') {
            if part.is_empty() || part == "." {
                continue;
            }
            if part != ".." || (initial == 0 && out.is_empty()) || out.last() == Some(&"..") {
                out.push(part);
            } else if !out.is_empty() {
                out.pop();
            }
        }
        let joined = format!("{}{}", "/".repeat(initial), out.join("/"));
        if joined.is_empty() {
            ".".into()
        } else {
            joined
        }
    }

    pub fn join(a: &str, b: &str) -> String {
        if b.starts_with('/') {
            b.to_owned()
        } else if a.is_empty() || a.ends_with('/') {
            format!("{a}{b}")
        } else {
            format!("{a}/{b}")
        }
    }

    pub fn abspath_in(path: &str, cwd: &str) -> String {
        if isabs(path) {
            normpath(path)
        } else {
            normpath(&join(cwd, path))
        }
    }

    pub fn normcase(p: &str) -> String {
        p.to_owned()
    }

    /// The path's components after the root, for relpath.
    pub fn rest(abs: &str) -> (String, String) {
        (String::new(), abs.trim_start_matches('/').to_owned())
    }
}

/// ntpath.
pub mod nt {
    pub const SEP: char = '\\';
    const SEPS: &[char] = &['\\', '/'];

    /// `ntpath.splitroot`: drive, root, tail.
    pub fn splitroot(p: &str) -> (&str, &str, &str) {
        let normp = p.replace('/', "\\");
        let b = normp.as_bytes();
        if b.first() == Some(&b'\\') {
            if b.get(1) == Some(&b'\\') {
                let start = if normp.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("\\\\?\\UNC\\")) { 8 } else { 2 };
                let Some(index) = normp.get(start..).and_then(|s| s.find('\\')).map(|i| i + start) else {
                    return (p, "", "");
                };
                let Some(index2) = normp[index + 1..].find('\\').map(|i| i + index + 1) else {
                    return (p, "", "");
                };
                (&p[..index2], &p[index2..=index2], &p[index2 + 1..])
            } else {
                ("", &p[..1], &p[1..])
            }
        } else if b.get(1) == Some(&b':') && p.is_char_boundary(2) {
            if b.get(2) == Some(&b'\\') {
                (&p[..2], &p[2..3], &p[3..])
            } else {
                (&p[..2], "", &p[2..])
            }
        } else {
            ("", "", p)
        }
    }

    pub fn splitdrive(p: &str) -> (&str, &str) {
        let (d, _, _) = splitroot(p);
        p.split_at(d.len())
    }

    pub fn isabs(s: &str) -> bool {
        let head: String = s.chars().take(3).collect::<String>().replace('/', "\\");
        head.get(1..).is_some_and(|r| r.starts_with(":\\")) || head.starts_with("\\\\")
    }

    pub fn join(a: &str, b: &str) -> String {
        let (mut rd, mut rr, mut rp) = {
            let (d, r, p) = splitroot(a);
            (d.to_owned(), r.to_owned(), p.to_owned())
        };
        let (pd, pr, pp) = splitroot(b);
        if !pr.is_empty() {
            if !pd.is_empty() || rd.is_empty() {
                rd = pd.to_owned();
            }
            rr = pr.to_owned();
            rp = pp.to_owned();
        } else {
            let mut done = false;
            if !pd.is_empty() && pd != rd {
                if pd.to_lowercase() != rd.to_lowercase() {
                    rd = pd.to_owned();
                    rr = pr.to_owned();
                    rp = pp.to_owned();
                    done = true;
                } else {
                    rd = pd.to_owned();
                }
            }
            if !done {
                if rp.chars().last().is_some_and(|c| !SEPS.contains(&c)) {
                    rp.push(SEP);
                }
                rp.push_str(pp);
            }
        }
        if !rp.is_empty() && rr.is_empty() && rd.chars().last().is_some_and(|c| !":\\/".contains(c)) {
            return format!("{rd}\\{rp}");
        }
        format!("{rd}{rr}{rp}")
    }

    pub fn split(p: &str) -> (String, String) {
        let (d, r, rest) = splitroot(p);
        let i = rest.rfind(SEPS).map_or(0, |i| i + 1);
        let (head, tail) = rest.split_at(i);
        (format!("{d}{r}{}", head.trim_end_matches(SEPS)), tail.to_owned())
    }

    pub fn basename(p: &str) -> &str {
        let (_, _, rest) = splitroot(p);
        let i = rest.rfind(SEPS).map_or(0, |i| i + 1);
        &rest[i..]
    }

    pub fn dirname(p: &str) -> String {
        split(p).0
    }

    pub fn splitext(p: &str) -> (&str, &str) {
        super::splitext_with(p, SEPS)
    }

    pub fn normpath(path: &str) -> String {
        let path = path.replace('/', "\\");
        let (drive, root, rest) = splitroot(&path);
        let prefix = format!("{drive}{root}");
        let mut comps: Vec<&str> = rest.split('\\').collect();
        let mut i = 0;
        while i < comps.len() {
            if comps[i].is_empty() || comps[i] == "." {
                comps.remove(i);
            } else if comps[i] == ".." {
                if i > 0 && comps[i - 1] != ".." {
                    comps.drain(i - 1..=i);
                    i -= 1;
                } else if i == 0 && !root.is_empty() {
                    comps.remove(i);
                } else {
                    i += 1;
                }
            } else {
                i += 1;
            }
        }
        if prefix.is_empty() && comps.is_empty() {
            comps.push(".");
        }
        format!("{prefix}{}", comps.join("\\"))
    }

    /// `abspath` as CPython's fallback writes it (outside Windows): relative to `cwd`.
    pub fn abspath_in(path: &str, cwd: &str) -> String {
        if isabs(path) {
            normpath(path)
        } else {
            normpath(&join(cwd, path))
        }
    }

    pub fn normcase(p: &str) -> String {
        p.replace('/', "\\").to_lowercase()
    }

    /// Drive and the components after the root, for relpath.
    pub fn rest(abs: &str) -> (String, String) {
        let (d, _, r) = splitroot(abs);
        (d.to_owned(), r.to_owned())
    }
}

fn splitext_with<'a>(p: &'a str, seps: &[char]) -> (&'a str, &'a str) {
    let sep_index = p.rfind(seps);
    if let Some(dot) = p.rfind('.') {
        let start = sep_index.map_or(0, |i| i + 1);
        if sep_index.is_none_or(|s| dot > s) && p[start..dot].chars().any(|c| c != '.') {
            return p.split_at(dot);
        }
    }
    (p, "")
}

#[cfg(windows)]
pub use nt as host;
#[cfg(not(windows))]
pub use posix as host;

/// `os.path.abspath` on this platform.
pub fn abspath(path: &str) -> String {
    #[cfg(windows)]
    {
        let normal = nt::normpath(path);
        if let Ok(full) = std::path::absolute(&normal) {
            return full.to_string_lossy().into_owned();
        }
    }
    let cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    host::abspath_in(path, &cwd)
}

/// `os.path.relpath(path, start)` on this platform; `None` where Python raises (another drive).
pub fn relpath(path: &str, start: &str) -> Option<String> {
    let sep = host::SEP.to_string();
    let (sd, sr) = host::rest(&abspath(start));
    let (pd, pr) = host::rest(&abspath(path));
    if host::normcase(&sd) != host::normcase(&pd) {
        return None;
    }
    let parts = |s: &str| -> Vec<String> {
        s.split(host::SEP).filter(|x| !x.is_empty()).map(str::to_owned).collect()
    };
    let (s, p) = (parts(&sr), parts(&pr));
    let common = s.iter().zip(&p).take_while(|(a, b)| host::normcase(a) == host::normcase(b)).count();
    let mut out: Vec<String> = vec!["..".to_owned(); s.len() - common];
    out.extend(p[common..].iter().cloned());
    Some(if out.is_empty() { ".".to_owned() } else { out.join(&sep) })
}
