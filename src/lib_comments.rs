//! Comment stripping for the `slim` build's compiled-in `lib/` (#1715).
//!
//! `build.rs` includes this file with `#[path]`, so it uses `std` only. The
//! crate compiles it for its tests (`tests/lib_comments.rs` checks that every
//! `lib/**/*.ps` lexes to the same tokens on the same lines once stripped).
//!
//! What it does to a PostScript source:
//! - The file's opening block of comment and blank lines stays as written:
//!   it carries the file's description and, where there is one, its licence.
//! - Every other comment is removed, with the spaces and tabs before it. The
//!   line break that ends a comment stays, so every token keeps its line and
//!   an error reports the same line number as the full build.
//! - A `%` inside a string, `( )` (nested, with `\` escapes, across lines),
//!   `< >` or `<~ ~>`, is data and stays.

/// `src` with its comments removed, as the module doc says.
pub fn strip_comments(src: &[u8]) -> Vec<u8> {
    // The opening block: whole lines that are blank or a comment.
    let mut head = 0;
    while head < src.len() {
        let end = src[head..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(src.len(), |i| head + i + 1);
        let line = &src[head..end];
        let first = line
            .iter()
            .find(|&&b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c'));
        match first {
            None | Some(b'%') => head = end,
            Some(_) => break,
        }
    }

    enum State {
        Code,
        Comment,
        /// Inside `( )`: the nesting depth, and whether the last byte was an
        /// unpaired `\`.
        Literal(usize, bool),
        Hex,
        Ascii85,
    }
    let mut out = Vec::with_capacity(src.len());
    out.extend_from_slice(&src[..head]);
    let mut state = State::Code;
    let mut i = head;
    while i < src.len() {
        let b = src[i];
        state = match state {
            State::Comment => {
                // The lexer's `skip_comment`: only CR and LF end one.
                if b == b'\n' || b == b'\r' {
                    out.push(b);
                    State::Code
                } else {
                    State::Comment
                }
            }
            State::Code => match b {
                b'%' => {
                    while out.last().is_some_and(|&c| c == b' ' || c == b'\t') {
                        out.pop();
                    }
                    State::Comment
                }
                b'(' => {
                    out.push(b);
                    State::Literal(1, false)
                }
                b'<' if src.get(i + 1) == Some(&b'~') => {
                    out.extend_from_slice(b"<~");
                    i += 1;
                    State::Ascii85
                }
                b'<' if src.get(i + 1) == Some(&b'<') => {
                    out.extend_from_slice(b"<<");
                    i += 1;
                    State::Code
                }
                b'<' => {
                    out.push(b);
                    State::Hex
                }
                _ => {
                    out.push(b);
                    State::Code
                }
            },
            State::Literal(depth, escaped) => {
                out.push(b);
                match b {
                    _ if escaped => State::Literal(depth, false),
                    b'\\' => State::Literal(depth, true),
                    b'(' => State::Literal(depth + 1, false),
                    b')' if depth == 1 => State::Code,
                    b')' => State::Literal(depth - 1, false),
                    _ => State::Literal(depth, false),
                }
            }
            State::Hex => {
                out.push(b);
                if b == b'>' { State::Code } else { State::Hex }
            }
            State::Ascii85 => {
                out.push(b);
                if b == b'~' && src.get(i + 1) == Some(&b'>') {
                    out.push(b'>');
                    i += 1;
                    State::Code
                } else {
                    State::Ascii85
                }
            }
        };
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::strip_comments;
    use crate::lexer::{Lexer, Token};

    /// Every token of `src` with the line it starts on, as the main
    /// program's scanner reports it (the line an error names).
    fn tokens(src: &[u8]) -> Vec<(Token, Option<usize>)> {
        let mut lexer = Lexer::main_program(src.to_vec());
        let mut out = Vec::new();
        while let Some(t) = lexer.next_token().expect("lib/ lexes") {
            out.push((t, lexer.line()));
        }
        out
    }

    fn strip(s: &str) -> String {
        String::from_utf8(strip_comments(s.as_bytes())).unwrap()
    }

    #[test]
    fn every_lib_file_lexes_the_same_once_stripped() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "ps") {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("lib"),
            &mut files,
        );
        assert!(files.len() > 20, "the lib/ walk found too little");
        let (mut before, mut after) = (0, 0);
        for p in files {
            let src = std::fs::read(&p).unwrap();
            let stripped = strip_comments(&src);
            assert_eq!(
                tokens(&src),
                tokens(&stripped),
                "{} lexes differently",
                p.display()
            );
            let lines = |b: &[u8]| b.iter().filter(|&&c| c == b'\n').count();
            assert_eq!(lines(&src), lines(&stripped), "{} lost lines", p.display());
            before += src.len();
            after += stripped.len();
        }
        // A stripper that removed nothing would pass the checks above.
        assert!(
            after * 10 < before * 7,
            "stripped {before} bytes to only {after}"
        );
    }

    #[test]
    fn the_opening_block_stays_and_later_comments_go() {
        let src = "%!PS\n% Licence: keep me\n\n/a 1 def % gone\n% gone too\n/b 2 def\n";
        assert_eq!(
            strip(src),
            "%!PS\n% Licence: keep me\n\n/a 1 def\n\n/b 2 def\n"
        );
    }

    #[test]
    fn a_percent_in_a_string_is_data() {
        let src = "/x\n(50% (nested %) \\) %\n%) def % c\n<~%%%%%~> <25> << /k (%) >> %c\r/y\n";
        let want = "/x\n(50% (nested %) \\) %\n%) def\n<~%%%%%~> <25> << /k (%) >>\r/y\n";
        assert_eq!(strip(src), want);
        assert_eq!(tokens(src.as_bytes()), tokens(want.as_bytes()));
    }
}
