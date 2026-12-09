//! Primer: a word-based skin for Rust.
//!
//! `to_er` parses real Rust and swaps the hard-to-see sigils for words.
//! `to_rust` swaps the words back. Nothing else in the file is touched, so
//! comments, layout and line numbers survive in both directions.

pub mod generics;
pub mod lexer;
pub mod lifetimes;
pub mod paths;
pub mod semis;

use lexer::{attribute_flags, is_ident_continue, lex, Kind};
use proc_macro2::Span;

/// Counts of what a conversion to primer did and what it had to leave as Rust.
#[derive(Default, Debug, Clone, Copy)]
pub struct Stats {
    pub paths_dotted: usize,
    pub paths_kept: usize,
    pub dot_escapes: usize,
    pub generics_bracketed: usize,
    pub generics_kept: usize,
    pub bracket_escapes: usize,
    pub semis_dropped: usize,
    pub semis_kept: usize,
    pub line_joins: usize,
    pub lifetimes_worded: usize,
    pub lifetimes_kept: usize,
    pub life_escapes: usize,
}

impl Stats {
    pub fn add(&mut self, o: &Stats) {
        self.paths_dotted += o.paths_dotted;
        self.paths_kept += o.paths_kept;
        self.dot_escapes += o.dot_escapes;
        self.generics_bracketed += o.generics_bracketed;
        self.generics_kept += o.generics_kept;
        self.bracket_escapes += o.bracket_escapes;
        self.semis_dropped += o.semis_dropped;
        self.semis_kept += o.semis_kept;
        self.line_joins += o.line_joins;
        self.lifetimes_worded += o.lifetimes_worded;
        self.lifetimes_kept += o.lifetimes_kept;
        self.life_escapes += o.life_escapes;
    }
}
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

/// Words primer adds on top of Rust. `try` is also used (as `.try`) but it can
/// never follow a dot in Rust, so it needs no escaping.
pub const WORDS: &[&str] = &[
    "borrow", "deref", "not", "and", "or", "gives", "then", "until", "through", "given", "yield",
];

/// After these tokens a word is always a plain name: `x.then(..)`,
/// `Option::or`, `fn borrow(..)`, `$then:expr`.
fn name_position(prev: Option<&str>) -> bool {
    matches!(prev, Some("." | "::" | "fn" | "$"))
}

/// Splits off a byte-order mark and a `#!` shebang line, which neither
/// direction may touch.
fn split_head(src: &str) -> (&str, &str) {
    let mut at = 0;
    if src.starts_with('\u{feff}') {
        at = '\u{feff}'.len_utf8();
    }
    let rest = &src[at..];
    if rest.starts_with("#!") && !rest[2..].trim_start().starts_with('[') {
        at += rest.find('\n').unwrap_or(rest.len());
    }
    src.split_at(at)
}

struct Skin<'s> {
    src: &'s str,
    edits: Vec<(usize, usize, String)>,
    /// Generic lists the parser found: (is the `::<` form, offset of `<`, offset of `>`).
    generics: Vec<(bool, usize, usize)>,
}

impl Skin<'_> {
    /// Records a replacement, but only if the source really has `expect` at
    /// that span. A span that points anywhere else is ignored.
    fn range(&self, span: Span, expect: &str) -> Option<(usize, usize)> {
        let r = span.byte_range();
        (self.src.get(r.clone()) == Some(expect)).then_some((r.start, r.end))
    }

    fn swap(&mut self, span: Span, expect: &str, with: &str) {
        if let Some((s, e)) = self.range(span, expect) {
            self.edits.push((s, e, with.to_string()));
        }
    }

    /// `&x` becomes `borrow x`. Always adds one space after the word.
    fn prefix(&mut self, span: Span, expect: &str, word: &str) {
        if let Some((s, e)) = self.range(span, expect) {
            let glued = self.src[..s].chars().next_back().is_some_and(is_ident_continue);
            let lead = if glued { " " } else { "" };
            self.edits.push((s, e, format!("{lead}{word} ")));
        }
    }

    /// `a && b` becomes `a and b`. Adds a space only where one is missing.
    fn infix(&mut self, span: Span, expect: &str, word: &str) {
        if let Some((s, e)) = self.range(span, expect) {
            let before = self.src[..s].chars().next_back().is_some_and(|c| !c.is_whitespace());
            let after = self.src[e..].chars().next().is_some_and(|c| !c.is_whitespace());
            let (a, b) = (if before { " " } else { "" }, if after { " " } else { "" });
            self.edits.push((s, e, format!("{a}{word}{b}")));
        }
    }

    /// `0..n` becomes `0 until n`. Always adds one space on each side.
    fn spaced(&mut self, span: Span, expect: &str, word: &str) {
        if let Some((s, e)) = self.range(span, expect) {
            self.edits.push((s, e, format!(" {word} ")));
        }
    }
}

