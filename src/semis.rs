//! Stage: the `;` at the end of a line is left out.
//!
//! One tracker (`run`) reads the text in both directions and applies one
//! rule (`rule`) to say whether a line end is a statement end. Going to
//! primer, a `;` is dropped only where the rule puts it back. Where the rule
//! would add one that Rust does not have, the line is marked with a
//! trailing `\`.

use crate::lexer::{case, Case, Kind, Toks};
use crate::Stats;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ctx {
    /// Statements or items: line ends matter here.
    Block,
    /// Comma lists in braces: struct fields, enum variants, `use` groups.
    List,
    /// The arms of a `match`.
    Arms,
    /// Inside `(...)` or `[...]`.
    Paren,
    /// Inside a macro call: left exactly as written.
    Opaque,
}

struct Frame {
    ctx: Ctx,
    use_list: bool,
    /// First word of the current statement, after `pub` and friends.
    head: Option<String>,
    head_open: bool,
    assign: bool,
    pending_match: bool,
    pending_ctrl: bool,
    /// Last code token of the current statement, and where it ends in the output.
    p: Option<usize>,
    p_out: usize,
    p_points: usize,
    newline: bool,
    suppress: bool,
}

impl Frame {
    fn new(ctx: Ctx, use_list: bool) -> Frame {
        Frame {
            ctx,
            use_list,
            head: None,
            head_open: false,
            assign: false,
            pending_match: false,
            pending_ctrl: false,
            p: None,
            p_out: 0,
            p_points: 0,
            newline: false,
            suppress: false,
        }
    }

    fn reset(&mut self) {
        self.head = None;
        self.head_open = false;
        self.assign = false;
        self.pending_match = false;
        self.pending_ctrl = false;
        self.p = None;
        self.suppress = false;
    }

    fn head(&self) -> &str {
        self.head.as_deref().unwrap_or("")
    }

    fn set_head(&mut self, word: &str) {
        self.head = Some(word.to_string());
        self.head_open = matches!(word, "pub" | "default" | "async" | "unsafe" | "extern" | "const");
    }

    /// Notes an ordinary token of the current statement.
    fn see(&mut self, t: &Toks, i: usize) {
        let text = t.text(i);
        let kind = t.kind(i);
        if self.head.is_none() {
            self.set_head(text);
        } else if self.head_open {
            let replace = match self.head() {
                "pub" | "default" => true,
                "const" => matches!(text, "fn" | "unsafe" | "async" | "extern"),
                "unsafe" => matches!(text, "fn" | "impl" | "trait" | "extern" | "mod"),
                "async" => matches!(text, "fn" | "unsafe"),
                "extern" if kind == Kind::Literal => return,
                "extern" => text == "fn",
                _ => false,
            };
            if replace {
                self.set_head(text);
            } else {
                self.head_open = false;
            }
        }
        if kind == Kind::Punct && text == "=" {
            let before = if i > 0 { t.text(i - 1) } else { "" };
            let after = if i + 1 < t.len() { t.text(i + 1) } else { "" };
            if !matches!(before, "=" | "!" | "<" | ">") && !matches!(after, "=" | ">") {
                self.assign = true;
            }
        }
        if kind == Kind::Ident {
            match text {
                "match" => self.pending_match = true,
                "if" | "while" | "for" => self.pending_ctrl = true,
                _ => {}
            }
        }
    }

    fn see_open(&mut self, text: &str) {
        if self.head.is_none() {
            self.head = Some(text.to_string());
        } else if self.head_open && !(self.head() == "pub" && text == "(") {
            self.head_open = false;
        }
    }

    fn brace_needs_semi(&self) -> bool {
        const NEVER: &[&str] = &[
            "if", "while", "for", "match", "loop", "unsafe", "async", "fn", "impl", "trait", "struct",
            "enum", "union", "mod", "extern", "macro_rules", "yield", "else",
        ];
        matches!(self.head(), "use" | "return" | "break" | "let" | "const" | "static" | "type")
            || (self.assign && !NEVER.contains(&self.head()))
    }
}

