//! Runs cargo and shows compiler messages against the .er source instead of
//! the generated .rs file.

use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use primer::{fragment_to_er, to_rust_mapped, to_er, SourceMap};

/// Cargo commands that compile code and accept `--message-format`.
const COMPILING: &[&str] = &["build", "b", "check", "c", "clippy", "run", "r", "test", "t", "bench"];

struct Source {
    er_path: String,
    er: String,
    rust: String,
    map: SourceMap,
}

impl Source {
    fn load(rs_path: &str) -> Option<Source> {
        let er_path = Path::new(rs_path).with_extension("er");
        let er = fs::read_to_string(&er_path).ok()?;
        let (rust, map) = to_rust_mapped(&er);
        // Positions only make sense if the .rs on disk is this exact text.
        if fs::read_to_string(rs_path).ok()? != rust {
            return None;
        }
        Some(Source { er_path: er_path.to_string_lossy().into_owned(), er, rust, map })
    }

    /// Line number (from 1) and column (from 0, in characters) in the .er.
    fn place(&self, rust_offset: usize) -> (usize, usize) {
        let at = self.map.er_offset(rust_offset);
        let line_start = self.er[..at].rfind('\n').map_or(0, |i| i + 1);
        let line = self.er[..line_start].matches('\n').count() + 1;
        (line, self.er[line_start..at].chars().count())
    }
}

fn line_text(text: &str, line: usize) -> &str {
    text.lines().nth(line - 1).unwrap_or("")
}

/// Rewrites `quoted` pieces of a compiler message into primer where possible.
fn message_to_er(msg: &str) -> String {
    let mut out = String::new();
    for (i, part) in msg.split('`').enumerate() {
        if i > 0 {
            out.push('`');
        }
        match (i % 2 == 1).then(|| fragment_to_er(part)).flatten() {
            Some(er) => out.push_str(&er),
            None => out.push_str(part),
        }
    }
    out
}

struct Mark {
    col: usize,
    len: usize,
    primary: bool,
    label: String,
}

/// Collects one marker per span, grouped by line. `None` if any span is in
/// a file that has no .er next to it.
fn marks<'a>(
    spans: &[Value],
    sources: &'a mut HashMap<String, Option<Source>>,
) -> Option<BTreeMap<(String, usize), Vec<Mark>>> {
    let mut lines: BTreeMap<(String, usize), Vec<Mark>> = BTreeMap::new();
    for span in spans {
        let file = span["file_name"].as_str()?;
        let src = sources.entry(file.to_string()).or_insert_with(|| Source::load(file)).as_ref()?;
        let (line, col) = src.place(span["byte_start"].as_u64()? as usize);
        let (end_line, end_col) = src.place(span["byte_end"].as_u64()? as usize);
        let mut label = span["label"].as_str().map(message_to_er).unwrap_or_default();
        let len = if end_line == line {
            end_col.saturating_sub(col).max(1)
        } else {
            label = format!("{label} (runs on to line {end_line})").trim().to_string();
            line_text(&src.er, line).chars().count().saturating_sub(col).max(1)
        };
        let primary = span["is_primary"].as_bool().unwrap_or(false);
        lines.entry((file.to_string(), line)).or_default().push(Mark { col, len, primary, label });
    }
    Some(lines)
}

fn draw(
    out: &mut String,
    lines: BTreeMap<(String, usize), Vec<Mark>>,
    sources: &HashMap<String, Option<Source>>,
) {
    for ((file, line), mut marks) in lines {
        let Some(Some(src)) = sources.get(&file) else { continue };
        out.push_str(&format!("{line:>5} | {}\n", line_text(&src.er, line).replace('\t', " ")));
        marks.sort_by_key(|m| m.col);
        for m in marks {
            let mark = if m.primary { "^" } else { "-" };
            let row = format!("      | {}{} {}", " ".repeat(m.col), mark.repeat(m.len), m.label);
            out.push_str(row.trim_end());
            out.push('\n');
        }
    }
}

/// Applies the compiler's suggested fix and returns the changed lines in
/// primer, or `None` if the fixed file cannot be converted.
fn suggestion(spans: &[Value], sources: &HashMap<String, Option<Source>>) -> Option<String> {
    let file = spans.first()?["file_name"].as_str()?;
    let src = sources.get(file)?.as_ref()?;
    let mut fixes = Vec::new();
    for span in spans {
        if span["file_name"].as_str()? != file {
            return None;
        }
        let start = span["byte_start"].as_u64()? as usize;
        let end = span["byte_end"].as_u64()? as usize;
        fixes.push((start, end, span["suggested_replacement"].as_str()?));
    }
    fixes.sort();
    let first = src.rust[..fixes.first()?.0].matches('\n').count() + 1;
    let mut last = src.rust[..fixes.last()?.1].matches('\n').count() + 1;
    let mut fixed = src.rust.clone();
    for (start, end, with) in fixes.iter().rev() {
        last = last + with.matches('\n').count() - src.rust.get(*start..*end)?.matches('\n').count();
        fixed.replace_range(*start..*end, with);
    }
    let er = to_er(&fixed).ok()?;
    let mut out = String::new();
    for line in first..=last {
        out.push_str(&format!("{line:>5} | {}\n", line_text(&er, line)));
    }
    Some(out)
}

