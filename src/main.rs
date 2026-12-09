mod errors;

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use primer::{same_tokens, to_rust, to_er, to_er_stats, Stats};

const HELP: &str = "\
primer: Rust with words instead of symbols. Converts both ways without loss.

  primer read <file.rs>         show a Rust file as primer (use - for stdin)
  primer to-er <path>...        write a .er file next to each .rs file
  primer to-rust <path>...      write a .rs file next to each .er file
  primer fmt [path]...          tidy .er files into the one standard layout
  primer cargo <args>...        fmt and to-rust this folder, then cargo <args>,
                                with compiler errors shown in primer
  primer verify <path>...       check that .rs files survive the round trip

A path can be a file or a folder. Folders are walked; target and .git are skipped.
A newer, different output file is never replaced unless you add --overwrite.

  Rust               primer
  &x  &mut x         borrow x   borrow mut x
  *x                 deref x
  !x                 not x
  a && b             a and b
  a || b             a or b
  fn f() -> T        fn f() gives T
  pat => expr        pat then expr
  expr?              expr.try
  a..b               a until b
  a..=b              a through b
  |x, y| expr        given(x, y) expr
  std::fs::read      std.fs.read
  Vec<T>             Vec[T]
  parse::<i32>()     parse[i32]()
  &'a str            borrow life a str
  'outer: loop       label outer: loop    also break label outer
  let a = 1;         let a = 1            no ; at the end of a line
  last line, no ;    yield x              the value a block hands back

Everything else is plain Rust, and Rust spellings are always accepted.

Where the short form could be misread, primer keeps the Rust form:
  tokio::spawn(t)    :: stays after a lower-case name primer cannot tell
                     from a variable. std, crate, super, types and names
                     you brought in with use all take a dot.
  None .unwrap()     a space before the dot: a method call on a value whose
                     name looks like a type.
  table [N](1)       a space before the bracket: indexing that looks like a
                     generic call.
  a \\                a statement that carries on where a line would end it.
  r#then             a Rust name that is also a primer word.
  'then              a lifetime named after a keyword or primer word.
Inside name! { ... } macro blocks, semicolons stay.
";

fn walk(path: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let Ok(entries) = fs::read_dir(path) else { return };
        let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if p.is_dir() && matches!(name, "target" | ".git" | "node_modules") {
                continue;
            }
            walk(&p, ext, out);
        }
    } else if path.extension().and_then(|e| e.to_str()) == Some(ext) {
        out.push(path.to_path_buf());
    }
}

fn collect(paths: &[String], ext: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in paths {
        let path = Path::new(p);
        if !path.exists() {
            eprintln!("primer: no such path: {p}");
        } else if path.is_file() {
            out.push(path.to_path_buf());
        } else {
            walk(path, ext, &mut out);
        }
    }
    out
}

/// Converts each source file to its sibling. Returns the number of problems.
fn convert(paths: &[String], from: &str, to: &str, overwrite: bool) -> usize {
    let mut problems = 0;
    let mut written = 0;
    let mut unchanged = 0;
    for src in collect(paths, from) {
        let dst = src.with_extension(to);
        let text = match fs::read_to_string(&src) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("primer: {}: {e}", src.display());
                problems += 1;
                continue;
            }
        };
        let result = if to == "er" { to_er(&text) } else { Ok(to_rust(&text)) };
        let new = match result {
            Ok(n) => n,
            Err(e) => {
                eprintln!("primer: {}: {e}", src.display());
                problems += 1;
                continue;
            }
        };
        if let Ok(old) = fs::read_to_string(&dst) {
            if old == new {
                unchanged += 1;
                continue;
            }
            let time = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
            if !overwrite && time(&dst) > time(&src) {
                eprintln!(
                    "primer: kept {}: it is newer than {} and differs. Add --overwrite to replace it.",
                    dst.display(),
                    src.display()
                );
                problems += 1;
                continue;
            }
        }
        match fs::write(&dst, new) {
            Ok(()) => written += 1,
            Err(e) => {
                eprintln!("primer: {}: {e}", dst.display());
                problems += 1;
            }
        }
    }
    eprintln!("primer: wrote {written} .{to} file(s), {unchanged} already up to date, {problems} problem(s)");
    problems
}

/// The edition named in the nearest Cargo.toml above `file`.
fn edition(file: &Path) -> String {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if let Ok(toml) = fs::read_to_string(d.join("Cargo.toml")) {
            for line in toml.lines() {
                let line = line.trim();
                if line.starts_with("edition") {
                    if let Some(year) = line.split('"').nth(1) {
                        return year.to_string();
                    }
                }
            }
        }
        dir = d.parent();
    }
    "2021".to_string()
}