impl Skin<'_> {
    fn mark_yield(&mut self, span: Span) {
        let at = span.byte_range().start;
        if span.byte_range().end > at {
            self.edits.push((at, at, "yield ".to_string()));
        }
    }

    /// The last line of a block, written with no `;`: its value is the
    /// block's value. Blocks that end in another block need no mark.
    fn tail(&mut self, e: &syn::Expr) {
        use syn::Expr::*;
        match e {
            If(_) | Match(_) | Block(_) | Unsafe(_) | Loop(_) | While(_) | ForLoop(_) | Async(_) | Const(_)
            | TryBlock(_) => {}
            _ => self.mark_yield(e.span()),
        }
    }

    fn generic(&mut self, turbo: Option<Span>, lt: Span, gt: Span) {
        let (Some(lt), Some(gt)) = (self.range(lt, "<"), self.range(gt, ">")) else { return };
        match turbo {
            Some(colons) if self.range(colons, "::").is_some() => self.generics.push((true, lt.0, gt.0)),
            Some(_) => {}
            None => self.generics.push((false, lt.0, gt.0)),
        }
    }
}

impl<'ast> Visit<'ast> for Skin<'_> {
    fn visit_angle_bracketed_generic_arguments(&mut self, n: &'ast syn::AngleBracketedGenericArguments) {
        self.generic(n.colon2_token.map(|c| c.span()), n.lt_token.span(), n.gt_token.span());
        visit::visit_angle_bracketed_generic_arguments(self, n);
    }

    fn visit_generics(&mut self, n: &'ast syn::Generics) {
        if let (Some(lt), Some(gt)) = (&n.lt_token, &n.gt_token) {
            self.generic(None, lt.span(), gt.span());
        }
        visit::visit_generics(self, n);
    }

    fn visit_bound_lifetimes(&mut self, n: &'ast syn::BoundLifetimes) {
        self.generic(None, n.lt_token.span(), n.gt_token.span());
        visit::visit_bound_lifetimes(self, n);
    }

    fn visit_block(&mut self, n: &'ast syn::Block) {
        // Only a block that spans lines gets the mark. In `{ a + 1 }` the
        // value is plain to see.
        let close = n.brace_token.span.close().byte_range().start;
        let own_line = |end: usize| self.src.get(end..close).is_some_and(|gap| gap.contains('\n'));
        match n.stmts.last() {
            Some(syn::Stmt::Expr(e, None)) if own_line(e.span().byte_range().end) => self.tail(e),
            Some(syn::Stmt::Macro(m)) if m.semi_token.is_none() && own_line(m.span().byte_range().end) => {
                if !matches!(m.mac.delimiter, syn::MacroDelimiter::Brace(_)) {
                    self.mark_yield(m.mac.path.span());
                }
            }
            _ => {}
        }
        visit::visit_block(self, n);
    }

    fn visit_expr_reference(&mut self, n: &'ast syn::ExprReference) {
        self.prefix(n.and_token.span(), "&", "borrow");
        visit::visit_expr_reference(self, n);
    }

    fn visit_type_reference(&mut self, n: &'ast syn::TypeReference) {
        self.prefix(n.and_token.span(), "&", "borrow");
        visit::visit_type_reference(self, n);
    }

    fn visit_pat_reference(&mut self, n: &'ast syn::PatReference) {
        self.prefix(n.and_token.span(), "&", "borrow");
        visit::visit_pat_reference(self, n);
    }

    fn visit_receiver(&mut self, n: &'ast syn::Receiver) {
        if let Some((and, _)) = &n.reference {
            self.prefix(and.span(), "&", "borrow");
        }
        visit::visit_receiver(self, n);
    }

    fn visit_expr_unary(&mut self, n: &'ast syn::ExprUnary) {
        match &n.op {
            syn::UnOp::Deref(t) => self.prefix(t.span(), "*", "deref"),
            syn::UnOp::Not(t) => self.prefix(t.span(), "!", "not"),
            _ => {}
        }
        visit::visit_expr_unary(self, n);
    }

    fn visit_expr_binary(&mut self, n: &'ast syn::ExprBinary) {
        match &n.op {
            syn::BinOp::And(t) => self.infix(t.span(), "&&", "and"),
            syn::BinOp::Or(t) => self.infix(t.span(), "||", "or"),
            _ => {}
        }
        visit::visit_expr_binary(self, n);
    }

    fn visit_return_type(&mut self, n: &'ast syn::ReturnType) {
        if let syn::ReturnType::Type(arrow, _) = n {
            self.infix(arrow.span(), "->", "gives");
        }
        visit::visit_return_type(self, n);
    }

    fn visit_arm(&mut self, n: &'ast syn::Arm) {
        self.infix(n.fat_arrow_token.span(), "=>", "then");
        visit::visit_arm(self, n);
    }

    fn visit_expr_try(&mut self, n: &'ast syn::ExprTry) {
        self.swap(n.question_token.span(), "?", ".try");
        visit::visit_expr_try(self, n);
    }

    fn visit_expr_range(&mut self, n: &'ast syn::ExprRange) {
        if n.start.is_some() && n.end.is_some() {
            match &n.limits {
                syn::RangeLimits::HalfOpen(t) => self.spaced(t.span(), "..", "until"),
                syn::RangeLimits::Closed(t) => self.spaced(t.span(), "..=", "through"),
            }
        }
        visit::visit_expr_range(self, n);
    }

    fn visit_expr_closure(&mut self, n: &'ast syn::ExprClosure) {
        let open = self.range(n.or1_token.span(), "|");
        let close = self.range(n.or2_token.span(), "|");
        if let (Some(open), Some(close)) = (open, close) {
            if open.1 <= close.0 {
                self.edits.push((open.0, open.1, "given(".to_string()));
                self.edits.push((close.0, close.1, ")".to_string()));
            }
        }
        visit::visit_expr_closure(self, n);
    }

    /// Macro arguments are raw tokens to the parser. Most real ones
    /// (`println!`, `assert!`, `vec!`) are plain expressions, so try that.
    /// If it does not parse, the body stays exactly as written.
    fn visit_macro(&mut self, n: &'ast syn::Macro) {
        if matches!(n.delimiter, syn::MacroDelimiter::Brace(_)) {
            // `cfg_thing! { fn a() {} }`: plain items or statements inside.
            let items = |input: syn::parse::ParseStream| {
                let mut items = Vec::new();
                while !input.is_empty() {
                    items.push(input.parse::<syn::Item>()?);
                }
                Ok(items)
            };
            if let Ok(items) = n.parse_body_with(items) {
                for item in &items {
                    self.visit_item(item);
                }
            } else if let Ok(stmts) = n.parse_body_with(syn::Block::parse_within) {
                for stmt in &stmts {
                    self.visit_stmt(stmt);
                }
            }
            return;
        }
        let list = Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
        if let Ok(exprs) = n.parse_body_with(list) {
            for e in &exprs {
                self.visit_expr(e);
            }
            return;
        }
        let repeat = |input: syn::parse::ParseStream| {
            let value: syn::Expr = input.parse()?;
            input.parse::<syn::Token![;]>()?;
            let count: syn::Expr = input.parse()?;
            Ok((value, count))
        };
        if let Ok((value, count)) = n.parse_body_with(repeat) {
            self.visit_expr(&value);
            self.visit_expr(&count);
        }
    }
}

