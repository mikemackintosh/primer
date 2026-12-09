//! Stage: `std::fs::read` is written `std.fs.read`.
//!
//! A `.` in primer is read as a path step or as a field/method dot by the
//! rule in `guess`. Going from Rust, a `::` only becomes `.` where that rule
//! reads it back as a path step; otherwise it stays `::`. A real dot the
//! rule would misread gets a space in front of it.

use crate::generics::classify;
use crate::lexer::{apply, case, is_primitive, Case, Kind, Toks};
use crate::Stats;
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sep {
    Path,
    Real,
}

/// What stands directly to the left of a separator.
#[derive(Clone, Copy)]
enum Left {
    Name(usize),
    /// The end of a generic list, as in `Vec[u8].new()`.
    Generic,
}

/// Lower-case names this file brings in with `use`, `mod` or `extern crate`.
/// A dot after one of them is read as a path step.
fn modules<'s>(t: &Toks<'s>) -> HashSet<&'s str> {
    let mut set = HashSet::new();
    let mut in_use = false;
    // For each open `{` of a use group, the module it lists from.
    let mut owners: Vec<Option<&str>> = Vec::new();
    for i in 0..t.len() {
        if !t.is_sig(i) || t.raw[i] {
            continue;
        }
        let text = t.text(i);
        if in_use && text == "{" {
            let owner = t.prev_sig(i).and_then(|sep| t.prev_sig(sep)).and_then(|j| t.name(j));
            owners.push(owner.filter(|o| case(o) == Case::Lower && !matches!(*o, "self" | "super" | "crate")));
        } else if in_use && text == "}" {
            owners.pop();
        } else if in_use && text == "self" {
            if let Some(Some(owner)) = owners.last() {
                set.insert(*owner);
            }
        }
        let next = t.next_sig(i).map(|j| t.text(j)).unwrap_or("");
        if t.kind(i) == Kind::Ident && text == "use" && next != "<" {
            in_use = true;
        } else if text == ";" {
            in_use = false;
            owners.clear();
        } else if let Some(name) = t.name(i) {
            let prev = t.prev_sig(i).map(|j| t.text(j)).unwrap_or("");
            let leaf = in_use && matches!(next, ";" | "," | "}");
            let declared = prev == "mod" || prev == "crate" && t.prev_sig(i).and_then(|j| t.prev_sig(j)).map(|j| t.text(j)) == Some("extern");
            if (leaf || declared) && case(name) == Case::Lower && !matches!(name, "self" | "super" | "crate" | "_") {
                set.insert(name);
            }
        }
    }
    for name in bound(t) {
        set.remove(name);
    }
    set
}

/// Lower-case names the file also uses for a variable, parameter or field.
/// A dot after one of these is a field or method dot.
fn bound<'s>(t: &Toks<'s>) -> HashSet<&'s str> {
    let mut set = HashSet::new();
    for i in 0..t.len() {
        if !t.is_name(i) {
            continue;
        }
        let prev = t.prev_sig(i);
        let prev_text = prev.map(|j| t.text(j)).unwrap_or("");
        let before = prev.and_then(|j| t.prev_sig(j)).map(|j| t.text(j)).unwrap_or("");
        let next = t.next_sig(i).map(|j| t.text(j)).unwrap_or("");
        let declared = matches!(prev_text, "let" | "mut" | "ref" | "for") || (prev_text == "(" && before == "given");
        if declared || next == ":" {
            set.insert(t.name(i).unwrap_or(""));
        }
    }
    set
}

struct Reader<'t, 's> {
    t: &'t Toks<'s>,
    closers: Vec<bool>,
    modules: HashSet<&'s str>,
    bound: HashSet<&'s str>,
    in_use: bool,
    /// The token right after the last separator, and what that separator was.
    last: Option<(usize, Sep)>,
}

impl Reader<'_, '_> {
    fn left(&self, j: usize) -> Option<Left> {
        let t = self.t;
        if t.raw[j] {
            return None;
        }
        match t.kind(j) {
            Kind::Ident if t.text(j) == "try" && j > 0 && t.text(j - 1) == "." => None,
            Kind::Ident | Kind::RawIdent => Some(Left::Name(j)),
            Kind::Close if self.closers[j] => Some(Left::Generic),
            Kind::Punct if t.text(j) == ">" => {
                let arrow = j > 0 && matches!(t.text(j - 1), "-" | "=");
                (!arrow).then_some(Left::Generic)
            }
            _ => None,
        }
    }

    fn right_ok(&self, i: usize) -> bool {
        let t = self.t;
        let Some(k) = (i + 1 < t.len()).then_some(i + 1) else { return false };
        match t.kind(k) {
            Kind::Ident => !matches!(t.text(k), "await" | "try"),
            Kind::RawIdent => true,
            Kind::Open => self.in_use && t.text(k) == "{",
            Kind::Punct => self.in_use && t.text(k) == "*",
            _ => false,
        }
    }

    fn guess(&self, left: Left, i: usize) -> Sep {
        if self.in_use {
            return Sep::Path;
        }
        let j = match left {
            Left::Generic => return Sep::Path,
            Left::Name(j) => j,
        };
        let before = self.last.filter(|&(at, _)| at == j).map(|(_, sep)| sep);
        if before == Some(Sep::Real) {
            return Sep::Real;
        }
        let name = self.t.name(j).unwrap_or("");
        // `$x` in a macro stands for a value, except `$crate`.
        if j > 0 && self.t.text(j - 1) == "$" && name != "crate" {
            return Sep::Real;
        }
        match name {
            "self" => return Sep::Real,
            "crate" | "super" | "Self" => return Sep::Path,
            "std" | "core" | "alloc" if !self.bound.contains(name) => return Sep::Path,
            _ if is_primitive(name) => return Sep::Path,
            _ => {}
        }
        match case(name) {
            // `Ordering.Less.reverse()`: a method call on an enum variant.
            // `T.Item.default()` and `Self.Error.from(e)` stay path steps.
            Case::Camel if before == Some(Sep::Path) && self.variant_call(j, i) => Sep::Real,
            Case::Camel => Sep::Path,
            Case::Caps => Sep::Real,
            Case::Lower if before == Some(Sep::Path) || self.modules.contains(name) => Sep::Path,
            Case::Lower => Sep::Real,
        }
    }

