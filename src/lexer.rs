//! A small Rust-compatible lexer. Primer text is lexically Rust plus a few
//! extra words, so one lexer serves both directions.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Space,
    Comment,
    Ident,
    RawIdent,
    Lifetime,
    Literal,
    Punct,
    Open,
    Close,
}

#[derive(Clone, Copy, Debug)]
pub struct Tok {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}

pub fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

pub fn is_ident_continue(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

fn char_at(src: &str, i: usize) -> Option<char> {
    src[i..].chars().next()
}

fn ident_end(src: &str, mut i: usize) -> usize {
    while let Some(c) = char_at(src, i) {
        if !is_ident_continue(c) {
            break;
        }
        i += c.len_utf8();
    }
    i
}

/// `i` points at the opening quote. Returns the index after the closing one.
fn string_end(b: &[u8], mut i: usize) -> usize {
    i += 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

/// `i` points at a `'`. Decides between a char literal and a lifetime.
fn quote(src: &str, i: usize) -> (Kind, usize) {
    let b = src.as_bytes();
    match char_at(src, i + 1) {
        None => (Kind::Punct, i + 1),
        Some('\\') => {
            let mut j = i + 2;
            if let Some(c) = char_at(src, j) {
                j += c.len_utf8();
            }
            while j < b.len() && b[j] != b'\'' {
                j += 1;
            }
            (Kind::Literal, (j + 1).min(b.len()))
        }
        Some(c) => {
            let after = i + 1 + c.len_utf8();
            if b.get(after) == Some(&b'\'') {
                (Kind::Literal, after + 1)
            } else if is_ident_start(c) {
                (Kind::Lifetime, ident_end(src, i + 1))
            } else {
                (Kind::Punct, i + 1)
            }
        }
    }
}

pub fn lex(src: &str) -> Vec<Tok> {
    let b = src.as_bytes();
    let len = b.len();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < len {
        let start = i;
        let c = char_at(src, i).unwrap();
        let kind;
        if c.is_whitespace() {
            while let Some(c) = char_at(src, i) {
                if !c.is_whitespace() {
                    break;
                }
                i += c.len_utf8();
            }
            kind = Kind::Space;
        } else if c == '/' && b.get(i + 1) == Some(&b'/') {
            while i < len && b[i] != b'\n' {
                i += 1;
            }
            kind = Kind::Comment;
        } else if c == '/' && b.get(i + 1) == Some(&b'*') {
            let mut depth = 1;
            i += 2;
            while i < len && depth > 0 {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            i = i.min(len);
            kind = Kind::Comment;
        } else if c == '"' {
            i = string_end(b, i);
            kind = Kind::Literal;
        } else if c == '\'' {
            let (k, e) = quote(src, i);
            kind = k;
            i = e;
        } else if c.is_ascii_digit() {
            while i < len && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            if i + 1 < len && b[i] == b'.' && b[i + 1].is_ascii_digit() {
                i += 1;
                while i < len && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
            }
            kind = Kind::Literal;
        } else if is_ident_start(c) {
            let end = ident_end(src, i);
            let word = &src[i..end];
            let next = b.get(end).copied();
            if matches!(word, "b" | "c") && next == Some(b'"') {
                i = string_end(b, end);
                kind = Kind::Literal;
            } else if word == "b" && next == Some(b'\'') {
                let mut j = end + 1;
                if b.get(j) == Some(&b'\\') {
                    j += 2;
                } else {
                    j += 1;
                }
                while j < len && b[j] != b'\'' {
                    j += 1;
                }
                i = (j + 1).min(len);
                kind = Kind::Literal;
            } else if matches!(word, "r" | "br" | "cr") && matches!(next, Some(b'"' | b'#')) {
                let mut n = 0;
                while b.get(end + n) == Some(&b'#') {
                    n += 1;
                }
                if b.get(end + n) == Some(&b'"') {
                    let mut j = end + n + 1;
                    loop {
                        if j >= len {
                            break;
                        }
                        if b[j] == b'"' && (0..n).all(|k| b.get(j + 1 + k) == Some(&b'#')) {
                            j += 1 + n;
                            break;
                        }
                        j += 1;
                    }
                    i = j.min(len);
                    kind = Kind::Literal;
                } else if word == "r"
                    && n == 1
                    && char_at(src, end + 1).is_some_and(is_ident_start)
                {
                    i = ident_end(src, end + 1);
                    kind = Kind::RawIdent;
                } else {
                    i = end;
                    kind = Kind::Ident;
                }
            } else {
                i = end;
                kind = Kind::Ident;
            }
        } else {
            match c {
                '(' | '[' | '{' => {
                    i += 1;
                    kind = Kind::Open;
                }
                ')' | ']' | '}' => {
                    i += 1;
                    kind = Kind::Close;
                }
                ':' if b.get(i + 1) == Some(&b':') => {
                    i += 2;
                    kind = Kind::Punct;
                }
                '.' if b.get(i + 1) == Some(&b'.') => {
                    i += 2;
                    if matches!(b.get(i), Some(b'=' | b'.')) {
                        i += 1;
                    }
                    kind = Kind::Punct;
                }
                _ => {
                    i += c.len_utf8();
                    kind = Kind::Punct;
                }
            }
        }
        toks.push(Tok { kind, start, end: i });
    }
    toks
}

/// Marks the tokens that sit inside `#[...]` or `#![...]`. Those are copied
/// through untouched in both directions, so `cfg(not(...))` stays as written.
pub fn attribute_flags(src: &str, toks: &[Tok]) -> Vec<bool> {
    let text = |t: &Tok| &src[t.start..t.end];
    let sig = |mut j: usize| {
        while j < toks.len() && matches!(toks[j].kind, Kind::Space | Kind::Comment) {
            j += 1;
        }
        j
    };
    let mut raw = vec![false; toks.len()];
    let mut i = 0;
    while i < toks.len() {
        if toks[i].kind == Kind::Punct && text(&toks[i]) == "#" {
            let mut j = sig(i + 1);
            if j < toks.len() && text(&toks[j]) == "!" {
                j = sig(j + 1);
            }
            if j < toks.len() && toks[j].kind == Kind::Open && text(&toks[j]) == "[" {
                let mut depth = 0usize;
                let mut k = j;
                while k < toks.len() {
                    match toks[k].kind {
                        Kind::Open => depth += 1,
                        Kind::Close => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    k += 1;
                }
                let stop = k.min(toks.len() - 1);
                for flag in &mut raw[i..=stop] {
                    *flag = true;
                }
                i = stop + 1;
                continue;
            }
        }
        i += 1;
    }
    raw
}

/// A lexed source with the helpers the conversion stages share.
pub struct Toks<'s> {
    pub src: &'s str,
    pub toks: Vec<Tok>,
    /// True for tokens inside an attribute. Those are never changed.
    pub raw: Vec<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Case {
    /// `Vec`, `T`: a type, trait or enum variant by convention.
    Camel,
    /// `MAX_LEN`: a constant by convention.
    Caps,
    /// `count`, `std`: a value, function or module.
    Lower,
}

pub fn case(name: &str) -> Case {
    let n = name.trim_start_matches('_');
    match n.chars().next() {
        Some(c) if c.is_uppercase() => {
            if n.chars().count() == 1 || n.chars().any(|c| c.is_lowercase()) {
                Case::Camel
            } else {
                Case::Caps
            }
        }
        _ => Case::Lower,
    }
}

pub fn is_primitive(name: &str) -> bool {
    matches!(
        name,
        "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128"
            | "isize" | "f32" | "f64" | "bool" | "char" | "str"
    )
}

impl<'s> Toks<'s> {
    pub fn new(src: &'s str) -> Self {
        let toks = lex(src);
        let raw = attribute_flags(src, &toks);
        Toks { src, toks, raw }
    }

    pub fn len(&self) -> usize {
        self.toks.len()
    }

    pub fn text(&self, i: usize) -> &'s str {
        &self.src[self.toks[i].start..self.toks[i].end]
    }

    pub fn kind(&self, i: usize) -> Kind {
        self.toks[i].kind
    }

    pub fn is_sig(&self, i: usize) -> bool {
        !matches!(self.toks[i].kind, Kind::Space | Kind::Comment)
    }

    pub fn prev_sig(&self, i: usize) -> Option<usize> {
        (0..i).rev().find(|&j| self.is_sig(j))
    }

    pub fn next_sig(&self, i: usize) -> Option<usize> {
        (i + 1..self.len()).find(|&j| self.is_sig(j))
    }

    /// The next token that is code: not space, comment or attribute.
    pub fn next_code(&self, i: usize) -> Option<usize> {
        (i + 1..self.len()).find(|&j| self.is_sig(j) && !self.raw[j])
    }

    pub fn is_name(&self, i: usize) -> bool {
        matches!(self.toks[i].kind, Kind::Ident | Kind::RawIdent) && !self.raw[i]
    }

    /// The name of an identifier token, without any `r#`.
    pub fn name(&self, i: usize) -> Option<&'s str> {
        match self.toks[i].kind {
            Kind::Ident => Some(self.text(i)),
            Kind::RawIdent => Some(&self.text(i)[2..]),
            _ => None,
        }
    }

    /// Whitespace made only of spaces, so on the same line.
    pub fn spaces(&self, i: usize) -> bool {
        self.toks[i].kind == Kind::Space && self.text(i).bytes().all(|b| b == b' ')
    }

    /// True if nothing but spaces and comments follow token `i` on its line.
    pub fn line_end_after(&self, i: usize) -> bool {
        for j in i + 1..self.len() {
            match self.toks[j].kind {
                Kind::Space if self.text(j).contains('\n') => return true,
                Kind::Space => {}
                Kind::Comment if self.text(j).starts_with("//") => return true,
                Kind::Comment => {}
                _ => return false,
            }
        }
        true
    }

    /// For every opening bracket, the index of the one that closes it.
    pub fn matching(&self) -> Vec<Option<usize>> {
        let mut close = vec![None; self.len()];
        let mut stack = Vec::new();
        for i in 0..self.len() {
            match self.toks[i].kind {
                Kind::Open => stack.push(i),
                Kind::Close => {
                    if let Some(open) = stack.pop() {
                        close[open] = Some(i);
                    }
                }
                _ => {}
            }
        }
        close
    }
}

/// Applies non-overlapping `(start, end, replacement)` edits to `src`.
pub fn apply(src: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    edits.sort();
    edits.dedup();
    let mut out = String::with_capacity(src.len() + src.len() / 8);
    let mut at = 0;
    for (start, end, text) in &edits {
        if *start < at {
            continue;
        }
        out.push_str(&src[at..*start]);
        out.push_str(text);
        at = *end;
    }
    out.push_str(&src[at..]);
    out
}