/// Rust source in, primer source out. Fails only if the input is not valid Rust.
pub fn to_er(src: &str) -> Result<String, String> {
    to_er_stats(src).map(|(er, _)| er)
}

pub fn to_er_stats(src: &str) -> Result<(String, Stats), String> {
    let (head, body) = split_head(src);
    let mut stats = Stats::default();
    let er = stages(body, true, &mut stats)?;
    Ok((format!("{head}{er}"), stats))
}

fn stages(body: &str, drop_semis: bool, stats: &mut Stats) -> Result<String, String> {
    let (words, pairs) = words_forward(body)?;
    let bracketed = generics::forward(&words, &pairs, stats);
    let dotted = paths::forward(&bracketed, stats);
    let lined = if drop_semis { semis::forward(&dotted, stats) } else { dotted };
    Ok(lifetimes::forward(&lined, stats))
}

/// Stage one: swaps sigils for words, using a real Rust parse. Also returns
/// where the generic lists are in its output, for the next stage.
fn words_forward(body: &str) -> Result<(String, Vec<(bool, usize, usize)>), String> {
    let file = syn::parse_file(body).map_err(|e| {
        let at = e.span().start();
        format!("not valid Rust at line {}, column {}: {e}", at.line, at.column + 1)
    })?;
    let mut skin = Skin { src: body, edits: Vec::new(), generics: Vec::new() };
    skin.visit_file(&file);
    let Skin { mut edits, generics, .. } = skin;
    drop(file);
    proc_macro2::extra::invalidate_current_thread_spans();

    // A Rust name that happens to be a primer word is written `r#word`.
    let toks = lex(body);
    let raw = attribute_flags(body, &toks);
    let mut prev: Option<&str> = None;
    for (i, t) in toks.iter().enumerate() {
        if matches!(t.kind, Kind::Space | Kind::Comment) {
            continue;
        }
        let text = &body[t.start..t.end];
        if !raw[i] && t.kind == Kind::Ident && WORDS.contains(&text) && !name_position(prev) {
            edits.push((t.start, t.end, format!("r#{text}")));
        }
        // A name Rust already wrote as `r#word` gets a second `r#`, so it is
        // not taken for the escape above.
        if !raw[i] && t.kind == Kind::RawIdent && WORDS.contains(&&text[2..]) && !name_position(prev) {
            edits.push((t.start, t.start, "r#".to_string()));
        }
        prev = Some(text);
    }
    edits.sort();
    edits.dedup();

    // Move the generic positions from Rust offsets to offsets in the output.
    let mut grown: Vec<(usize, isize)> = Vec::with_capacity(edits.len());
    let mut total = 0isize;
    for (start, end, text) in &edits {
        total += text.len() as isize - (*end - *start) as isize;
        grown.push((*end, total));
    }
    let shift = |pos: usize| {
        let i = grown.partition_point(|g| g.0 <= pos);
        (pos as isize + if i == 0 { 0 } else { grown[i - 1].1 }) as usize
    };
    let pairs = generics.iter().map(|&(turbo, lt, gt)| (turbo, shift(lt), shift(gt))).collect();
    Ok((lexer::apply(body, edits), pairs))
}

