//! The `#ifdef` pass that runs over a resinfo text before it is parsed.
//!
//! Idea: the original client preprocesses its layout files with the symbols of
//! `config/define.txt`, so a file may hold two versions of a block (`#ifdef
//! SYMBOL` … `#else` … `#endif`, nested, also inside a block). The reader must
//! pick the branch first; reading every branch yields duplicate sections and
//! blocks. The symbols are read from the player's file, not written here.

use std::collections::BTreeSet;

use thiserror::Error;

/// Symbols set in `config/define.txt`; any other symbol counts as not set.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Defines(BTreeSet<String>);

impl Defines {
    /// One symbol per line; a `//` starts a comment.
    pub fn parse(text: &str) -> Self {
        Self(
            text.lines()
                .filter_map(|line| line.split("//").next()?.split_whitespace().next())
                .map(str::to_owned)
                .collect(),
        )
    }

    pub fn contains(&self, symbol: &str) -> bool {
        self.0.contains(symbol)
    }
}

#[derive(Error, Debug, PartialEq, Eq)]
pub enum PreprocessError {
    #[error("unbalanced #ifdef/#else/#endif at line {line}")]
    Unbalanced { line: usize },
}

struct Branch {
    /// Whether the enclosing branch is live.
    outer: bool,
    taken: bool,
    in_else: bool,
    line: usize,
}

/// `text` with the lines of dead branches and all `#` lines blanked. Blanks
/// keep the line numbers, so later warnings still point into the file.
pub fn preprocess(text: &str, defines: &Defines) -> Result<String, PreprocessError> {
    let mut stack: Vec<Branch> = Vec::new();
    let mut live = true;
    let mut out = String::with_capacity(text.len());
    for (index, line) in text.lines().enumerate() {
        let line_no = index + 1;
        let trimmed = line.trim();
        if let Some(directive) = trimmed.strip_prefix('#') {
            let mut words = directive.split_whitespace();
            match words.next() {
                Some("ifdef") => {
                    let taken = words.next().is_some_and(|symbol| defines.contains(symbol));
                    stack.push(Branch {
                        outer: live,
                        taken,
                        in_else: false,
                        line: line_no,
                    });
                    live = live && taken;
                }
                Some("else") => match stack.last_mut() {
                    Some(branch) if !branch.in_else => {
                        branch.in_else = true;
                        live = branch.outer && !branch.taken;
                    }
                    _ => return Err(PreprocessError::Unbalanced { line: line_no }),
                },
                Some("endif") => match stack.pop() {
                    Some(branch) => live = branch.outer,
                    None => return Err(PreprocessError::Unbalanced { line: line_no }),
                },
                _ => {}
            }
        } else if live {
            out.push_str(line);
        }
        out.push('\n');
    }
    match stack.first() {
        Some(open) => Err(PreprocessError::Unbalanced { line: open.line }),
        None => Ok(out),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn defs(symbols: &str) -> Defines {
        Defines::parse(symbols)
    }

    #[test]
    fn the_branch_of_a_set_symbol_is_kept_and_the_else_is_dropped() {
        let text = "a\n#ifdef X\nb\n#else\nc\n#endif\nd";
        assert_eq!(preprocess(text, &defs("X")).unwrap(), "a\n\nb\n\n\n\nd\n");
        assert_eq!(preprocess(text, &defs("Y")).unwrap(), "a\n\n\n\nc\n\nd\n");
    }

    #[test]
    fn nested_branches_need_every_enclosing_symbol() {
        let text = "#ifdef A\n#ifdef B\nab\n#else\na\n#endif\n#else\nnone\n#endif";
        let kept = |symbols: &str| {
            preprocess(text, &defs(symbols))
                .unwrap()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(kept("A\nB"), "ab");
        assert_eq!(kept("A"), "a");
        assert_eq!(kept("B"), "none");
        assert_eq!(kept(""), "none");
    }

    #[test]
    fn a_branch_can_sit_in_the_middle_of_a_block() {
        let text = "GDR_X:CIFStatic\n{\n#ifdef X\nRect=RECT,\"1,1,1,1\"\n#else\nRect=RECT,\"2,2,2,2\"\n#endif\nID=INTEGER,\"3\"\n}";
        let out = preprocess(text, &defs("X")).unwrap();
        assert!(out.contains("1,1,1,1") && !out.contains("2,2,2,2") && out.contains("ID="));
    }

    #[test]
    fn other_hash_lines_are_comments() {
        assert_eq!(preprocess("#note\nx", &defs("")).unwrap(), "\nx\n");
    }

    #[test]
    fn unbalanced_branches_are_rejected_with_their_line() {
        let d = defs("");
        let err = |text| preprocess(text, &d).unwrap_err();
        assert_eq!(err("a\n#endif"), PreprocessError::Unbalanced { line: 2 });
        assert_eq!(err("#else"), PreprocessError::Unbalanced { line: 1 });
        assert_eq!(
            err("a\n#ifdef X\nb"),
            PreprocessError::Unbalanced { line: 2 }
        );
        assert_eq!(
            err("#ifdef X\n#else\n#else\n#endif"),
            PreprocessError::Unbalanced { line: 3 }
        );
    }

    #[test]
    fn defines_ignore_comments_and_blank_lines() {
        let d = defs("// Define String\n\nEUROPE_SYSTEM\t\t//x\nAPPLY_UI_4TH // y\n//OFF_SYMBOL\n");
        assert!(d.contains("EUROPE_SYSTEM") && d.contains("APPLY_UI_4TH"));
        assert!(!d.contains("OFF_SYMBOL") && !d.contains("Define"));
    }
}
