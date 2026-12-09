use primer::{to_rust, to_er};

const SAMPLE: &str = r##"#![allow(dead_code)]
//! Sample: a word like then or not in a comment stays put.
use std::collections::HashMap;
use std::fs;

#[cfg(not(test))]
#[derive(Debug, Clone)]
struct Cache<'a> {
    hits: HashMap<&'a str, u32>,
    limit: usize,
}

impl<'a> Cache<'a> {
    fn bump(&mut self, key: &'a str) -> Option<u32> {
        let count = self.hits.entry(key).or_insert(0);
        *count += 1;
        if !self.hits.is_empty() && self.limit > 0 || key == "then" {
            return Some(*count);
        }
        None
    }

    fn load(path: &str) -> Result<Vec<String>, std::io::Error> {
        let text = fs::read_to_string(path)?;
        let lines = text.lines().map(|l| l.trim().to_string()).collect();
        Ok(lines)
    }
}

fn classify(n: i32, flags: &[bool]) -> &'static str {
    let any = flags.iter().any(|&f| f);
    let none = flags.is_empty().then(|| 0);
    for i in 0..flags.len() {
        let _ = &flags[i..];
    }
    let f = || 1;
    let g = move |a: &i32, (b, c): (i32, i32)| -> i32 { *a + b + c + f() };
    println!("{} {:?} {}", !any, none, g(&n, (1, 2)));
    match n {
        0 => "zero",
        1..=9 if any => "small",
        x if x < 0 => "negative",
        _ => "big",
    }
}

fn names(then: u8, or: u8) -> u8 {
    let not = vec![then; 3];
    let borrow = r#"a "raw" string with && and -> inside"#;
    let c = '&';
    let _ = (borrow, c, b'|', 'x'..='z');
    not[0] + or
}
"##;

#[test]
fn sample_round_trips_byte_for_byte() {
    let er = to_er(SAMPLE).unwrap();
    assert_eq!(to_rust(&er), SAMPLE, "primer was:\n{er}");
}

#[test]
fn sample_keeps_every_line_in_place() {
    let er = to_er(SAMPLE).unwrap();
    assert_eq!(er.lines().count(), SAMPLE.lines().count());
}

/// Checks both directions for each (rust, primer) pair.
fn both_ways(cases: &[(&str, &str)]) {
    for (rust, er) in cases {
        assert_eq!(to_er(rust).unwrap(), *er, "from rust: {rust}");
        assert_eq!(to_rust(er), *rust, "from primer: {er}");
    }
}

#[test]
fn sigils_become_words() {
    both_ways(&[
        ("fn f(a: &str, b: &mut u8) -> u8 { *b }", "fn f(a: borrow str, b: borrow mut u8) gives u8 { deref b }"),
        ("fn f() { if !a && b || c {} }", "fn f() { if not a and b or c {} }"),
        ("fn f() -> R { let x = g()?.h()?; x }", "fn f() gives R { let x = g().try.h().try; x }"),
        ("fn f() { for i in 0..n {} for j in 1..=9 {} }", "fn f() { for i in 0 until n {} for j in 1 through 9 {} }"),
        ("fn f() { v.map(|x| x + 1); spawn(move || go()); }", "fn f() { v.map(given(x) x + 1); spawn(move given() go()); }"),
        ("fn f() { match x { Some(v) => v, None => 0 } }", "fn f() { match x { Some(v) then v, None then 0 } }"),
        ("fn f() { let _ = &&x; let &y = z; }", "fn f() { let _ = borrow borrow x; let borrow y = z; }"),
        ("fn f() { assert!(a && !b, \"{}\", &c); }", "fn f() { assert!(a and not b, \"{}\", borrow c); }"),
        ("impl T { fn g(&self, f: impl Fn(&u8) -> bool) {} }", "impl T { fn g(borrow self, f: impl Fn(borrow u8) gives bool) {} }"),
    ]);
}

#[test]
fn names_that_clash_with_words_are_escaped() {
    both_ways(&[(
        "fn f(then: u8) { let or = then; x.then(|| or); Ordering::then(a, b); }",
        "fn f(r#then: u8) { let r#or = r#then; x.then(given() r#or); Ordering.then(a, b); }",
    )]);
}

