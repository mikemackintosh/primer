<p align="center">
  <img src="assets/banner.svg" alt="primer: Rust, in words" width="100%">
</p>

<p align="center">
  <a href="https://github.com/mikemackintosh/primer/releases/latest"><img alt="release" src="https://img.shields.io/github/v/release/mikemackintosh/primer?style=for-the-badge&color=ff6a2b&labelColor=1b0f0a"></a>
  <img alt="round trip: byte for byte" src="https://img.shields.io/badge/round%20trip-byte%20for%20byte-ff3d81?style=for-the-badge&labelColor=1b0f0a">
  <img alt="needs Rust 1.71 or newer" src="https://img.shields.io/badge/rust-1.71%2B-ffb347?style=for-the-badge&labelColor=1b0f0a">
</p>

<h3 align="center">Rust is full of tiny symbols. Primer swaps them for words.</h3>

<p align="center">
  Same code. Same compiler. Same speed.<br>
  You just read <code>borrow</code> where Rust writes <code>&amp;</code>.
</p>

---

## 🔥 Why

Rust packs a lot of meaning into marks like `&`, `*`, `'a`, `::`, `->`, `=>` and `?`.

They are small. They sit close together. For a dyslexic reader they blur.

Primer is a second way to **look at** Rust. It is not a new language.

- 🟠 **Words, not sigils.** `&mut x` reads `borrow mut x`.
- 🟠 **Nothing is lost.** Any Rust file turns into primer and back, byte for byte.
- 🟠 **Still Rust underneath.** The real compiler builds it. Your team keeps their `.rs` files.

## 👀 See it

**Rust**

```rust
fn top(&self) -> Option<(&'a str, u32)> {
    let best = self.counts.iter().max_by_key(|(_, n)| **n)?;
    if !best.0.is_empty() && *best.1 > 1 {
        return Some((*best.0, *best.1));
    }
    None
}
```

**Primer**

```rust
fn top(borrow self) gives Option[(borrow life a str, u32)] {
    let best = self.counts.iter().max_by_key(given((_, n)) deref deref n).try
    if not best.0.is_empty() and deref best.1 > 1 {
        return Some((deref best.0, deref best.1))
    }
    yield None
}
```

Read the second one out loud. That is the point.

## 🚀 Get it

**Apple Silicon Mac:** download `primer` from the [latest release](https://github.com/mikemackintosh/primer/releases/latest).

**Anything else with Rust installed:**

```bash
cargo install --git https://github.com/mikemackintosh/primer
```

## ⚡ Use it

**Just read a Rust file.** Nothing is written to disk.

```bash
primer read src/main.rs
```

**Work in primer.** Make `.er` files next to your `.rs` files, edit those, and build.

```bash
primer to-er src        # main.rs  ->  main.er
primer cargo run        # turns .er back into .rs, then runs cargo
```

`primer cargo` works with `build`, `check`, `run` and `test`.

Compiler errors point at your `.er` file, in primer words:

```text
error[E0308]: mismatched types
  at src/main.er:28:18
   28 |     let n: u32 = best
      |            --- expected due to this
      |                  ^^^^ expected `u32`, found `borrow str`
```

## 📖 The whole language, on one page

| Rust | Primer | Say it as |
|---|---|---|
| `&x` `&mut x` | `borrow x` `borrow mut x` | borrow x |
| `*x` | `deref x` | the thing x points at |
| `!x` | `not x` | not x |
| `a && b` | `a and b` | a and b |
| `a \|\| b` | `a or b` | a or b |
| `fn f() -> T` | `fn f() gives T` | f gives a T |
| `pat => expr` | `pat then expr` | if it matches, then |
| `expr?` | `expr.try` | try it, hand back the error |
| `a..b` | `a until b` | from a, stopping before b |
| `a..=b` | `a through b` | from a, including b |
| `\|x, y\| expr` | `given(x, y) expr` | given x and y |
| `std::fs::read` | `std.fs.read` | dots, like Go |
| `Vec<T>` | `Vec[T]` | a Vec of T |
| `parse::<i32>()` | `parse[i32]()` | parse as i32 |
| `&'a str` | `borrow life a str` | borrowed for lifetime a |
| `'outer: loop` | `label outer: loop` | a loop named outer |
| `let a = 1;` | `let a = 1` | no semicolon at the end of a line |
| last line, no `;` | `yield x` | the value this block hands back |

Everything else is plain Rust.

## 🛡️ The promise

> Turn any Rust file into primer, turn it back, and you get the **exact same file**.

Comments, spacing and line numbers all survive. That makes primer safe to use on a shared project.

It was checked on **5,848 real files**: 97 popular crates plus the Rust standard library.

| Result | Files |
|---|---|
| Came back byte for byte | 5,847 |
| Came back with one extra space, same code | 1 |
| Came back wrong | 0 |

Check your own code the same way:

```bash
primer verify path/to/project
```

## 🎨 Colours in VS Code

```bash
cp -R editors/vscode ~/.vscode/extensions/primer.primer-0.1.0
```

Restart VS Code. Primer words get their own colour, so `borrow` and `gives` stand out from names and types.

## 🧱 Good to know

Where a short form could be misread, primer keeps the Rust form.

- **`tokio::spawn(t)` keeps its `::`.** Primer cannot tell a lower-case crate name from a variable. `std`, `crate`, type names and anything you brought in with `use` all take a dot.
- **`None .unwrap()` has a space before the dot.** It marks a method call on something that looks like a type.
- **Inside `name! { ... }` macro blocks, semicolons stay.**
- **A Rust name that is also a primer word is written `r#then`.**

`primer help` lists every rule.

## 🧪 How it works

Five small steps, each one undone exactly on the way back.

```text
main.rs
   |  1. symbols become words        &  ->  =>  ?
   |  2. generics use [ ]            Vec<T>      ->  Vec[T]
   |  3. paths use a dot             a::b        ->  a.b
   |  4. line-end semicolons go      let a = 1;  ->  let a = 1
   |  5. lifetimes become words      'a          ->  life a
   v
main.er
```

Each step only changes a spot when it can prove the way back gives the same text. If it cannot, it leaves the Rust form alone.

---

<p align="center">
  <b>primer</b> · a coat over Rust, so more people can read it.
</p>
