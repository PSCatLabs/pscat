//! The `ReusableStreamDecode` filter (PLRM 3.13.3, #1739), as Ghostscript
//! 10.07.1 runs it: what it checks and in what order, what it leaves on the
//! stack when it refuses, what each filter chain and each kind of source
//! gives, and how the file it makes reads, repositions and closes.
//!
//! `tests/data/reusable_cases.txt` holds the cases, written by
//! `scripts/gen_reusable_cases.py` (its docstring says how a line is built):
//! what gs printed is pinned, since CI has an older gs. The limits the filter
//! is charged against are in `tests/reusable_stream_limits.rs`.

mod common;

use pscat::Interp;

fn unesc(t: &str) -> String {
    let mut out = String::new();
    let mut chars = t.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

struct Cases {
    prologue: String,
    wraps: std::collections::HashMap<String, String>,
    data: Vec<u8>,
    cases: Vec<(String, String, String)>,
}

fn load() -> Cases {
    let path = format!(
        "{}/tests/data/reusable_cases.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let mut c = Cases {
        prologue: String::new(),
        wraps: Default::default(),
        data: Vec::new(),
        cases: Vec::new(),
    };
    for line in text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let f: Vec<&str> = line.split('\t').collect();
        if let Some(d) = f[0].strip_prefix('@') {
            assert_eq!(f.len(), 2, "bad directive: {line}");
            let value = unesc(f[1]);
            match d {
                "prologue" => c.prologue = value,
                "data" => c.data = value.into_bytes(),
                _ => {
                    let kind = d.strip_prefix("wrap ").expect("a wrap directive");
                    c.wraps.insert(kind.to_string(), value);
                }
            }
            continue;
        }
        assert_eq!(f.len(), 3, "bad line: {line}");
        c.cases.push((f[0].to_string(), unesc(f[1]), unesc(f[2])));
    }
    c
}

/// What `prog` printed under the case's wrapper, as the generator ran it.
fn run(c: &Cases, data: &std::path::Path, name: &str, prog: &str) -> String {
    let kind = name.split(' ').next().unwrap();
    // The templates are Python `format` strings: `{{` is a brace.
    let text = c.wraps[kind]
        .replace("{{", "{")
        .replace("}}", "}")
        .replace("{prologue}", &c.prologue)
        .replace("{prog}", prog)
        .replace("@DATA@", &data.display().to_string().replace('\\', "\\\\"));
    let mut it = Interp::new();
    it.capture_stdout();
    it.set_read_roots(&[data.parent().unwrap()]).unwrap();
    it.run_str(&text)
        .unwrap_or_else(|e| panic!("{name}: {}\n{}", it.error_report(&e), prog));
    String::from_utf8_lossy(it.captured_stdout()).into_owned()
}

#[test]
fn every_case_runs_as_ghostscript_runs_it() {
    let c = load();
    let dir = common::scratch_dir("reusable-stream");
    let data = dir.join("data.txt");
    std::fs::write(&data, &c.data).unwrap();
    let mut failed = Vec::new();
    for (name, prog, want) in &c.cases {
        let got = run(&c, &data, name, prog);
        if &got != want {
            failed.push(format!(
                "{name}\n  program: {}\n  gs:    {want:?}\n  pscat: {got:?}",
                prog.chars().take(300).collect::<String>()
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(c.cases.len() > 200, "only {} cases", c.cases.len());
    assert!(
        failed.is_empty(),
        "{} of {} cases differ from gs 10.07.1:\n{}",
        failed.len(),
        c.cases.len(),
        failed.join("\n")
    );
}