/// Runs rustfmt over Rust text. `None` means it could not be formatted,
/// which is normal while a file has a syntax error.
fn rustfmt(rust: &str, edition: &str) -> Option<String> {
    let mut cmd = Command::new("rustfmt");
    cmd.args(["--edition", edition, "--emit", "stdout"]);
    let own_config = Path::new("rustfmt.toml").exists() || Path::new(".rustfmt.toml").exists();
    if !own_config {
        cmd.args(["--config", "max_width=80,chain_width=40,single_line_if_else_max_width=0"]);
    }
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    child.stdin.take()?.write_all(rust.as_bytes()).ok()?;
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

/// Brings each .er file and its .rs file into step, tidying the layout on
/// the way when `format` is set. Returns the number of problems.
fn sync(paths: &[String], format: bool, overwrite: bool) -> usize {
    let (mut problems, mut tidied, mut written) = (0, 0, 0);
    for er_path in collect(paths, "er") {
        let rs_path = er_path.with_extension("rs");
        let er = match fs::read_to_string(&er_path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("primer: {}: {e}", er_path.display());
                problems += 1;
                continue;
            }
        };
        let plain = to_rust(&er);
        let mut rust = plain.clone();
        let mut new_er = None;
        if format {
            let tidy = rustfmt(&plain, &edition(&er_path));
            if let Some((tidy, back)) = tidy.and_then(|f| to_er(&f).ok().map(|t| (f, t))) {
                // Only accept the tidy version if it converts back exactly.
                if to_rust(&back) == tidy {
                    if back != er {
                        new_er = Some(back);
                    }
                    rust = tidy;
                }
            }
        }
        if let Ok(old) = fs::read_to_string(&rs_path) {
            let time = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
            if old != rust && old != plain && !overwrite && time(&rs_path) > time(&er_path) {
                eprintln!(
                    "primer: kept {}: it is newer than {} and differs. Run primer to-er --overwrite or primer to-rust --overwrite to pick one.",
                    rs_path.display(),
                    er_path.display()
                );
                problems += 1;
                continue;
            }
            if old == rust && new_er.is_none() {
                continue;
            }
        }
        if let Some(t) = new_er {
            if let Err(e) = fs::write(&er_path, t) {
                eprintln!("primer: {}: {e}", er_path.display());
                problems += 1;
                continue;
            }
            tidied += 1;
        }
        match fs::write(&rs_path, rust) {
            Ok(()) => written += 1,
            Err(e) => {
                eprintln!("primer: {}: {e}", rs_path.display());
                problems += 1;
            }
        }
    }
    if tidied + written + problems > 0 {
        eprintln!("primer: tidied {tidied} .er file(s), wrote {written} .rs file(s), {problems} problem(s)");
    }
    problems
}

fn verify(paths: &[String]) -> usize {
    let (mut exact, mut spacing, mut skipped, mut failed) = (0, 0, 0, 0);
    let mut total = Stats::default();
    for src in collect(paths, "rs") {
        let Ok(text) = fs::read_to_string(&src) else {
            skipped += 1;
            continue;
        };
        let Ok((er, stats)) = to_er_stats(&text) else {
            skipped += 1;
            continue;
        };
        total.add(&stats);
        let back = to_rust(&er);
        if back == text {
            exact += 1;
        } else if same_tokens(&back, &text) {
            spacing += 1;
        } else {
            failed += 1;
            println!("FAILED {}", src.display());
        }
    }
    println!("identical: {exact}");
    println!("same code, spacing differs: {spacing}");
    println!("skipped (not valid Rust, or unreadable): {skipped}");
    println!("failed: {failed}");
    let share = |done: usize, kept: usize| 100.0 * done as f64 / (done + kept).max(1) as f64;
    println!(
        "paths: {:.1}% written with a dot ({} kept as ::, {} real dots needed a space)",
        share(total.paths_dotted, total.paths_kept),
        total.paths_kept,
        total.dot_escapes
    );
    println!(
        "generics: {:.1}% written with [ ] ({} kept as < >, {} real brackets needed a space)",
        share(total.generics_bracketed, total.generics_kept),
        total.generics_kept,
        total.bracket_escapes
    );
    println!(
        "line-end semicolons: {:.1}% dropped ({} kept, {} lines needed a \\)",
        share(total.semis_dropped, total.semis_kept),
        total.semis_kept,
        total.line_joins
    );
    println!(
        "lifetimes: {:.1}% written as a word ({} kept as 'name, {} plain names needed r#)",
        share(total.lifetimes_worded, total.lifetimes_kept),
        total.lifetimes_kept,
        total.life_escapes
    );
    failed
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().cloned() else {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    };
    args.remove(0);
    let problems = match cmd.as_str() {
        "read" => {
            let Some(path) = args.first() else {
                eprintln!("primer: read needs a file");
                return ExitCode::from(2);
            };
            let text = if path == "-" {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s).map(|_| s)
            } else {
                fs::read_to_string(path)
            };
            match text.map_err(|e| e.to_string()).and_then(|t| to_er(&t)) {
                Ok(er) => {
                    print!("{er}");
                    0
                }
                Err(e) => {
                    eprintln!("primer: {path}: {e}");
                    1
                }
            }
        }
        "to-er" | "to-rust" => {
            let overwrite = args.iter().any(|a| a == "--overwrite");
            args.retain(|a| a != "--overwrite");
            if args.is_empty() {
                eprintln!("primer: {cmd} needs a file or folder");
                return ExitCode::from(2);
            }
            if cmd == "to-er" {
                convert(&args, "rs", "er", overwrite)
            } else {
                convert(&args, "er", "rs", overwrite)
            }
        }
        "fmt" => {
            let overwrite = args.iter().any(|a| a == "--overwrite");
            args.retain(|a| a != "--overwrite");
            if args.is_empty() {
                args.push(".".to_string());
            }
            sync(&args, true, overwrite)
        }
        "cargo" => {
            if sync(&[".".to_string()], true, false) > 0 {
                eprintln!("primer: cargo was not run");
                return ExitCode::FAILURE;
            }
            return errors::run_cargo(&args);
        }
        "verify" => verify(&args),
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            0
        }
        other => {
            eprintln!("primer: unknown command {other}. Try: primer help");
            return ExitCode::from(2);
        }
    };
    if problems == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
