//! A small argument parser that reads a command line, and words its usage, help and errors, the way Python's
//! `argparse` does for the three tools.

use std::collections::{HashMap, HashSet};
use std::io::Write;

const WIDTH: usize = 78;
const HELP_POSITION: usize = 24;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Flag,
    Value,
    Append,
}

/// What a value must parse as.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Text,
    Int,
    Float,
}

/// An optional argument.
pub struct Arg {
    names: Vec<&'static str>,
    dest: &'static str,
    kind: Kind,
    metavar: String,
    help: Option<&'static str>,
    default: Option<&'static str>,
    choices: Vec<&'static str>,
    value_type: Type,
}

impl Arg {
    fn new(names: &[&'static str], dest: &'static str, kind: Kind, metavar: &str) -> Arg {
        Arg { names: names.to_vec(), dest, kind, metavar: metavar.to_owned(), help: None, default: None, choices: Vec::new(), value_type: Type::Text }
    }

    pub fn flag(names: &[&'static str], dest: &'static str) -> Arg {
        Arg::new(names, dest, Kind::Flag, "")
    }

    pub fn value(names: &[&'static str], dest: &'static str, metavar: &str) -> Arg {
        Arg::new(names, dest, Kind::Value, metavar)
    }

    pub fn append(names: &[&'static str], dest: &'static str, metavar: &str) -> Arg {
        Arg::new(names, dest, Kind::Append, metavar)
    }

    pub fn help(mut self, text: &'static str) -> Arg {
        self.help = Some(text);
        self
    }

    pub fn default(mut self, text: &'static str) -> Arg {
        self.default = Some(text);
        self
    }

    pub fn choices(mut self, choices: &[&'static str]) -> Arg {
        self.choices = choices.to_vec();
        self.metavar = format!("{{{}}}", choices.join(","));
        self
    }

    pub fn typed(mut self, value_type: Type) -> Arg {
        self.value_type = value_type;
        self
    }

    fn label(&self) -> String {
        self.names.join("/")
    }

    fn usage_part(&self) -> String {
        match self.kind {
            Kind::Flag => format!("[{}]", self.names[0]),
            _ => format!("[{} {}]", self.names[0], self.metavar),
        }
    }

    fn invocation(&self) -> String {
        match self.kind {
            Kind::Flag => self.names.join(", "),
            // Python 3.13 words the metavar once, after the last name
            _ => format!("{} {}", self.names.join(", "), self.metavar),
        }
    }
}

/// How many words the positional argument takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Nargs {
    ZeroOrOne,
    ZeroOrMore,
    OneOrMore,
}

struct Positional {
    name: &'static str,
    nargs: Nargs,
    help: &'static str,
}

/// A command line's shape.
pub struct Spec {
    prog: &'static str,
    description: &'static str,
    options: Vec<Arg>,
    positional: Option<Positional>,
}

/// What reading a command line gave.
pub enum Outcome {
    Run(Parsed),
    /// `-h`: the help text, for standard output.
    Help(String),
    /// A usage error: usage and message, for standard error (status 2).
    Usage(String),
}

/// The words of a command line, by destination name.
#[derive(Default)]
pub struct Parsed {
    values: HashMap<&'static str, String>,
    lists: HashMap<&'static str, Vec<String>>,
    flags: HashSet<&'static str>,
    positionals: Vec<String>,
}

impl Parsed {
    pub fn text(&self, dest: &str) -> Option<&str> {
        self.values.get(dest).map(String::as_str)
    }

    pub fn list(&self, dest: &str) -> &[String] {
        self.lists.get(dest).map_or(&[], Vec::as_slice)
    }

    pub fn flag(&self, dest: &str) -> bool {
        self.flags.contains(dest)
    }

    pub fn positionals(&self) -> &[String] {
        &self.positionals
    }

    /// An `Int`-typed option, validated when the line was read.
    pub fn int(&self, dest: &str) -> Option<i64> {
        self.text(dest).and_then(python_int)
    }

    /// A `Float`-typed option, validated when the line was read.
    pub fn float(&self, dest: &str) -> Option<f64> {
        self.text(dest).and_then(python_float)
    }
}

/// `int(text)` for a plain decimal, with the signs, spaces and underscores Python accepts.
fn python_int(text: &str) -> Option<i64> {
    let t = text.trim();
    let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
    let valid = !digits.is_empty()
        && !digits.starts_with('_')
        && !digits.ends_with('_')
        && !digits.contains("__")
        && digits.chars().all(|c| c.is_ascii_digit() || c == '_');
    if !valid {
        return None;
    }
    t.replace('_', "").parse().ok()
}

fn python_float(text: &str) -> Option<f64> {
    let t = text.trim();
    let lower = t.to_ascii_lowercase();
    let bare = lower.trim_start_matches(['+', '-']);
    if matches!(bare, "inf" | "infinity" | "nan") {
        return lower.parse().ok();
    }
    let ok = !t.is_empty()
        && !t.contains(|c: char| c.is_alphabetic() && !matches!(c, 'e' | 'E'))
        && !t.starts_with('_')
        && !t.ends_with('_')
        && !t.contains("__");
    if !ok {
        return None;
    }
    t.replace('_', "").parse().ok()
}

fn negative_number(word: &str) -> bool {
    let Some(rest) = word.strip_prefix('-') else { return false };
    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '.') && rest.chars().any(|c| c.is_ascii_digit()) && rest.matches('.').count() <= 1
}

fn is_option_word(word: &str) -> bool {
    word.starts_with('-') && word != "-" && !negative_number(word)
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

fn usage_lines(parts: &[String], indent: usize, prefix: Option<usize>) -> Vec<String> {
    let pad = " ".repeat(indent);
    let mut lines = Vec::new();
    let mut line: Vec<&str> = Vec::new();
    let mut line_len = prefix.unwrap_or(indent) as isize - 1;
    for part in parts {
        if line_len + 1 + part.chars().count() as isize > WIDTH as isize && !line.is_empty() {
            lines.push(format!("{pad}{}", line.join(" ")));
            line.clear();
            line_len = indent as isize - 1;
        }
        line.push(part);
        line_len += part.chars().count() as isize + 1;
    }
    if !line.is_empty() {
        lines.push(format!("{pad}{}", line.join(" ")));
    }
    if prefix.is_some() {
        if let Some(first) = lines.first_mut() {
            *first = first[indent..].to_owned();
        }
    }
    lines
}

impl Spec {
    pub fn new(prog: &'static str, description: &'static str) -> Spec {
        let help = Arg::flag(&["-h", "--help"], "help").help("show this help message and exit");
        Spec { prog, description, options: vec![help], positional: None }
    }

    pub fn option(mut self, arg: Arg) -> Spec {
        self.options.push(arg);
        self
    }

    pub fn positional(mut self, name: &'static str, nargs: Nargs, help: &'static str) -> Spec {
        self.positional = Some(Positional { name, nargs, help });
        self
    }

    fn positional_part(&self) -> Option<String> {
        self.positional.as_ref().map(|p| match p.nargs {
            Nargs::ZeroOrOne => format!("[{}]", p.name),
            Nargs::ZeroOrMore => format!("[{0} ...]", p.name),
            Nargs::OneOrMore => format!("{0} [{0} ...]", p.name),
        })
    }

    /// The usage lines, wrapped as `argparse` wraps them.
    pub fn usage(&self) -> String {
        let prefix = "usage: ";
        let mut parts: Vec<String> = self.options.iter().map(Arg::usage_part).collect();
        let positional: Vec<String> = self.positional_part().into_iter().collect();
        let one_line = format!("{} {}", self.prog, parts.iter().chain(&positional).cloned().collect::<Vec<_>>().join(" "));
        if prefix.len() + one_line.len() <= WIDTH {
            return format!("{prefix}{one_line}\n");
        }
        let indent = prefix.len() + self.prog.len() + 1;
        let mut all = vec![self.prog.to_owned()];
        all.append(&mut parts);
        let mut lines = usage_lines(&all, indent, Some(prefix.len()));
        lines.extend(usage_lines(&positional, indent, None));
        format!("{prefix}{}\n", lines.join("\n"))
    }

    /// The text `-h` prints.
    pub fn help(&self) -> String {
        let mut text = self.usage();
        text.push('\n');
        for line in wrap(self.description, WIDTH) {
            text.push_str(&line);
            text.push('\n');
        }
        let mut heads: Vec<(String, Option<&str>)> = Vec::new();
        let positional = self.positional.as_ref().map(|p| (p.name.to_owned(), Some(p.help)));
        let widest = self.options.iter().map(|a| a.invocation().len()).chain(positional.iter().map(|p| p.0.len())).max().unwrap_or(0);
        let position = (widest + 4).min(HELP_POSITION);
        let block = |heads: &[(String, Option<&str>)], text: &mut String| {
            for (head, help) in heads {
                let lines = help.map(|h| wrap(h, WIDTH - position)).unwrap_or_default();
                if lines.is_empty() {
                    text.push_str(&format!("  {head}\n"));
                    continue;
                }
                if head.len() + 2 <= position - 2 {
                    text.push_str(&format!("  {head:<w$}  {}\n", lines[0], w = position - 4));
                } else {
                    text.push_str(&format!("  {head}\n{:position$}{}\n", "", lines[0]));
                }
                for line in &lines[1..] {
                    text.push_str(&format!("{:position$}{line}\n", ""));
                }
            }
        };
        if let Some(p) = positional {
            heads.push(p);
            text.push_str("\npositional arguments:\n");
            block(&heads, &mut text);
        }
        heads = self.options.iter().map(|a| (a.invocation(), a.help)).collect();
        text.push_str("\noptions:\n");
        block(&heads, &mut text);
        text
    }

    fn fail(&self, message: &str) -> Outcome {
        Outcome::Usage(format!("{}{}: error: {message}\n", self.usage(), self.prog))
    }

    fn find(&self, word: &str) -> Result<Option<(&Arg, Option<String>)>, String> {
        if let Some(long) = word.strip_prefix("--") {
            let (name, attached) = match long.split_once('=') {
                Some((n, v)) => (format!("--{n}"), Some(v.to_owned())),
                None => (word.to_owned(), None),
            };
            let exact = self.options.iter().find(|a| a.names.contains(&name.as_str()));
            if let Some(a) = exact {
                return Ok(Some((a, attached)));
            }
            let near: Vec<(&Arg, &str)> = self
                .options
                .iter()
                .flat_map(|a| a.names.iter().filter(|n| n.starts_with("--") && n.starts_with(name.as_str())).map(move |n| (a, *n)))
                .collect();
            return match near.as_slice() {
                [] => Ok(None),
                [(a, _)] => Ok(Some((a, attached))),
                many => Err(format!("ambiguous option: {name} could match {}", many.iter().map(|m| m.1).collect::<Vec<_>>().join(", "))),
            };
        }
        let short = &word[..2.min(word.len())];
        match self.options.iter().find(|a| a.names.contains(&short)) {
            Some(a) if word.len() == 2 => Ok(Some((a, None))),
            Some(a) if a.kind != Kind::Flag => Ok(Some((a, Some(word[2..].to_owned())))),
            _ => Ok(None),
        }
    }

    /// Reads a command line.
    pub fn parse(&self, args: &[String]) -> Outcome {
        let mut parsed = Parsed::default();
        let mut extras: Vec<String> = Vec::new();
        let mut rest = args.iter().peekable();
        let mut only_words = false;
        while let Some(word) = rest.next() {
            if only_words || !is_option_word(word) {
                parsed.positionals.push(word.clone());
                continue;
            }
            if word == "--" {
                only_words = true;
                continue;
            }
            let (arg, attached) = match self.find(word) {
                Ok(Some(found)) => found,
                Ok(None) => {
                    extras.push(word.clone());
                    continue;
                }
                Err(message) => return self.fail(&message),
            };
            if arg.dest == "help" {
                return Outcome::Help(self.help());
            }
            if arg.kind == Kind::Flag {
                if attached.is_some() {
                    return self.fail(&format!("argument {}: ignored explicit argument {}", arg.label(), quote(&attached.unwrap_or_default())));
                }
                parsed.flags.insert(arg.dest);
                continue;
            }
            let value = match attached {
                Some(v) => v,
                None => match rest.peek() {
                    Some(next) if !is_option_word(next) => rest.next().cloned().unwrap_or_default(),
                    _ => return self.fail(&format!("argument {}: expected one argument", arg.label())),
                },
            };
            let valid = match arg.value_type {
                Type::Text => true,
                Type::Int => python_int(&value).is_some(),
                Type::Float => python_float(&value).is_some(),
            };
            if !valid {
                let kind = if arg.value_type == Type::Int { "int" } else { "float" };
                return self.fail(&format!("argument {}: invalid {kind} value: {}", arg.label(), quote(&value)));
            }
            if !arg.choices.is_empty() && !arg.choices.contains(&value.as_str()) {
                let all: Vec<String> = arg.choices.iter().map(|c| quote(c)).collect();
                return self.fail(&format!("argument {}: invalid choice: {} (choose from {})", arg.label(), quote(&value), all.join(", ")));
            }
            if arg.kind == Kind::Append {
                parsed.lists.entry(arg.dest).or_default().push(value);
            } else {
                parsed.values.insert(arg.dest, value);
            }
        }
        if let Some(p) = &self.positional {
            if p.nargs == Nargs::OneOrMore && parsed.positionals.is_empty() {
                return self.fail(&format!("the following arguments are required: {}", p.name));
            }
            if p.nargs == Nargs::ZeroOrOne && parsed.positionals.len() > 1 {
                extras.extend(parsed.positionals.drain(1..));
            }
        } else {
            extras.append(&mut parsed.positionals);
        }
        if !extras.is_empty() {
            return self.fail(&format!("unrecognized arguments: {}", extras.join(" ")));
        }
        for arg in &self.options {
            if let (Some(default), false) = (arg.default, parsed.values.contains_key(arg.dest)) {
                if arg.kind == Kind::Value {
                    parsed.values.insert(arg.dest, default.to_owned());
                }
            }
        }
        Outcome::Run(parsed)
    }

    /// An error of the program itself, worded as `ArgumentParser.error` does.
    pub fn error(&self, message: &str) -> Outcome {
        self.fail(message)
    }
}

/// `repr` of a string, as the messages show it.
fn quote(text: &str) -> String {
    crate::text::quoted(text)
}

/// Writes `text` and gives `status`.
pub fn finish(to: &mut dyn Write, text: &str, status: i32) -> i32 {
    let _ = write!(to, "{text}");
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    fn spec() -> Spec {
        Spec::new("x.py", "A tool.")
            .option(Arg::value(&["-o", "--out"], "out", "OUT").default("here"))
            .option(Arg::value(&["--runs"], "runs", "RUNS").typed(Type::Int))
            .option(Arg::append(&["--set"], "set", "OPTION=VALUE"))
            .option(Arg::flag(&["--no-fill"], "no_fill"))
            .positional("parks", Nargs::OneOrMore, "parks")
    }

    #[test]
    fn options_and_words_are_read() {
        let Outcome::Run(p) = spec().parse(&words(&["a", "--set", "k=1", "--set=j=2", "-ofoo", "--no-f", "b", "--runs", "-3"])) else {
            panic!("a line that parses")
        };
        assert_eq!(p.positionals(), ["a", "b"]);
        assert_eq!(p.list("set"), ["k=1", "j=2"]);
        assert_eq!(p.text("out"), Some("foo"));
        assert_eq!(p.int("runs"), Some(-3));
        assert!(p.flag("no_fill"));
    }

    #[test]
    fn mistakes_give_usage_errors() {
        for line in [&["--runs", "x", "a"][..], &[], &["a", "--nope"], &["a", "-o"]] {
            assert!(matches!(spec().parse(&words(line)), Outcome::Usage(_)));
        }
    }

    #[test]
    fn python_numbers() {
        assert_eq!(python_int(" 1_000 "), Some(1000));
        assert_eq!(python_int("1__0"), None);
        assert_eq!(python_float("1e3"), Some(1000.0));
        assert_eq!(python_float("abc"), None);
    }

    #[test]
    fn usage_wraps_like_argparse() {
        let text = spec().usage();
        assert!(text.starts_with("usage: x.py [-h] [-o OUT] [--runs RUNS] [--set OPTION=VALUE] [--no-fill]"));
    }
}