fn render(msg: &Value, sources: &mut HashMap<String, Option<Source>>, color: bool) -> Option<String> {
    let spans = msg["spans"].as_array()?;
    if spans.is_empty() {
        return None;
    }
    let lines = marks(spans, sources)?;
    let level = msg["level"].as_str()?;
    let code = msg["code"]["code"].as_str().map(|c| format!("[{c}]")).unwrap_or_default();
    let paint = match (color, level) {
        (true, "error") => "\x1b[1;31m",
        (true, "warning") => "\x1b[1;33m",
        _ => "",
    };
    let reset = if paint.is_empty() { "" } else { "\x1b[0m" };
    let mut out = format!("{paint}{level}{code}{reset}: {}\n", message_to_er(msg["message"].as_str()?));
    if let Some(p) = spans.iter().find(|s| s["is_primary"].as_bool() == Some(true)) {
        let src = sources.get(p["file_name"].as_str()?)?.as_ref()?;
        let (line, col) = src.place(p["byte_start"].as_u64()? as usize);
        out.push_str(&format!("  at {}:{line}:{}\n", src.er_path, col + 1));
    }
    draw(&mut out, lines, sources);
    for child in msg["children"].as_array().into_iter().flatten() {
        let text = message_to_er(child["message"].as_str().unwrap_or(""));
        out.push_str(&format!("  {}: {text}\n", child["level"].as_str().unwrap_or("note")));
        let spans = child["spans"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        if spans.is_empty() {
            continue;
        }
        if spans.iter().all(|s| s["suggested_replacement"].is_string()) {
            match suggestion(spans, sources) {
                Some(fixed) => out.push_str(&fixed),
                None => {
                    for s in spans {
                        let with = s["suggested_replacement"].as_str().unwrap_or("");
                        out.push_str(&format!("      | {}\n", message_to_er(&format!("`{with}`"))));
                    }
                }
            }
        } else if let Some(lines) = marks(spans, sources) {
            draw(&mut out, lines, sources);
        } else {
            // Points into code that has no .er, such as the standard library.
            for s in spans {
                let file = s["file_name"].as_str().unwrap_or("?");
                out.push_str(&format!("      at {file}:{}\n", s["line_start"]));
            }
        }
    }
    Some(out)
}

pub fn run_cargo(args: &[String]) -> ExitCode {
    let sub = args.iter().position(|a| !a.starts_with('-') && !a.starts_with('+'));
    let compiles = sub.is_some_and(|i| COMPILING.contains(&args[i].as_str()));
    let own_format = args.iter().any(|a| a.starts_with("--message-format"));
    let code = |status: std::io::Result<std::process::ExitStatus>| match status {
        Ok(s) => ExitCode::from(s.code().unwrap_or(1) as u8),
        Err(e) => {
            eprintln!("primer: could not run cargo: {e}");
            ExitCode::FAILURE
        }
    };
    let (true, false, Some(sub)) = (compiles, own_format, sub) else {
        return code(Command::new("cargo").args(args).status());
    };

    let color = std::io::stderr().is_terminal();
    let format = if color { "json-diagnostic-rendered-ansi" } else { "json" };
    let mut full = args.to_vec();
    full.insert(sub + 1, format!("--message-format={format}"));
    let mut child = match Command::new("cargo").args(&full).stdout(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => return code(Err(e)),
    };
    let mut reader = BufReader::new(child.stdout.take().expect("piped stdout"));
    let mut stdout = std::io::stdout();
    let mut sources = HashMap::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line).unwrap_or(0) == 0 {
            break;
        }
        let json = line.starts_with(b"{").then(|| serde_json::from_slice::<Value>(&line).ok()).flatten();
        let Some(json) = json.filter(|j| j["reason"].is_string()) else {
            let _ = stdout.write_all(&line);
            let _ = stdout.flush();
            continue;
        };
        match json["reason"].as_str() {
            Some("compiler-message") => {
                let msg = &json["message"];
                match render(msg, &mut sources, color) {
                    Some(text) => eprintln!("{text}"),
                    None => eprint!("{}", msg["rendered"].as_str().unwrap_or("")),
                }
            }
            // The build is over. Anything after this is the program's own
            // output, so pass it straight through as it arrives.
            Some("build-finished") => break,
            _ => {}
        }
    }
    let mut buf = [0u8; 8192];
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let _ = stdout.write_all(&buf[..n]);
                let _ = stdout.flush();
            }
        }
    }
    code(child.wait())
}