    /// True for `Type.Variant.method`: the name at `j` follows a longer type
    /// name, and a lower-case name follows the separator at `i`.
    fn variant_call(&self, j: usize, i: usize) -> bool {
        let t = self.t;
        let owner = j.checked_sub(2).filter(|&o| t.is_name(o)).and_then(|o| t.name(o)).unwrap_or("");
        let owner_is_type = case(owner) == Case::Camel && owner != "Self" && owner.chars().count() > 1;
        let next = if i + 1 < t.len() { t.name(i + 1).unwrap_or("_") } else { "_" };
        owner_is_type && case(next) == Case::Lower && next != "_"
    }

    /// True if the names after the separator at `i` reach a type name or a
    /// macro call, as in `tokio.sync.Mutex` or `log.info!(..)`. Neither can
    /// follow a field or method dot, so every step before it is a path step.
    fn leads_to_item(&self, i: usize) -> bool {
        let t = self.t;
        let mut k = i + 1;
        while k < t.len() && t.is_name(k) {
            if case(t.name(k).unwrap_or("")) == Case::Camel {
                return true;
            }
            let after = if k + 1 < t.len() { t.text(k + 1) } else { "" };
            let after2 = if k + 2 < t.len() { t.text(k + 2) } else { "" };
            match after {
                "!" => return after2 != "=",
                "." | "::" => k += 2,
                _ if k + 1 < t.len() && t.spaces(k + 1) && matches!(after2, "." | "::") => k += 3,
                _ => return false,
            }
        }
        false
    }

    /// The rule's reading of a separator at `i` whose left neighbour is `j`.
    fn reads_as_path(&self, i: usize, j: usize) -> bool {
        self.right_ok(i)
            && self.left(j).is_some_and(|l| self.leads_to_item(i) || self.guess(l, i) == Sep::Path)
    }

    /// Keeps `in_use` current. Call for every code token.
    fn track(&mut self, i: usize) {
        let t = self.t;
        if t.kind(i) == Kind::Ident && t.text(i) == "use" {
            if t.next_sig(i).map(|j| t.text(j)) != Some("<") {
                self.in_use = true;
            }
        } else if t.text(i) == ";" {
            self.in_use = false;
        }
    }

    fn is_try(&self, i: usize) -> bool {
        i + 1 < self.t.len() && self.t.kind(i + 1) == Kind::Ident && self.t.text(i + 1) == "try"
    }
}

fn reader<'t, 's>(t: &'t Toks<'s>) -> Reader<'t, 's> {
    let (_, closers) = classify(t);
    Reader { t, closers, modules: modules(t), bound: bound(t), in_use: false, last: None }
}

pub fn forward(s: &str, stats: &mut Stats) -> String {
    let t = Toks::new(s);
    let mut r = reader(&t);
    let mut edits = Vec::new();
    for i in 0..t.len() {
        if !t.is_sig(i) || t.raw[i] {
            continue;
        }
        r.track(i);
        if t.kind(i) != Kind::Punct {
            continue;
        }
        let start = t.toks[i].start;
        match t.text(i) {
            "::" => {
                if i > 0 && r.reads_as_path(i, i - 1) {
                    edits.push((start, t.toks[i].end, ".".to_string()));
                    stats.paths_dotted += 1;
                } else {
                    stats.paths_kept += 1;
                }
                r.last = Some((i + 1, Sep::Path));
            }
            "." if r.is_try(i) => r.last = None,
            "." => {
                let misread = i > 0 && r.reads_as_path(i, i - 1);
                let spaced = i > 1 && t.spaces(i - 1) && r.reads_as_path(i, i - 2);
                if misread || spaced {
                    edits.push((start, start, " ".to_string()));
                    stats.dot_escapes += 1;
                }
                r.last = Some((i + 1, Sep::Real));
            }
            _ => {}
        }
    }
    apply(s, edits)
}

pub fn reverse(s: &str) -> (String, Vec<(usize, usize)>) {
    let t = Toks::new(s);
    let mut r = reader(&t);
    let mut out = String::with_capacity(s.len() + s.len() / 16);
    let mut points = Vec::with_capacity(t.len());
    for i in 0..t.len() {
        let text = t.text(i);
        let code = t.is_sig(i) && !t.raw[i];
        if code {
            r.track(i);
        }
        if code && t.kind(i) == Kind::Punct && text == "." && !r.is_try(i) {
            if i > 0 && r.reads_as_path(i, i - 1) {
                points.push((t.toks[i].start, out.len()));
                out.push_str("::");
                r.last = Some((i + 1, Sep::Path));
                continue;
            }
            if i > 1 && t.spaces(i - 1) && r.reads_as_path(i, i - 2) && out.ends_with(' ') {
                out.pop();
            }
            r.last = Some((i + 1, Sep::Real));
        } else if code && text == "::" {
            r.last = Some((i + 1, Sep::Path));
        } else if code && text == "." {
            r.last = None;
        }
        points.push((t.toks[i].start, out.len()));
        out.push_str(text);
    }
    (out, points)
}
