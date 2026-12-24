//! A general AngelScript engine for level scripts (the C++ embeds the AngelScript library; this is a port of
//! the language, written for the JJ2+ API): the tokenizer ([`lexer`]), the parser ([`parser`]) into the syntax
//! tree ([`ast`]).

pub mod ast;
pub mod builtins;
pub mod compile;
pub mod api;
pub mod host;
pub mod hostobj;
pub mod ir;
pub mod jj2plus;
pub mod jj2plus_api;
pub mod lexer;
mod paint;
pub mod parser;
pub mod pixels;
mod regex;
pub mod types;
pub mod vm;

#[cfg(test)]
mod tests {
    /// Every `.j2as` / `.asc` of the test content parses (skipped when the content is not there)
    #[test]
    fn content_scripts_parse() {
        let Some(home) = std::env::var_os("HOME") else { return };
        let base = std::path::Path::new(&home).join("reverse/jazz14Sdl/jj2");
        let root = base.join("test/linux-dev");
        if !root.is_dir() {
            return;
        }
        let mut files = Vec::new();
        // and the community scripts the C++ tests with
        let mut stack = vec![root, base.join("jazz2-resurrection-extended/Sources/Jazz2/Tests/Level")];
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("j2as") || x.eq_ignore_ascii_case("asc") || x.eq_ignore_ascii_case("as")) {
                    files.push(p);
                }
            }
        }
        let mut failed = Vec::new();
        for f in &files {
            let Ok(src) = std::fs::read(f) else { continue };
            let src = String::from_utf8_lossy(&src);
            if let Err(e) = super::parser::parse(&src) {
                failed.push(format!("{}: {e}", f.display()));
            }
        }
        assert!(failed.is_empty(), "{} of {} failed:\n{}", failed.len(), files.len(), failed.join("\n"));
    }
}

#[cfg(test)]
mod run_tests;