#[test]
fn open_ranges_and_bit_operators_are_left_alone() {
    both_ways(&[(
        "fn f() { let a = &v[1..]; let b = x & y | z; let c = -n * 2; let d: *const u8 = p; }",
        "fn f() { let a = borrow v[1..]; let b = x & y | z; let c = -n * 2; let d: *const u8 = p; }",
    )]);
}

#[test]
fn shebang_and_attributes_pass_through() {
    let rust = "#!/usr/bin/env not-a-word then\n#![cfg(not(any(a, b)))]\nfn main() {}\n";
    both_ways(&[(rust, rust)]);
}

#[test]
fn invalid_rust_is_reported_with_a_line() {
    let err = to_er("fn main() {\n    let = ;\n}\n").unwrap_err();
    assert!(err.contains("line 2"), "{err}");
}

#[test]
fn line_end_semicolons_are_dropped_and_the_value_line_is_marked() {
    both_ways(&[
        ("fn f() -> u8 {\n    let a = 1;\n    a + 1\n}\n", "fn f() gives u8 {\n    let a = 1\n    yield a + 1\n}\n"),
        // The same last line with and without a semicolon.
        ("fn f() {\n    run();\n}\n", "fn f() {\n    run()\n}\n"),
        ("fn f() {\n    run()\n}\n", "fn f() {\n    yield run()\n}\n"),
        (
            "fn f() -> u8 {\n    if a {\n        1\n    } else {\n        g();\n        2\n    }\n}\n",
            "fn f() gives u8 {\n    if a {\n        yield 1\n    } else {\n        g()\n        yield 2\n    }\n}\n",
        ),
        // A block that is the right-hand side of a let keeps its semicolon in Rust.
        (
            "fn f() {\n    let x = if a { 1 } else { 2 };\n    let y = match x {\n        1 => 2,\n        _ => 3,\n    };\n}\n",
            "fn f() {\n    let x = if a { 1 } else { 2 }\n    let y = match x {\n        1 then 2,\n        _ then 3,\n    }\n}\n",
        ),
        // A statement that runs over several lines ends once.
        (
            "fn f() {\n    let n = v\n        .iter()\n        .count();\n    let t = a\n        + b;\n}\n",
            "fn f() {\n    let n = v\n        .iter()\n        .count()\n    let t = a\n        + b\n}\n",
        ),
        ("struct A;\nstruct B(u8);\nmod m;\nconst N: usize = 3;\n", "struct A\nstruct B(u8)\nmod m\nconst N: usize = 3\n"),
        ("trait T {\n    type Item;\n    fn get(&self) -> u8;\n}\n", "trait T {\n    type Item\n    fn get(borrow self) gives u8\n}\n"),
    ]);
}

#[test]
fn paths_use_a_dot() {
    both_ways(&[
        ("use std::io::{self, Read};\nuse super::*;\n", "use std.io.{self, Read}\nuse super.*\n"),
        (
            "use std::io;\nfn f() {\n    io::stdout().flush();\n    std::mem::swap(a, b);\n    self.x.y();\n    tokio::sync::Mutex::new(1);\n    Ordering::Less.reverse();\n    u32::MAX.min(x);\n    log::info!(\"x\");\n}\n",
            "use std.io\nfn f() {\n    io.stdout().flush()\n    std.mem.swap(a, b)\n    self.x.y()\n    tokio.sync.Mutex.new(1)\n    Ordering.Less.reverse()\n    u32.MAX.min(x)\n    log.info!(\"x\")\n}\n",
        ),
        // Where a dot would be misread, the Rust form stays or a space marks it.
        ("fn f() {\n    tokio::spawn(t);\n    None.unwrap_or(1);\n}\n", "fn f() {\n    tokio::spawn(t)\n    None .unwrap_or(1)\n}\n"),
    ]);
}