const ITEM_HEADS: &[&str] = &[
    "impl", "trait", "fn", "mod", "extern", "unsafe", "async", "loop", "struct", "enum", "union", "macro_rules",
];

/// Decides what kind of region an opening bracket starts.
fn open(t: &Toks, top: &mut Frame, i: usize) -> (Ctx, bool) {
    if top.ctx == Ctx::Opaque {
        return (Ctx::Opaque, false);
    }
    let text = t.text(i);
    let q = t.prev_sig(i).filter(|&q| !t.raw[q]);
    let q_text = q.map(|q| t.text(q)).unwrap_or("");
    if q_text == "!" {
        return (Ctx::Opaque, false);
    }
    if let Some(q) = q {
        let after_bang = t.prev_sig(q).map(|b| t.text(b)) == Some("!");
        if text == "{" && t.is_name(q) && after_bang {
            return (Ctx::Opaque, false);
        }
    }
    if text != "{" {
        return (Ctx::Paren, false);
    }
    let block = top.ctx == Ctx::Block;
    if top.use_list || (block && top.head() == "use") {
        return (Ctx::List, true);
    }
    if block && matches!(top.head(), "struct" | "enum" | "union") {
        return (Ctx::List, false);
    }
    if top.pending_match {
        top.pending_match = false;
        return (Ctx::Arms, false);
    }
    if top.pending_ctrl {
        top.pending_ctrl = false;
        return (Ctx::Block, false);
    }
    let value_name = q.is_some_and(|q| {
        (t.is_name(q) && case(t.name(q).unwrap_or("")) == Case::Camel) || matches!(q_text, "]" | ">")
    });
    if value_name && !(block && ITEM_HEADS.contains(&top.head())) {
        return (Ctx::List, false);
    }
    (Ctx::Block, false)
}

#[derive(PartialEq, Eq)]
enum Act {
    /// A statement ends here and takes a `;`.
    Insert,
    /// A statement ends here with no `;`, like after an `if` block.
    End,
    /// The statement runs on to the next line.
    Continue,
}

/// A line that starts with one of these carries on the statement above it.
fn continues(t: &Toks, n: usize) -> bool {
    let text = t.text(n);
    match t.kind(n) {
        Kind::Punct => matches!(
            text,
            "." | ".." | "..=" | "?" | "+" | "-" | "*" | "/" | "%" | "^" | "|" | "&" | "<" | ">" | "=" | "!" | ":"
                | "," | "::"
        ),
        Kind::Close => text != "}",
        Kind::Open => text == "{",
        Kind::Ident => {
            matches!(text, "else" | "as" | "where" | "and" | "or" | "gives" | "until" | "through" | "then" | "in")
        }
        _ => false,
    }
}

/// Words that can never be the last word of a statement.
const NOT_AN_END: &[&str] = &[
    "where", "else", "in", "as", "let", "mut", "fn", "if", "match", "for", "while", "loop", "move", "ref", "pub",
    "use", "impl", "dyn", "unsafe", "async", "const", "static", "type", "struct", "enum", "trait", "mod", "extern",
    "and", "or", "not", "borrow", "deref", "gives", "then", "until", "through", "yield",
];

/// The one rule: with `p` the last token on a line and `n` the first token
/// of the next line of code, does a statement end between them?
fn rule(t: &Toks, f: &Frame, n: Option<usize>) -> Act {
    let Some(p) = f.p else { return Act::Continue };
    let cont = n.is_some_and(|n| continues(t, n));
    let text = t.text(p);
    let ends = match t.kind(p) {
        Kind::Close if text == "}" => {
            return match (cont, f.brace_needs_semi()) {
                (true, _) => Act::Continue,
                (false, true) => Act::Insert,
                (false, false) => Act::End,
            };
        }
        Kind::Close => true,
        Kind::Ident => !NOT_AN_END.contains(&text),
        Kind::RawIdent | Kind::Literal | Kind::Lifetime => true,
        Kind::Punct => matches!(text, ">" | "?") || (text == "*" && f.head() == "use"),
        _ => false,
    };
    if ends && !cont && !matches!(f.head(), "yield" | "impl" | "trait") {
        Act::Insert
    } else {
        Act::Continue
    }
}