/// Primer source in, Rust source out. Purely word-for-symbol, so it never
/// fails. Anything that is already Rust passes straight through.
pub fn to_rust(src: &str) -> String {
    to_rust_mapped(src).0
}

/// One stage's record of where each piece of its output came from.
struct StageMap {
    /// (input offset, output offset) at the start of every token.
    points: Vec<(usize, usize)>,
    in_len: usize,
}

impl StageMap {
    fn to_input(&self, out_offset: usize) -> usize {
        let i = self.points.partition_point(|p| p.1 <= out_offset);
        if i == 0 {
            return out_offset.min(self.in_len);
        }
        let (input, output) = self.points[i - 1];
        let limit = self.points.get(i).map_or(self.in_len, |p| p.0);
        (input + (out_offset - output)).min(limit)
    }
}

/// Maps byte positions in generated Rust back to the primer it came from.
pub struct SourceMap {
    head: usize,
    stages: Vec<StageMap>,
}

impl SourceMap {
    pub fn er_offset(&self, rust_offset: usize) -> usize {
        let mut at = rust_offset.saturating_sub(self.head);
        for stage in self.stages.iter().rev() {
            at = stage.to_input(at);
        }
        at + self.head
    }
}

/// Like `to_rust`, and also says where each piece of the Rust came from.
pub fn to_rust_mapped(src: &str) -> (String, SourceMap) {
    let (head, body) = split_head(src);
    let (quoted, m0) = lifetimes::reverse(body);
    let (dotted, m1) = semis::reverse(&quoted);
    let (bracketed, m2) = paths::reverse(&dotted);
    let (words, m3) = generics::reverse(&bracketed);
    let mut m4 = Vec::new();
    let rust = convert(&words, Some(&mut m4));
    let stages = vec![
        StageMap { points: m0, in_len: body.len() },
        StageMap { points: m1, in_len: quoted.len() },
        StageMap { points: m2, in_len: dotted.len() },
        StageMap { points: m3, in_len: bracketed.len() },
        StageMap { points: m4, in_len: words.len() },
    ];
    (format!("{head}{rust}"), SourceMap { head: head.len(), stages })
}