#[test]
fn generics_use_square_brackets() {
    both_ways(&[
        (
            "struct W<T>(T);\nimpl<T: Clone> W<T> {\n    fn get<U>(&self) -> Vec<U> {\n        let n = \"1\".parse::<i32>().unwrap();\n        let v = Vec::<U>::with_capacity(n as usize);\n        v\n    }\n}\n",
            "struct W[T](T)\nimpl[T: Clone] W[T] {\n    fn get[U](borrow self) gives Vec[U] {\n        let n = \"1\".parse[i32]().unwrap()\n        let v = Vec[U].with_capacity(n as usize)\n        yield v\n    }\n}\n",
        ),
        // Plain indexing is untouched. One that looks like a generic call gets a space.
        ("fn f() { let s = items[0] + grid[x][y] + TABLE[i] + table[N](1); }", "fn f() { let s = items[0] + grid[x][y] + TABLE[i] + table [N](1); }"),
        ("fn f(m: HashMap<&str, Vec<Option<u8>>>) {}", "fn f(m: HashMap[borrow str, Vec[Option[u8]]]) {}"),
    ]);
}

#[test]
fn rust_positions_map_back_to_primer() {
    let er = "use std.io\nfn f(a: borrow str) gives io.Result[u8] {\n    let m = Vec[u8].new()\n    yield Ok(a.len() as u8)\n}\n";
    let (rust, map) = primer::to_rust_mapped(er);
    assert_eq!(rust, "use std::io;\nfn f(a: &str) -> io::Result<u8> {\n    let m = Vec::<u8>::new();\n    Ok(a.len() as u8)\n}\n");
    for (in_rust, in_er) in [("&", "borrow"), ("str", "str"), ("->", "gives"), ("Result", "Result"), ("new", "new"), ("Ok", "Ok"), ("a.len", "a.len")] {
        let at = map.er_offset(rust.find(in_rust).unwrap());
        assert!(er[at..].starts_with(in_er), "{in_rust} mapped to {:?}", &er[at..]);
    }
}

#[test]
fn quoted_types_in_messages_can_be_shown_in_primer() {
    assert_eq!(primer::fragment_to_er("&mut Vec<&str>").unwrap(), "borrow mut Vec[borrow str]");
    assert_eq!(primer::fragment_to_er("!x && y").unwrap(), "not x and y");
    assert_eq!(primer::fragment_to_er("fn(&u8) -> bool").unwrap(), "fn(borrow u8) gives bool");
    assert_eq!(primer::fragment_to_er("std::io::Error").unwrap(), "std.io.Error");
    assert!(primer::fragment_to_er("&").is_none());
}

#[test]
fn lifetimes_use_a_word() {
    both_ways(&[
        (
            "struct P<'a, T: 'a> {\n    s: &'a mut T,\n    k: &'static str,\n}\nfn f(x: &'_ str) -> impl Iterator<Item = u8> + '_ {\n    x.bytes()\n}\n",
            "struct P[life a, T: life a] {\n    s: borrow life a mut T,\n    k: borrow life static str,\n}\nfn f(x: borrow life _ str) gives impl Iterator[Item = u8] + life _ {\n    yield x.bytes()\n}\n",
        ),
        (
            "fn f() {\n    'outer: for a in b {\n        loop {\n            break 'outer;\n        }\n    }\n    let c = 'x';\n}\n",
            "fn f() {\n    label outer: for a in b {\n        loop {\n            break label outer\n        }\n    }\n    let c = 'x'\n}\n",
        ),
        // Plain names called life or label are left alone.
        (
            "fn f(labels: Vec<u8>) {\n    for label in labels {\n        let life = label as u32;\n        match life {\n            1 if label > 2 => {}\n            _ => {}\n        }\n    }\n}\n",
            "fn f(labels: Vec[u8]) {\n    for label in labels {\n        let life = label as u32\n        match life {\n            1 if label > 2 then {}\n            _ then {}\n        }\n    }\n}\n",
        ),
        // In a macro, a name that would read as a lifetime is escaped.
        ("m!(label x, 'then, life);", "m!(r#label x, 'then, life)"),
    ]);
}

#[test]
fn names_rust_already_wrote_raw_survive() {
    both_ways(&[(
        "fn r#yield(r#then: u8) {\n    r#yield(r#then);\n    x.r#not();\n    let r#try = then;\n}\n",
        "fn r#yield(r#r#then: u8) {\n    r#r#yield(r#r#then)\n    x.r#not()\n    let r#try = r#then\n}\n",
    )]);
}
