//! Last stage: `'a` is written `life a`, and a loop label `'outer` is
//! written `label outer`.
//!
//! Going back, `life` or `label`, one space, then a name is always a
//! lifetime. Which of the two words was used does not matter, so the forward
//! direction is free to pick the one that reads best.

use crate::lexer::{apply, is_ident_continue, Kind, Toks};
use crate::{Stats, WORDS};

/// Words that can follow a plain variable called `life` or `label`, as in
/// `for label in labels`. A lifetime with one of these names keeps its quote.
const NOT_A_NAME: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "Self", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while",
    "async", "await", "dyn", "life", "label",
];

fn is_word(text: &str) -> bool {
    text == "life" || text == "label"
}

/// True if token `i` is `life`/`label` and the reverse rule reads it, the
/// space after it and the name after that as one lifetime.
fn reads_as_lifetime(t: &Toks, i: usize) -> bool {
    if i + 2 >= t.len() || t.raw[i] || t.raw[i + 2] {
        return false;
    }
    let name = t.text(i + 2);
    t.kind(i) == Kind::Ident
        && is_word(t.text(i))
        && t.text(i + 1) == " "
        && matches!(t.kind(i + 2), Kind::Ident)
        && !NOT_A_NAME.contains(&name)
        && !WORDS.contains(&name)
}

/// A lifetime that names a loop or block: `'outer: loop`, `break 'outer`.
fn is_label(t: &Toks, i: usize) -> bool {
    if t.prev_sig(i).is_some_and(|p| matches!(t.text(p), "break" | "continue")) {
        return true;
    }
    let Some(colon) = t.next_sig(i).filter(|&c| t.text(c) == ":") else { return false };
    t.next_sig(colon).is_some_and(|n| matches!(t.text(n), "loop" | "while" | "for" | "{" | "unsafe"))
}

pub fn forward(s: &str, stats: &mut Stats) -> String {
    let t = Toks::new(s);
    let mut edits = Vec::new();
    for i in 0..t.len() {
        if t.raw[i] {
            continue;
        }
        let tok = &t.toks[i];
        match t.kind(i) {
            Kind::Lifetime => {
                let name = &t.text(i)[1..];
                let glued_before = s[..tok.start].chars().next_back().is_some_and(is_ident_continue);
                let glued_after = s[tok.end..].starts_with(['"', '#', '\'']);
                if glued_before || glued_after || NOT_A_NAME.contains(&name) || WORDS.contains(&name) {
                    stats.lifetimes_kept += 1;
                    continue;
                }
                let word = if is_label(&t, i) { "label" } else { "life" };
                edits.push((tok.start, tok.end, format!("{word} {name}")));
                stats.lifetimes_worded += 1;
            }
            // A plain name the reverse rule would take for the word.
            Kind::Ident if reads_as_lifetime(&t, i) => {
                edits.push((tok.start, tok.start, "r#".to_string()));
                stats.life_escapes += 1;
            }
            _ => {}
        }
    }
    apply(s, edits)
}

pub fn reverse(s: &str) -> (String, Vec<(usize, usize)>) {
    let t = Toks::new(s);
    let mut out = String::with_capacity(s.len());
    let mut points = Vec::with_capacity(t.len());
    let mut i = 0;
    while i < t.len() {
        points.push((t.toks[i].start, out.len()));
        if reads_as_lifetime(&t, i) {
            out.push('\'');
            points.push((t.toks[i + 1].start, out.len()));
            points.push((t.toks[i + 2].start, out.len()));
            out.push_str(t.text(i + 2));
            i += 3;
            continue;
        }
        let text = t.text(i);
        let escaped = t.kind(i) == Kind::RawIdent
            && !t.raw[i]
            && is_word(&text[2..])
            && i + 2 < t.len()
            && t.text(i + 1) == " "
            && t.kind(i + 2) == Kind::Ident;
        out.push_str(if escaped { &text[2..] } else { text });
        i += 1;
    }
    (out, points)
}