/// Shows a short piece of Rust, such as a type quoted in a compiler message,
/// in primer. Returns `None` if it is not a type or an expression.
pub fn fragment_to_er(fragment: &str) -> Option<String> {
    for (pre, post) in [("type X = ", ";"), ("fn x() { let _ = ", "; }")] {
        let wrapped = format!("{pre}{fragment}{post}");
        if let Ok(er) = stages(&wrapped, false, &mut Stats::default()) {
            if let Some(inner) = er.strip_prefix(pre).and_then(|t| t.strip_suffix(post)) {
                return Some(inner.to_string());
            }
        }
    }
    None
}

/// Stage one in reverse: swaps the words back for sigils.
fn convert(body: &str, mut map: Option<&mut Vec<(usize, usize)>>) -> String {
    let head = "";
    let toks = lex(body);
    let raw = attribute_flags(body, &toks);
    let mut out = String::with_capacity(body.len());
    let mut prev: Option<&str> = None;
    let mut closures: Vec<bool> = Vec::new();
    let mut eat_space = false;
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        let text = &body[t.start..t.end];
        if let Some(points) = map.as_deref_mut() {
            let eaten = usize::from(eat_space && t.kind == Kind::Space && text.starts_with(' '));
            points.push((head.len() + t.start + eaten, out.len()));
        }
        if t.kind == Kind::Space {
            let keep = if eat_space && text.starts_with(' ') { &text[1..] } else { text };
            out.push_str(keep);
            eat_space = false;
            i += 1;
            continue;
        }
        eat_space = false;
        if t.kind == Kind::Comment {
            out.push_str(text);
            i += 1;
            continue;
        }
        if raw[i] {
            out.push_str(text);
            prev = Some(text);
            i += 1;
            continue;
        }
        let next = toks.get(i + 1).filter(|_| !raw[i + 1]).map(|n| (n.kind, &body[n.start..n.end]));
        match t.kind {
            Kind::Punct if text == "." && next == Some((Kind::Ident, "try")) => {
                out.push('?');
                prev = Some("?");
                i += 2;
                continue;
            }
            Kind::Ident if !name_position(prev) => match text {
                "borrow" => {
                    out.push('&');
                    eat_space = true;
                }
                "deref" => {
                    out.push('*');
                    eat_space = true;
                }
                "not" => {
                    out.push('!');
                    eat_space = true;
                }
                "yield" => eat_space = true,
                "and" => out.push_str("&&"),
                "or" => out.push_str("||"),
                "gives" => out.push_str("->"),
                "then" => out.push_str("=>"),
                "until" | "through" => {
                    if out.ends_with(' ') {
                        out.pop();
                    }
                    out.push_str(if text == "until" { ".." } else { "..=" });
                    eat_space = true;
                }
                "given" if next == Some((Kind::Open, "(")) => {
                    out.push('|');
                    closures.push(true);
                    prev = Some("(");
                    i += 2;
                    continue;
                }
                _ => out.push_str(text),
            },
            Kind::RawIdent
                if text == "r#r"
                    && toks.get(i + 2).is_some_and(|w| {
                        body[t.end..].starts_with('#')
                            && w.start == t.end + 1
                            && w.kind == Kind::Ident
                            && WORDS.contains(&&body[w.start..w.end])
                    }) =>
            {
                let w = &toks[i + 2];
                out.push_str("r#");
                out.push_str(&body[w.start..w.end]);
                prev = Some(&body[w.start..w.end]);
                i += 3;
                continue;
            }
            Kind::RawIdent if WORDS.contains(&&text[2..]) && !name_position(prev) => out.push_str(&text[2..]),
            Kind::Open => {
                closures.push(false);
                out.push_str(text);
            }
            Kind::Close => {
                if closures.pop() == Some(true) {
                    out.push('|');
                } else {
                    out.push_str(text);
                }
            }
            _ => out.push_str(text),
        }
        prev = Some(text);
        i += 1;
    }
    out
}

/// True when two sources are the same apart from whitespace.
pub fn same_tokens(a: &str, b: &str) -> bool {
    let sig = |s: &str| -> Vec<String> {
        lex(s)
            .iter()
            .filter(|t| t.kind != Kind::Space)
            .map(|t| s[t.start..t.end].to_string())
            .collect()
    };
    sig(a) == sig(b)
}