pub fn forward(s: &str, stats: &mut Stats) -> String {
    run(s, true, stats).0
}

pub fn reverse(s: &str) -> (String, Vec<(usize, usize)>) {
    run(s, false, &mut Stats::default())
}

/// Runs the line-end check for the top frame. `n` is the first code token
/// of the new line, or `None` at the end of the file.
fn check(t: &Toks, top: &mut Frame, n: Option<usize>, fwd: bool, out: &mut String, points: &mut [(usize, usize)], stats: &mut Stats) {
    if top.suppress {
        top.suppress = false;
        return;
    }
    match rule(t, top, n) {
        Act::Insert if fwd => {
            out.insert_str(top.p_out, " \\");
            stats.line_joins += 1;
        }
        Act::Insert => {
            out.insert(top.p_out, ';');
            for point in &mut points[top.p_points..] {
                point.1 += 1;
            }
            top.reset();
        }
        Act::End => top.reset(),
        Act::Continue => {}
    }
}

fn run(s: &str, fwd: bool, stats: &mut Stats) -> (String, Vec<(usize, usize)>) {
    let t = Toks::new(s);
    let mut out = String::with_capacity(s.len() + s.len() / 16);
    let mut points: Vec<(usize, usize)> = Vec::with_capacity(t.len());
    let mut stack = vec![Frame::new(Ctx::Block, false)];
    for i in 0..t.len() {
        let text = t.text(i);
        let kind = t.kind(i);
        let top = stack.last_mut().unwrap();
        let is_space = kind == Kind::Space;
        if is_space || kind == Kind::Comment || t.raw[i] {
            if (is_space && text.contains('\n')) || (kind == Kind::Comment && text.starts_with("//")) {
                top.newline = true;
            }
            points.push((t.toks[i].start, out.len()));
            out.push_str(text);
            continue;
        }
        let block = top.ctx == Ctx::Block;
        // Coming back from primer: a trailing `\` says "no statement end here".
        if !fwd && block && text == "\\" && t.line_end_after(i) {
            if out.ends_with(' ') {
                out.pop();
            }
            points.push((t.toks[i].start, out.len()));
            top.suppress = true;
            continue;
        }
        if block && top.newline {
            check(&t, top, Some(i), fwd, &mut out, &mut points, stats);
        }
        top.newline = false;
        points.push((t.toks[i].start, out.len()));

        if kind == Kind::Punct && text == ";" && block {
            let line_end = t.line_end_after(i);
            if fwd && line_end {
                let glued = i > 0 && top.p == Some(i - 1);
                if glued && rule(&t, top, t.next_code(i)) == Act::Insert {
                    stats.semis_dropped += 1;
                    top.reset();
                    continue;
                }
                stats.semis_kept += 1;
            }
            out.push_str(text);
            top.reset();
            continue;
        }
        match kind {
            Kind::Open => {
                let (ctx, use_list) = open(&t, top, i);
                top.see_open(text);
                out.push_str(text);
                stack.push(Frame::new(ctx, use_list));
            }
            Kind::Close => {
                if stack.len() > 1 {
                    stack.pop();
                }
                out.push_str(text);
                let top = stack.last_mut().unwrap();
                top.p = Some(i);
                top.p_out = out.len();
                top.p_points = points.len();
                top.newline = false;
            }
            _ => {
                top.see(&t, i);
                out.push_str(text);
                top.p = Some(i);
                top.p_out = out.len();
                top.p_points = points.len();
            }
        }
    }
    if stack.len() == 1 {
        check(&t, &mut stack[0], None, fwd, &mut out, &mut points, stats);
    }
    (out, points)
}
