//! Stage: `Vec<T>` and `collect::<T>()` are written `Vec[T]` and `collect[T]()`.
//!
//! A `[` in primer is read as a generic list or as a plain bracket by the
//! rule in `guess`. Going from Rust, a generic list is only rewritten when
//! that rule will read it back correctly; otherwise it stays as `<...>`.
//! A plain `[` the rule would misread gets a space in front of it.

use crate::lexer::{apply, case, is_primitive, Case, Kind, Toks};
use crate::Stats;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Guess {
    Real,
    Generic { turbo: bool },
}

fn type_like(t: &Toks, i: usize) -> bool {
    match t.kind(i) {
        Kind::Lifetime => true,
        Kind::Punct => t.text(i) == "&",
        Kind::Ident | Kind::RawIdent => {
            let n = t.name(i).unwrap_or("");
            matches!(n, "_" | "borrow" | "dyn" | "impl") || is_primitive(n) || case(n) == Case::Camel
        }
        _ => false,
    }
}

/// How primer reads a bracket that directly follows the name at `l`.
/// `open` and `close` are the bracket tokens themselves.
pub fn guess(t: &Toks, l: usize, open: usize, close: usize) -> Guess {
    let Some(name) = t.name(l) else { return Guess::Real };
    let before = t.prev_sig(l).map(|j| t.text(j)).unwrap_or("");
    let after = if close + 1 < t.len() { t.text(close + 1) } else { "" };
    if before == "fn" || matches!(name, "impl" | "for") {
        return Guess::Generic { turbo: false };
    }
    match case(name) {
        Case::Camel => {
            let declared = matches!(before, "struct" | "enum" | "union" | "trait" | "type");
            Guess::Generic { turbo: !declared && matches!(after, "(" | "::" | ".") }
        }
        Case::Caps => Guess::Real,
        Case::Lower => {
            if after == "(" && open + 1 < close && type_like(t, open + 1) {
                Guess::Generic { turbo: true }
            } else {
                Guess::Real
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Bracket {
    Real,
    /// A plain bracket written with one extra space so it is not misread.
    Escaped,
    Generic { turbo: bool },
}

/// Reads every `[` in primer text. Returns what each opening bracket is and,
/// per token, whether it is the `]` that closes a generic list.
pub fn classify(t: &Toks) -> (Vec<Bracket>, Vec<bool>) {
    let close = t.matching();
    let mut kinds = vec![Bracket::Real; t.len()];
    let mut closers = vec![false; t.len()];
    for i in 0..t.len() {
        if t.kind(i) != Kind::Open || t.text(i) != "[" || t.raw[i] {
            continue;
        }
        let Some(c) = close[i] else { continue };
        if i >= 1 && t.is_name(i - 1) {
            if let Guess::Generic { turbo } = guess(t, i - 1, i, c) {
                kinds[i] = Bracket::Generic { turbo };
                closers[c] = true;
            }
        } else if i >= 2 && t.spaces(i - 1) && t.is_name(i - 2) && guess(t, i - 2, i, c) != Guess::Real {
            kinds[i] = Bracket::Escaped;
        }
    }
    (kinds, closers)
}

/// `pairs` lists the generic lists the Rust parser found, as the byte
/// offsets of `<` and `>` in `w`, with a flag for the `::<` form.
pub fn forward(w: &str, pairs: &[(bool, usize, usize)], stats: &mut Stats) -> String {
    let t = Toks::new(w);
    let at: HashMap<usize, usize> = t.toks.iter().enumerate().map(|(i, k)| (k.start, i)).collect();
    let mut edits = Vec::new();
    for &(turbo, lt, gt) in pairs {
        let (Some(&o), Some(&c)) = (at.get(&lt), at.get(&gt)) else { continue };
        if t.raw[o] || t.text(o) != "<" || t.text(c) != ">" {
            continue;
        }
        let name_at = if turbo { o.checked_sub(2).filter(|_| t.text(o - 1) == "::") } else { o.checked_sub(1) };
        let fits = name_at.is_some_and(|l| t.is_name(l) && guess(&t, l, o, c) == Guess::Generic { turbo });
        if fits {
            let start = if turbo { t.toks[o - 1].start } else { t.toks[o].start };
            edits.push((start, t.toks[o].end, "[".to_string()));
            edits.push((t.toks[c].start, t.toks[c].end, "]".to_string()));
            stats.generics_bracketed += 1;
        } else {
            stats.generics_kept += 1;
        }
    }
    let (kinds, _) = classify(&t);
    for i in 0..t.len() {
        if kinds[i] != Bracket::Real {
            edits.push((t.toks[i].start, t.toks[i].start, " ".to_string()));
            stats.bracket_escapes += 1;
        }
    }
    apply(w, edits)
}

pub fn reverse(s: &str) -> (String, Vec<(usize, usize)>) {
    let t = Toks::new(s);
    let (kinds, closers) = classify(&t);
    let mut out = String::with_capacity(s.len());
    let mut points = Vec::with_capacity(t.len());
    for i in 0..t.len() {
        if kinds[i] == Bracket::Escaped && out.ends_with(' ') {
            out.pop();
        }
        points.push((t.toks[i].start, out.len()));
        match kinds[i] {
            Bracket::Generic { turbo: true } => out.push_str("::<"),
            Bracket::Generic { turbo: false } => out.push('<'),
            _ if closers[i] => out.push('>'),
            _ => out.push_str(t.text(i)),
        }
    }
    (out, points)
}
